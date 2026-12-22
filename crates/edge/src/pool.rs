//! Yamux session `Pool` with per-session cancel tokens, byte `Meter`, direct `open_stream`,
//! and deterministic grace-hold reconnect state machine.

use std::collections::{HashMap, VecDeque};
use std::future::poll_fn;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::Duration;

use futures_util::io::{AsyncRead as FuturesAsyncRead, AsyncWrite as FuturesAsyncWrite};
use subtle::ConstantTimeEq;
use telpora_protocol::{
    CloseReport, Grant, Route, RouteKind, RouteLock, RouteState, StreamHeader, UsageDelta,
    encode_stream_header,
};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{RwLock, mpsc, oneshot};
use tokio_util::compat::{Compat, FuturesAsyncReadCompatExt, TokioAsyncReadCompatExt};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::Error;
use crate::client::Client;
use crate::limits::RuntimeLimits;
use crate::meter::Meter;
use crate::store::Store;
use crate::throttle::BandwidthLimiter;

/// Default route lock heartbeat TTL in [`Store`].
pub const ROUTE_LOCK_TTL: Duration = Duration::from_secs(60);

/// A Tokio-compatible bidirectional Yamux data stream opened to a tunnel client.
pub type TunnelStream = Compat<yamux::Stream>;

/// Metadata & runtime handles for an active tunnel session.
#[derive(Clone)]
pub struct SessionHandle {
    pub conn_id: Uuid,
    pub grant: Arc<Grant>,
    pub meter: Arc<Meter>,
    pub limiter: Arc<BandwidthLimiter>,
    pub limits: Arc<RuntimeLimits>,
    pub cancel: CancellationToken,
    pub force_close: Arc<AtomicBool>,
    pub force_close_reason: Arc<std::sync::Mutex<Option<String>>>,
    pub expires_at: Option<tokio::time::Instant>,
    open_tx: mpsc::Sender<oneshot::Sender<Result<yamux::Stream, Error>>>,
}

impl SessionHandle {
    /// Marks this session as server-terminated with a specific reason and cancels its driver.
    pub fn trigger_force_close(&self, reason: impl Into<String>) {
        if let Ok(mut guard) = self.force_close_reason.lock() {
            *guard = Some(reason.into());
        }
        self.force_close.store(true, Ordering::Release);
        self.cancel.cancel();
    }

    /// Returns the server-initiated close reason, defaulting to `"disconnected_by_server"`.
    #[must_use]
    pub fn force_close_reason_or_default(&self) -> String {
        self.force_close_reason
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "disconnected_by_server".to_owned())
    }
    /// Opens a fresh multiplexed Yamux stream and writes `header` onto it.
    pub async fn open_stream(&self, header: &StreamHeader) -> Result<TunnelStream, Error> {
        if self.cancel.is_cancelled() {
            return Err(Error::SessionClosed);
        }
        let (tx, rx) = oneshot::channel();
        self.open_tx
            .send(tx)
            .await
            .map_err(|_| Error::SessionClosed)?;
        let stream = rx.await.map_err(|_| Error::SessionClosed)??;
        let mut compat = stream.compat();
        let encoded = encode_stream_header(header)?;
        compat.write_all(&encoded).await?;
        compat.flush().await?;
        Ok(compat)
    }

    /// Looks up a granted route by ID.
    #[must_use]
    pub fn route(&self, route_id: &str) -> Option<&Route> {
        self.grant.routes.iter().find(|r| r.id == route_id)
    }
}

/// Active route binding returned by [`Pool::resolve_http`] or [`Pool::resolve_tcp`].
#[derive(Clone)]
pub struct RouteBinding {
    pub session: SessionHandle,
    pub route: Route,
}

/// Held session waiting for client reconnect during its grace-hold window.
#[derive(Clone)]
struct HeldSession {
    hold_id: Uuid,
    grant: Arc<Grant>,
    meter: Arc<Meter>,
    limiter: Arc<BandwidthLimiter>,
    limits: Arc<RuntimeLimits>,
    expires_at: Option<tokio::time::Instant>,
    expiry_cancel: CancellationToken,
}

#[derive(Debug, Clone, Copy)]
struct WorkspaceLimitsState {
    max_bytes_per_sec: u64,
    max_requests_per_min: u32,
    max_payload_bytes: u64,
}

#[derive(Default)]
struct PoolInner {
    sessions: HashMap<Uuid, SessionHandle>,
    http_routes: HashMap<String, (Uuid, Route)>,
    tcp_routes: HashMap<u16, (Uuid, Route)>,
    held: HashMap<Uuid, HeldSession>,
    workspace_throttles: HashMap<Uuid, u64>,
    workspace_limits: HashMap<Uuid, WorkspaceLimitsState>,
}

