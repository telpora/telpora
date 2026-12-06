//! Yamux session `Pool` with per-session cancel tokens, byte `Meter`, direct `open_stream`,
//! and deterministic grace-hold reconnect state machine.

use std::collections::{HashMap, VecDeque};
use std::future::poll_fn;
use std::sync::Arc;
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
use crate::meter::Meter;
use crate::store::Store;

/// Default route lock heartbeat TTL in [`Store`].
pub const ROUTE_LOCK_TTL: Duration = Duration::from_secs(60);

/// A Tokio-compatible bidirectional Yamux data stream opened to a tunnel client.
pub type TunnelStream = Compat<yamux::Stream>;

/// Metadata & runtime handles for an active tunnel session.
#[derive(Clone)]
pub struct SessionHandle {
    pub grant: Arc<Grant>,
    pub meter: Arc<Meter>,
    pub cancel: CancellationToken,
    open_tx: mpsc::Sender<oneshot::Sender<Result<yamux::Stream, Error>>>,
}

impl SessionHandle {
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
    grant: Arc<Grant>,
    meter: Arc<Meter>,
    expiry_cancel: CancellationToken,
}

#[derive(Default)]
struct PoolInner {
    sessions: HashMap<Uuid, SessionHandle>,
    http_routes: HashMap<String, (Uuid, Route)>,
    tcp_routes: HashMap<u16, (Uuid, Route)>,
    held: HashMap<Uuid, HeldSession>,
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
                        if !self.store.claim_http(host, lock, ROUTE_LOCK_TTL).await? {
                            for h in &claimed_http {
                                let _ = self.store.release_http(h, session_id).await;
                            }
                            for (reg, p) in &claimed_tcp {
                                let _ = self.store.release_tcp(reg, *p, session_id).await;
                            }
                            return Err(Error::RouteTaken(host.clone()));
                        }
                        claimed_http.push(host.to_ascii_lowercase());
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
                        if !self
                            .store
                            .claim_tcp(region, port, lock, ROUTE_LOCK_TTL)
                            .await?
                        {
                            for h in &claimed_http {
                                let _ = self.store.release_http(h, session_id).await;
                            }
                            for (reg, p) in &claimed_tcp {
                                let _ = self.store.release_tcp(reg, *p, session_id).await;
                            }
                            return Err(Error::RouteTaken(format!("tcp:{port}")));
                        }
                        claimed_tcp.push((region.to_owned(), port));
                    }
                }
            }
        }

        let cancel = CancellationToken::new();
        let (open_tx, open_rx) = mpsc::channel(128);

        let meter = {
            let mut inner = self.inner.write().await;
            if let Some(held) = inner.held.remove(&session_id) {
                held.expiry_cancel.cancel();
                held.meter
            } else {
                Arc::new(Meter::new())
            }
        };

        let handle = SessionHandle {
            grant: Arc::clone(&grant),
            meter,
            cancel: cancel.clone(),
            open_tx,
        };

        {
            let mut inner = self.inner.write().await;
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
        }

        tokio::spawn(drive_yamux(conn, open_rx, cancel, on_inbound));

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
        let removed = {
            let mut inner = self.inner.write().await;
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
            handle
        };

        let hold_secs = removed.grant.grace_hold_secs;
        if graceful_shutdown || hold_secs == 0 {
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

        let ttl = Duration::from_secs(u64::from(hold_secs));
        for route in &removed.grant.routes {
            if route.kind == RouteKind::Http
                && let Some(host) = &route.host
            {
                let _ = self.store.hold_http(host, session_id, ttl).await;
            }
        }

        let expiry_cancel = CancellationToken::new();
        {
            let mut inner = self.inner.write().await;
            inner.held.insert(
                session_id,
                HeldSession {
                    grant: Arc::clone(&removed.grant),
                    meter: Arc::clone(&removed.meter),
                    expiry_cancel: expiry_cancel.clone(),
                },
            );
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
                        inner.held.remove(&session_id).is_some()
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
                s.cancel.cancel();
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
        let targets: Vec<Uuid> = {
            let inner = self.inner.read().await;
            let mut ids: Vec<Uuid> = inner
                .sessions
                .iter()
                .filter(|(_, h)| h.grant.workspace_id == Some(workspace_id))
                .map(|(id, _)| *id)
                .collect();
            ids.extend(
                inner
                    .held
                    .iter()
                    .filter(|(_, h)| h.grant.workspace_id == Some(workspace_id))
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

    tokio::select! {
        () = cancel.cancelled() => {
            let _ = poll_fn(|cx| conn.poll_close(cx)).await;
        }
        () = driver => {
            cancel.cancel();
        }
    }

    for tx in pending_opens {
        let _ = tx.send(Err(Error::SessionClosed));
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