/// Composable Yamux session pool shared by [`crate::Proxy`], [`crate::Tcp`], and private cloud layers.
pub struct Pool<S: Store> {
    edge_id: String,
    store: Arc<S>,
    inner: Arc<RwLock<PoolInner>>,
}

impl<S: Store> Clone for Pool<S> {
    fn clone(&self) -> Self {
        Self {
            edge_id: self.edge_id.clone(),
            store: Arc::clone(&self.store),
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<S: Store> Pool<S> {
    #[must_use]
    pub fn new(edge_id: impl Into<String>, store: Arc<S>) -> Self {
        Self {
            edge_id: edge_id.into(),
            store,
            inner: Arc::new(RwLock::new(PoolInner::default())),
        }
    }

    #[must_use]
    pub fn edge_id(&self) -> &str {
        &self.edge_id
    }

    #[must_use]
    pub fn store(&self) -> &Arc<S> {
        &self.store
    }

    /// Registers an authenticated Yamux connection into the pool and spawns its multiplexed driver.
    ///
    /// If `session_id` was previously held in grace-hold, reclaims its meter & cancels the expiry timer.
    pub async fn register<T>(
        &self,
        grant: Grant,
        conn: yamux::Connection<Compat<T>>,
        on_inbound: Option<mpsc::Sender<TunnelStream>>,
    ) -> Result<SessionHandle, Error>
    where
        T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        self.try_register(grant, conn, on_inbound)
            .await
            .map_err(|(err, _)| err)
    }

    /// Same as [`Self::register`], returning the [`yamux::Connection`] on error so the caller can
    /// flush a `ControlFrame::Reject` (e.g. `RouteTaken`) before closing the transport.
    #[allow(clippy::result_large_err)]
    pub async fn try_register<T>(
        &self,
        grant: Grant,
        conn: yamux::Connection<Compat<T>>,
        on_inbound: Option<mpsc::Sender<TunnelStream>>,
    ) -> Result<SessionHandle, (Error, yamux::Connection<Compat<T>>)>
    where
        T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let session_id = grant.session_id;
        let grant = Arc::new(grant);

        // Claim all granted routes in Store first.
        let mut claimed_http: Vec<String> = Vec::new();
        let mut claimed_tcp: Vec<(String, u16)> = Vec::new();
        for route in &grant.routes {
            match route.kind {
                RouteKind::Http => {
                    if let Some(host) = &route.host {
                        let lock = RouteLock {
                            edge_id: self.edge_id.clone(),
                            session_id,
                            route_id: route.id.clone(),
                            workspace_id: grant.workspace_id,
                            state: RouteState::Active,
                            expires_at_unix: None,
                        };
                        match self.store.claim_http(host, lock, ROUTE_LOCK_TTL).await {
                            Ok(true) => claimed_http.push(host.to_ascii_lowercase()),
                            Ok(false) => {
                                for h in &claimed_http {
                                    let _ = self.store.release_http(h, session_id).await;
                                }
                                for (reg, p) in &claimed_tcp {
                                    let _ = self.store.release_tcp(reg, *p, session_id).await;
                                }
                                return Err((Error::RouteTaken(host.clone()), conn));
                            }
                            Err(err) => {
                                for h in &claimed_http {
                                    let _ = self.store.release_http(h, session_id).await;
                                }
                                for (reg, p) in &claimed_tcp {
                                    let _ = self.store.release_tcp(reg, *p, session_id).await;
                                }
                                return Err((err, conn));
                            }
                        }
                    }
                }
                RouteKind::Tcp => {
                    if let Some(port) = route.port {
                        let region = route.region.as_deref().unwrap_or("default");
                        let lock = RouteLock {
                            edge_id: self.edge_id.clone(),
                            session_id,
                            route_id: route.id.clone(),
                            workspace_id: grant.workspace_id,
                            state: RouteState::Active,
                            expires_at_unix: None,
                        };
                        match self
                            .store
                            .claim_tcp(region, port, lock, ROUTE_LOCK_TTL)
                            .await
                        {
                            Ok(true) => claimed_tcp.push((region.to_owned(), port)),
                            Ok(false) => {
                                for h in &claimed_http {
                                    let _ = self.store.release_http(h, session_id).await;
                                }
                                for (reg, p) in &claimed_tcp {
                                    let _ = self.store.release_tcp(reg, *p, session_id).await;
                                }
                                return Err((Error::RouteTaken(format!("tcp:{port}")), conn));
                            }
                            Err(err) => {
                                for h in &claimed_http {
                                    let _ = self.store.release_http(h, session_id).await;
                                }
                                for (reg, p) in &claimed_tcp {
                                    let _ = self.store.release_tcp(reg, *p, session_id).await;
                                }
                                return Err((err, conn));
                            }
                        }
                    }
                }
            }
        }

        let cancel = CancellationToken::new();
        let (open_tx, open_rx) = mpsc::channel(128);
        let conn_id = Uuid::new_v4();

        let handle = {
            let mut inner = self.inner.write().await;
            let (meter, limiter, limits, expires_at) =
                if let Some(held) = inner.held.remove(&session_id) {
                    held.expiry_cancel.cancel();
                    (held.meter, held.limiter, held.limits, held.expires_at)
                } else if let Some(existing) = inner.sessions.remove(&session_id) {
                    existing.force_close.store(true, Ordering::Release);
                    existing.cancel.cancel();
                    (
                        existing.meter,
                        existing.limiter,
                        existing.limits,
                        existing.expires_at,
                    )
                } else {
                    let exp = grant
                        .limits
                        .max_session_seconds
                        .filter(|&s| s > 0)
                        .map(|s| tokio::time::Instant::now() + Duration::from_secs(s));
                    let limiter = Arc::new(BandwidthLimiter::new(grant.limits.max_bytes_per_sec));
                    let limits = Arc::new(RuntimeLimits::new(grant.limits.clone()));
                    (Arc::new(Meter::new()), limiter, limits, exp)
                };

            if let Some(ws_id) = grant.workspace_id {
                if let Some(ws_limits) = inner.workspace_limits.get(&ws_id).copied() {
                    limits.update(
                        Some(ws_limits.max_bytes_per_sec),
                        Some(ws_limits.max_requests_per_min),
                        Some(ws_limits.max_payload_bytes),
                    );
                    limiter.set_base_rate(Some(ws_limits.max_bytes_per_sec));
                }
                if let Some(&ws_rate) = inner.workspace_throttles.get(&ws_id) {
                    limiter.set_override(Some(ws_rate));
                }
            }

            let force_close = Arc::new(AtomicBool::new(false));
            let force_close_reason = Arc::new(std::sync::Mutex::new(None));
            let handle = SessionHandle {
                conn_id,
                grant: Arc::clone(&grant),
                meter,
                limiter,
                limits,
                cancel: cancel.clone(),
                force_close,
                force_close_reason,
                expires_at,
                open_tx,
            };

            inner.sessions.insert(session_id, handle.clone());
            for route in &grant.routes {
                match route.kind {
                    RouteKind::Http => {
                        if let Some(host) = &route.host {
                            inner
                                .http_routes
                                .insert(host.to_ascii_lowercase(), (session_id, route.clone()));
                        }
                    }
                    RouteKind::Tcp => {
                        if let Some(port) = route.port {
                            inner.tcp_routes.insert(port, (session_id, route.clone()));
                        }
                    }
                }
            }
            handle
        };

        tokio::spawn(drive_yamux(conn, open_rx, cancel.clone(), on_inbound));

        // Periodically refresh route locks in Store so active sessions never lose their
        // 60-second TTL lock while connected.
        let heartbeat_pool = self.clone();
        let heartbeat_grant = Arc::clone(&grant);
        let heartbeat_cancel = cancel;
        let heartbeat_force_close = Arc::clone(&handle.force_close);
        tokio::spawn(async move {
            let interval = (ROUTE_LOCK_TTL / 3).max(Duration::from_secs(5));
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // First tick fires immediately; skip it because routes were just claimed above.
            ticker.tick().await;
            loop {
                tokio::select! {
                    () = heartbeat_cancel.cancelled() => break,
                    _ = ticker.tick() => {
                        if !heartbeat_pool.refresh_store_locks(&heartbeat_grant).await {
                            warn!(%session_id, "route lock ownership lost during heartbeat; cancelling session");
                            heartbeat_force_close.store(true, Ordering::Release);
                            heartbeat_cancel.cancel();
                            break;
                        }
                    }
                }
            }
        });

        Ok(handle)
    }

    /// Validates whether a reconnecting client owns a session currently inside grace-hold.
    pub async fn validate_reconnect(
        &self,
        session_id: Uuid,
        reconnect_token: &str,
    ) -> Option<Grant> {
        let inner = self.inner.read().await;
        let held = inner.held.get(&session_id)?;
        if held
            .expires_at
            .is_some_and(|exp| tokio::time::Instant::now() >= exp)
        {
            return None;
        }
        let token_ok: bool = held
            .grant
            .reconnect_token
            .as_bytes()
            .ct_eq(reconnect_token.as_bytes())
            .into();
        if token_ok {
            Some((*held.grant).clone())
        } else {
            None
        }
    }

    /// Checks whether `host` is currently inside a grace-hold window.
    pub async fn is_http_grace_hold(&self, host: &str) -> bool {
        let normalized = host.trim().to_ascii_lowercase();
        let inner = self.inner.read().await;
        inner.held.values().any(|h| {
            h.grant.routes.iter().any(|r| {
                r.kind == RouteKind::Http
                    && r.host
                        .as_deref()
                        .is_some_and(|rh| rh.eq_ignore_ascii_case(&normalized))
            })
        })
    }

    /// Transitions a disconnected session into grace-hold (if `grace_hold_secs > 0`),
    /// or releases all route locks immediately.
    pub async fn disconnect_with_grace<C: Client>(
        &self,
        session_id: Uuid,
        graceful_shutdown: bool,
        client: Arc<C>,
    ) {
        self.disconnect_inner(session_id, None, graceful_shutdown, client)
            .await;
    }

    /// Same as [`Self::disconnect_with_grace`], but verifies that the active session
    /// still matches `handle.conn_id` so a stale replaced connection can never evict
    /// a newly reconnected session.
    pub async fn disconnect_handle_with_grace<C: Client>(
        &self,
        handle: &SessionHandle,
        graceful_shutdown: bool,
        client: Arc<C>,
    ) {
        self.disconnect_inner(
            handle.grant.session_id,
            Some(handle.conn_id),
            graceful_shutdown,
            client,
        )
        .await;
    }

    async fn disconnect_inner<C: Client>(
        &self,
        session_id: Uuid,
        expected_conn_id: Option<Uuid>,
        graceful_shutdown: bool,
        client: Arc<C>,
    ) {
        let hold_id = Uuid::new_v4();
        let expiry_cancel = CancellationToken::new();

        let (removed, entered_grace) = {
            let mut inner = self.inner.write().await;
            if let Some(cid) = expected_conn_id
                && inner
                    .sessions
                    .get(&session_id)
                    .is_none_or(|s| s.conn_id != cid)
            {
                return;
            }
            let Some(handle) = inner.sessions.remove(&session_id) else {
                return;
            };
            handle.cancel.cancel();
            for route in &handle.grant.routes {
                match route.kind {
                    RouteKind::Http => {
                        if let Some(host) = &route.host {
                            let key = host.to_ascii_lowercase();
                            if inner
                                .http_routes
                                .get(&key)
                                .is_some_and(|(sid, _)| *sid == session_id)
                            {
                                inner.http_routes.remove(&key);
                            }
                        }
                    }
                    RouteKind::Tcp => {
                        if let Some(port) = route.port
                            && inner
                                .tcp_routes
                                .get(&port)
                                .is_some_and(|(sid, _)| *sid == session_id)
                        {
                            inner.tcp_routes.remove(&port);
                        }
                    }
                }
            }

            let hold_secs = handle.grant.grace_hold_secs;
            let session_expired = handle
                .expires_at
                .is_some_and(|exp| tokio::time::Instant::now() >= exp);
            let enter_grace = !graceful_shutdown && !session_expired && hold_secs > 0;
            if enter_grace
                && let Some(prev) = inner.held.insert(
                    session_id,
                    HeldSession {
                        hold_id,
                        grant: Arc::clone(&handle.grant),
                        meter: Arc::clone(&handle.meter),
                        limiter: Arc::clone(&handle.limiter),
                        limits: Arc::clone(&handle.limits),
                        expires_at: handle.expires_at,
                        expiry_cancel: expiry_cancel.clone(),
                    },
                )
            {
                prev.expiry_cancel.cancel();
            }
            (handle, enter_grace)
        };

        if !entered_grace {
            self.release_store_locks(&removed.grant).await;
            let totals = removed.meter.totals();
            let _ = client
                .close(CloseReport {
                    session_id,
                    bytes_in: totals.bytes_in,
                    bytes_out: totals.bytes_out,
                    requests: totals.requests,
                    reason: if graceful_shutdown {
                        "client_shutdown".into()
                    } else {
                        "disconnected".into()
                    },
                })
                .await;
            return;
        }

        let ttl = Duration::from_secs(u64::from(removed.grant.grace_hold_secs));
        {
            // Hold the pool read lock while transitioning store locks to GraceHold so a concurrent
            // fast reconnect (which acquires the write lock in register) cannot race ahead and get
            // its 60s Active lock overwritten by a 15s GraceHold lock (`POST-M23`).
            let inner = self.inner.read().await;
            if inner
                .held
                .get(&session_id)
                .is_some_and(|h| h.hold_id == hold_id)
            {
                for route in &removed.grant.routes {
                    if route.kind == RouteKind::Http
                        && let Some(host) = &route.host
                    {
                        let _ = self.store.hold_http(host, session_id, ttl).await;
                    }
                }
            }
        }

        let pool = self.clone();
        let grant = Arc::clone(&removed.grant);
        let meter = Arc::clone(&removed.meter);
        tokio::spawn(async move {
            tokio::select! {
                () = expiry_cancel.cancelled() => {
                    debug!(%session_id, "grace-hold cancelled due to reconnect");
                }
                () = tokio::time::sleep(ttl) => {
                    let expired = {
                        let mut inner = pool.inner.write().await;
                        if inner.held.get(&session_id).is_some_and(|h| h.hold_id == hold_id)
                            && !inner.sessions.contains_key(&session_id)
                        {
                            inner.held.remove(&session_id);
                            true
                        } else {
                            false
                        }
                    };
                    if expired {
                        pool.release_store_locks(&grant).await;
                        let totals = meter.totals();
                        let _ = client
                            .close(CloseReport {
                                session_id,
                                bytes_in: totals.bytes_in,
                                bytes_out: totals.bytes_out,
                                requests: totals.requests,
                                reason: "grace_hold_expired".into(),
                            })
                            .await;
                    }
                }
            }
        });
    }

    /// Immediately cancels and removes a live (or held) session and releases its route locks.
    pub async fn force_disconnect(&self, session_id: Uuid) -> Option<Grant> {
        self.force_disconnect_with_reason(session_id, "disconnected_by_server")
            .await
    }

    /// Immediately cancels and removes a live (or held) session with an explicit reason
    /// propagated to the client via `ControlFrame::Shutdown`.
    pub async fn force_disconnect_with_reason(
        &self,
        session_id: Uuid,
        reason: impl Into<String>,
    ) -> Option<Grant> {
        let reason = reason.into();
        let removed_grant = {
            let mut inner = self.inner.write().await;
            let active = inner.sessions.remove(&session_id);
            let held = inner.held.remove(&session_id);

            if let Some(h) = &held {
                h.expiry_cancel.cancel();
            }

            let grant = active
                .as_ref()
                .map(|s| Arc::clone(&s.grant))
                .or_else(|| held.map(|h| h.grant));

            if let Some(s) = active {
                s.trigger_force_close(reason);
            }

            if let Some(g) = &grant {
                for route in &g.routes {
                    match route.kind {
                        RouteKind::Http => {
                            if let Some(host) = &route.host {
                                let key = host.to_ascii_lowercase();
                                if inner
                                    .http_routes
                                    .get(&key)
                                    .is_some_and(|(sid, _)| *sid == session_id)
                                {
                                    inner.http_routes.remove(&key);
                                }
                            }
                        }
                        RouteKind::Tcp => {
                            if let Some(port) = route.port
                                && inner
                                    .tcp_routes
                                    .get(&port)
                                    .is_some_and(|(sid, _)| *sid == session_id)
                            {
                                inner.tcp_routes.remove(&port);
                            }
                        }
                    }
                }
            }
            grant.map(|g| (*g).clone())
        };

        if let Some(grant) = &removed_grant {
            self.release_store_locks(grant).await;
        }
        removed_grant
    }

    /// Force-disconnects every session belonging to `workspace_id`.
    pub async fn disconnect_workspace(&self, workspace_id: Uuid) -> usize {
        self.disconnect_matching(|grant| grant.workspace_id == Some(workspace_id))
            .await
    }

    /// Applies or clears a runtime bandwidth throttle override (`bytes/sec`) for every active
    /// and grace-held session belonging to `workspace_id`, and records it for newly connecting
    /// sessions until cleared.
    ///
    /// Passing `None` or `Some(0)` clears the override and restores each session's base grant rate.
    pub async fn throttle_workspace(
        &self,
        workspace_id: Uuid,
        max_bytes_per_sec: Option<u64>,
    ) -> usize {
        let normalized = max_bytes_per_sec.filter(|&r| r > 0);
        let mut inner = self.inner.write().await;
        match normalized {
            Some(rate) => {
                inner.workspace_throttles.insert(workspace_id, rate);
            }
            None => {
                inner.workspace_throttles.remove(&workspace_id);
            }
        }
        let mut updated = 0usize;
        for handle in inner.sessions.values() {
            if handle.grant.workspace_id == Some(workspace_id) {
                handle.limiter.set_override(normalized);
                updated += 1;
            }
        }
        for held in inner.held.values() {
            if held.grant.workspace_id == Some(workspace_id) {
                held.limiter.set_override(normalized);
                updated += 1;
            }
        }
        updated
    }

    /// Atomically updates concrete workspace traffic limits (`max_bytes_per_sec`,
    /// `max_requests_per_min`, `max_payload_bytes`) and optional grace throttle override
    /// (`grace_bytes_per_sec`) across all active and grace-held sessions belonging to
    /// `workspace_id`, and stores them so newly connecting sessions pick them up immediately.
    pub async fn update_workspace_limits(
        &self,
        workspace_id: Uuid,
        max_bytes_per_sec: u64,
        max_requests_per_min: u32,
        max_payload_bytes: u64,
        grace_bytes_per_sec: Option<u64>,
    ) -> usize {
        let base_rate = max_bytes_per_sec.max(1);
        let rpm = max_requests_per_min.max(1);
        let payload_bytes = max_payload_bytes.max(1);
        let grace = grace_bytes_per_sec.filter(|&r| r > 0);

        let mut inner = self.inner.write().await;
        inner.workspace_limits.insert(
            workspace_id,
            WorkspaceLimitsState {
                max_bytes_per_sec: base_rate,
                max_requests_per_min: rpm,
                max_payload_bytes: payload_bytes,
            },
        );
        match grace {
            Some(rate) => {
                inner.workspace_throttles.insert(workspace_id, rate);
            }
            None => {
                inner.workspace_throttles.remove(&workspace_id);
            }
        }

        let mut updated = 0usize;
        for handle in inner.sessions.values() {
            if handle.grant.workspace_id == Some(workspace_id) {
                handle
                    .limits
                    .update(Some(base_rate), Some(rpm), Some(payload_bytes));
                handle.limiter.set_base_rate(Some(base_rate));
                handle.limiter.set_override(grace);
                updated += 1;
            }
        }
        for held in inner.held.values() {
            if held.grant.workspace_id == Some(workspace_id) {
                held.limits
                    .update(Some(base_rate), Some(rpm), Some(payload_bytes));
                held.limiter.set_base_rate(Some(base_rate));
                held.limiter.set_override(grace);
                updated += 1;
            }
        }
        updated
    }

    /// Returns the currently active workspace throttle override (bytes/sec), if any.
    pub async fn workspace_throttle(&self, workspace_id: Uuid) -> Option<u64> {
        self.inner
            .read()
            .await
            .workspace_throttles
            .get(&workspace_id)
            .copied()
    }

    /// Updates the base rate on every active and held session belonging to `workspace_id`
    /// using `resolver` (used by cloud edge when `ReloadWorkspace` restores a session that
    /// originally connected during grace throttling).
    pub async fn restore_workspace_base_rates<F>(&self, workspace_id: Uuid, resolver: F)
    where
        F: Fn(&Grant) -> Option<u64>,
    {
        let inner = self.inner.read().await;
        for handle in inner.sessions.values() {
            if handle.grant.workspace_id == Some(workspace_id)
                && let Some(rate) = resolver(&handle.grant)
            {
                handle.limiter.set_base_rate(Some(rate));
            }
        }
        for held in inner.held.values() {
            if held.grant.workspace_id == Some(workspace_id)
                && let Some(rate) = resolver(&held.grant)
            {
                held.limiter.set_base_rate(Some(rate));
            }
        }
    }

    /// Force-disconnects every active or grace-held session whose [`Grant`] matches `predicate`.
    pub async fn disconnect_matching<F>(&self, predicate: F) -> usize
    where
        F: Fn(&Grant) -> bool,
    {
        let targets: Vec<Uuid> = {
            let inner = self.inner.read().await;
            let mut ids: Vec<Uuid> = inner
                .sessions
                .iter()
                .filter(|(_, h)| predicate(&h.grant))
                .map(|(id, _)| *id)
                .collect();
            ids.extend(
                inner
                    .held
                    .iter()
                    .filter(|(_, h)| predicate(&h.grant))
                    .map(|(id, _)| *id),
            );
            ids
        };
        let count = targets.len();
        for sid in targets {
            self.force_disconnect(sid).await;
        }
        count
    }

    /// Returns cumulative `(bytes_in, bytes_out, requests)` metered for an active or held session.
    pub async fn session_totals(&self, session_id: Uuid) -> Option<(u64, u64, u64)> {
        let inner = self.inner.read().await;
        if let Some(h) = inner.sessions.get(&session_id) {
            let t = h.meter.totals();
            return Some((t.bytes_in, t.bytes_out, t.requests));
        }
        if let Some(h) = inner.held.get(&session_id) {
            let t = h.meter.totals();
            return Some((t.bytes_in, t.bytes_out, t.requests));
        }
        None
    }

    /// Resolves `preferred_route_id` on `session_id` if present, otherwise falls back to
    /// the session's first HTTP route ID (used by multi-dev fan-out across independent sessions).
    pub async fn resolve_session_http_route_id(
        &self,
        session_id: Uuid,
        preferred_route_id: &str,
    ) -> Option<String> {
        let inner = self.inner.read().await;
        let handle = inner.sessions.get(&session_id)?;
        if handle
            .grant
            .routes
            .iter()
            .any(|r| r.kind == RouteKind::Http && r.id == preferred_route_id)
        {
            return Some(preferred_route_id.to_owned());
        }
        handle
            .grant
            .routes
            .iter()
            .find(|r| r.kind == RouteKind::Http)
            .map(|r| r.id.clone())
    }

    /// Resolves an active HTTP route by host.
    pub async fn resolve_http(&self, host: &str) -> Option<RouteBinding> {
        let key = host.trim().to_ascii_lowercase();
        let inner = self.inner.read().await;
        let (sid, route) = inner.http_routes.get(&key)?;
        let session = inner.sessions.get(sid)?.clone();
        Some(RouteBinding {
            session,
            route: route.clone(),
        })
    }

    /// Resolves an active TCP route by public port.
    pub async fn resolve_tcp(&self, port: u16) -> Option<RouteBinding> {
        let inner = self.inner.read().await;
        let (sid, route) = inner.tcp_routes.get(&port)?;
        let session = inner.sessions.get(sid)?.clone();
        Some(RouteBinding {
            session,
            route: route.clone(),
        })
    }

    /// Direct `open_stream` by `session_id` (used by `Proxy`, `Tcp`, and private Cloud `fanout` layers).
    pub async fn open_stream(
        &self,
        session_id: Uuid,
        header: &StreamHeader,
    ) -> Result<TunnelStream, Error> {
        let handle = {
            let inner = self.inner.read().await;
            inner
                .sessions
                .get(&session_id)
                .cloned()
                .ok_or(Error::SessionClosed)?
        };
        handle.open_stream(header).await
    }

    /// Looks up a live [`SessionHandle`] by `session_id`.
    pub async fn session(&self, session_id: Uuid) -> Option<SessionHandle> {
        self.inner.read().await.sessions.get(&session_id).cloned()
    }

    /// Returns count of currently active live sessions.
    pub async fn active_count(&self) -> usize {
        self.inner.read().await.sessions.len()
    }

    /// Drains non-zero incremental usage deltas across all live sessions for periodic flushing.
    pub async fn drain_usage_deltas(&self) -> Vec<UsageDelta> {
        let inner = self.inner.read().await;
        let mut out = Vec::new();
        for (sid, handle) in &inner.sessions {
            let snap = handle.meter.drain_delta();
            if snap.bytes_in > 0 || snap.bytes_out > 0 || snap.requests > 0 {
                out.push(UsageDelta {
                    session_id: *sid,
                    workspace_id: handle.grant.workspace_id,
                    bytes_in: snap.bytes_in,
                    bytes_out: snap.bytes_out,
                    requests: snap.requests,
                });
            }
        }
        out
    }

    async fn refresh_store_locks(&self, grant: &Grant) -> bool {
        for route in &grant.routes {
            match route.kind {
                RouteKind::Http => {
                    if let Some(host) = &route.host {
                        let lock = RouteLock {
                            edge_id: self.edge_id.clone(),
                            session_id: grant.session_id,
                            route_id: route.id.clone(),
                            workspace_id: grant.workspace_id,
                            state: RouteState::Active,
                            expires_at_unix: None,
                        };
                        match self.store.claim_http(host, lock, ROUTE_LOCK_TTL).await {
                            Ok(true) => {}
                            Ok(false) => return false,
                            Err(err) => {
                                warn!(error = %err, host = %host, "transient error refreshing http route lock");
                            }
                        }
                    }
                }
                RouteKind::Tcp => {
                    if let Some(port) = route.port {
                        let region = route.region.as_deref().unwrap_or("default");
                        let lock = RouteLock {
                            edge_id: self.edge_id.clone(),
                            session_id: grant.session_id,
                            route_id: route.id.clone(),
                            workspace_id: grant.workspace_id,
                            state: RouteState::Active,
                            expires_at_unix: None,
                        };
                        match self
                            .store
                            .claim_tcp(region, port, lock, ROUTE_LOCK_TTL)
                            .await
                        {
                            Ok(true) => {}
                            Ok(false) => return false,
                            Err(err) => {
                                warn!(error = %err, port, "transient error refreshing tcp route lock");
                            }
                        }
                    }
                }
            }
        }
        true
    }

    async fn release_store_locks(&self, grant: &Grant) {
        for route in &grant.routes {
            match route.kind {
                RouteKind::Http => {
                    if let Some(host) = &route.host {
                        let _ = self.store.release_http(host, grant.session_id).await;
                    }
                }
                RouteKind::Tcp => {
                    if let Some(port) = route.port {
                        let region = route.region.as_deref().unwrap_or("default");
                        let _ = self.store.release_tcp(region, port, grant.session_id).await;
                    }
                }
            }
        }
    }
}

/// Spawns a single Yamux connection driver that concurrently processes inbound streams,
/// keepalives/window updates, and outbound `open_stream` requests without deadlocking.
async fn drive_yamux<T>(
    mut conn: yamux::Connection<T>,
    mut open_rx: mpsc::Receiver<oneshot::Sender<Result<yamux::Stream, Error>>>,
    cancel: CancellationToken,
    on_inbound: Option<mpsc::Sender<TunnelStream>>,
) where
    T: FuturesAsyncRead + FuturesAsyncWrite + Unpin + Send + 'static,
{
    let mut pending_opens: VecDeque<oneshot::Sender<Result<yamux::Stream, Error>>> =
        VecDeque::new();

    let driver = poll_fn(|cx| {
        // 1. Drain any newly queued open_stream requests.
        while let Poll::Ready(Some(tx)) = open_rx.poll_recv(cx) {
            pending_opens.push_back(tx);
        }

        // 2. Satisfy pending outbound stream openings.
        while let Some(tx) = pending_opens.front() {
            if tx.is_closed() {
                pending_opens.pop_front();
                continue;
            }
            match conn.poll_new_outbound(cx) {
                Poll::Ready(Ok(stream)) => {
                    if let Some(reply) = pending_opens.pop_front() {
                        let _ = reply.send(Ok(stream));
                    }
                }
                Poll::Ready(Err(err)) => {
                    let msg = err.to_string();
                    if let Some(reply) = pending_opens.pop_front() {
                        let _ = reply.send(Err(Error::Yamux(msg.clone())));
                    }
                    while let Some(rest) = pending_opens.pop_front() {
                        let _ = rest.send(Err(Error::Yamux(msg.clone())));
                    }
                    return Poll::Ready(());
                }
                Poll::Pending => break,
            }
        }

        // 3. Drive Yamux inbound frames, window updates, and pings.
        loop {
            match conn.poll_next_inbound(cx) {
                Poll::Ready(Some(Ok(stream))) => {
                    if let Some(tx) = &on_inbound {
                        let _ = tx.try_send(stream.compat());
                    }
                }
                Poll::Ready(Some(Err(err))) => {
                    warn!(error = %err, "yamux connection error");
                    return Poll::Ready(());
                }
                Poll::Ready(None) => return Poll::Ready(()),
                Poll::Pending => break,
            }
        }

        Poll::Pending
    });

    let cancelled = tokio::select! {
        () = cancel.cancelled() => true,
        () = driver => {
            cancel.cancel();
            false
        }
    };

    for tx in pending_opens {
        let _ = tx.send(Err(Error::SessionClosed));
    }

    if cancelled {
        // Keep pumping Yamux briefly so server-initiated ControlFrame::Shutdown can flush
        // onto the underlying WebSocket before poll_close sends GoAway.
        let flush_drain = poll_fn(|cx| {
            loop {
                match conn.poll_next_inbound(cx) {
                    Poll::Ready(Some(Ok(_))) => {}
                    Poll::Ready(Some(Err(_)) | None) => return Poll::Ready(()),
                    Poll::Pending => return Poll::Pending,
                }
            }
        });
        let _ = tokio::time::timeout(Duration::from_millis(120), flush_drain).await;
        let _ =
            tokio::time::timeout(Duration::from_secs(2), poll_fn(|cx| conn.poll_close(cx))).await;
    }
}

/// Converts a Tokio `AsyncRead + AsyncWrite` into a `yamux::Connection` in server mode.
pub fn server_yamux<T>(io: T) -> yamux::Connection<Compat<T>>
where
    T: AsyncRead + AsyncWrite + Unpin,
{
    let mut cfg = yamux::Config::default();
    cfg.set_max_num_streams(1024);
    yamux::Connection::new(io.compat(), cfg, yamux::Mode::Server)
}

/// Converts a Tokio `AsyncRead + AsyncWrite` into a `yamux::Connection` in client mode.
pub fn client_yamux<T>(io: T) -> yamux::Connection<Compat<T>>
where
    T: AsyncRead + AsyncWrite + Unpin,
{
    let mut cfg = yamux::Config::default();
    cfg.set_max_num_streams(1024);
    yamux::Connection::new(io.compat(), cfg, yamux::Mode::Client)
}
