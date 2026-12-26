//! HTTP/WS/SSE `Proxy` exported as a standard `tower::Service<Request<Body>>` and Axum router
//! so `selfhosted/apps/server` embeds it directly and `managed/apps/edge` wraps it with private `tower::Layer`s.

use std::convert::Infallible;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, State};
use axum::http::header::{CONNECTION, CONTENT_LENGTH, HOST, UPGRADE, WWW_AUTHENTICATE};
use axum::http::{Extensions, HeaderMap, Method, Request, Response, StatusCode, Uri};
use axum::routing::get;
use bytes::Bytes;
use futures_util::StreamExt;
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use telpora_protocol::{
    AuthRequest, CONNECT_PATH, ControlFrame, Reject, RejectCode, StreamHeader, StreamKind, VERSION,
    extract_bearer, reject_query_token,
};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tower::Service;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::client::Client;
use crate::fallback::{Fallback, OfflineReason, UPSTREAM_DOWN_HEADER};
use crate::policy;
use crate::pool::{Pool, TunnelStream, server_yamux};
use crate::store::Store;
use crate::throttle::{BandwidthLimiter, MeteredIo, THROTTLE_CHUNK_BYTES};
use crate::transport::{WsIo, read_control, write_control};

/// Request extension allowing outer `tower::Layer`s (such as trusted proxy/WireGuard layers)
/// to pass the verified visitor [`IpAddr`] to [`Proxy`].
#[derive(Debug, Clone, Copy)]
pub struct ClientIp(pub IpAddr);

const DEFAULT_MAX_HMAC_BODY_BYTES: usize = 10 * 1024 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// Composable HTTP/WS/SSE visitor proxy implementing [`tower::Service`].
pub struct Proxy<S: Store, C: Client, F: Fallback> {
    pool: Pool<S>,
    client: Arc<C>,
    fallback: Arc<F>,
}

impl<S: Store, C: Client, F: Fallback> Clone for Proxy<S, C, F> {
    fn clone(&self) -> Self {
        Self {
            pool: self.pool.clone(),
            client: Arc::clone(&self.client),
            fallback: Arc::clone(&self.fallback),
        }
    }
}

impl<S: Store, C: Client, F: Fallback> Proxy<S, C, F> {
    #[must_use]
    pub fn new(pool: Pool<S>, client: Arc<C>, fallback: Arc<F>) -> Self {
        Self {
            pool,
            client,
            fallback,
        }
    }

    #[must_use]
    pub fn pool(&self) -> &Pool<S> {
        &self.pool
    }

    /// Returns an Axum [`Router`] mounting the WSS tunnel control endpoint (`/_telpora/connect`)
    /// and forwarding all other traffic through this [`Proxy`].
    pub fn into_router(self) -> Router {
        let state = self.clone();
        Router::new()
            .route(CONNECT_PATH, get(handle_ws_connect::<S, C, F>))
            .with_state(state)
            .fallback_service(self)
    }

    /// Handles a single visitor HTTP/WS/SSE request.
    pub async fn handle_request(&self, req: Request<Body>) -> Response<Body> {
        let client_ip = extract_client_ip(&req);
        let Some(host) = extract_host(req.headers(), req.uri()) else {
            return plain_response(StatusCode::BAD_REQUEST, "missing Host header");
        };

        let Some(binding) = self.pool.resolve_http(&host).await else {
            let reason = if self.pool.is_http_grace_hold(&host).await {
                OfflineReason::GraceHold
            } else {
                OfflineReason::NotFound
            };
            return self.fallback.handle(&host, req, reason).await;
        };

        let runtime_limits = binding.session.limits.snapshot();

        // Enforce per-session RPM rate limit when configured.
        if let Some(max_rpm) = runtime_limits.max_requests_per_min {
            match self
                .pool
                .store()
                .check_rate_limit(binding.session.grant.session_id, max_rpm)
                .await
            {
                Ok(true) => {}
                Ok(false) => {
                    return plain_response(StatusCode::TOO_MANY_REQUESTS, "rate limit exceeded");
                }
                Err(err) => {
                    warn!(error = %err, "store rate limit check failed");
                }
            }
        }

        // Evaluate public header-level policies (IpAllow, BasicAuth).
        if let Some(pol) = &binding.route.policy
            && let Err(denied) = policy::evaluate_headers(client_ip, req.headers(), pol)
        {
            return policy_denied_response(denied);
        }

        // Evaluate HMAC policy if configured (buffers body up to payload cap),
        // or enforce `max_payload_bytes` and meter `bytes_in` for all non-HMAC requests.
        let max_payload_bytes = runtime_limits.max_payload_bytes;
        if let Some(limit) = max_payload_bytes
            && let Some(content_length) = req
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
            && content_length > limit
        {
            return plain_response(StatusCode::PAYLOAD_TOO_LARGE, "request body exceeds limit");
        }

        let (mut parts, body) = req.into_parts();

        // Normalize absolute-form HTTP/2 URIs to origin-form for HTTP/1.1 local servers,
        // and ensure a single Host header is preserved without duplication.
        if parts.uri.scheme().is_some() || parts.uri.authority().is_some() {
            if !parts.headers.contains_key(HOST)
                && let Some(auth) = parts.uri.authority()
                && let Ok(hv) = axum::http::HeaderValue::from_str(auth.as_str())
            {
                parts.headers.insert(HOST, hv);
            }
            let pq = parts
                .uri
                .path_and_query()
                .map(|p| p.as_str())
                .unwrap_or("/");
            if let Ok(origin_uri) = pq.parse::<Uri>() {
                parts.uri = origin_uri;
            }
        }

        let is_ws = is_websocket_upgrade(&parts.headers);
        let fallback_buf_limit = if is_ws {
            None
        } else {
            self.fallback
                .upstream_down_buffer_limit(&host, &parts.method, &parts.headers)
                .await
        };
        let mut fallback_snapshot: Option<(Method, Uri, HeaderMap, Bytes)> = None;

        let (forward_body, body_bytes_in): (Body, u64) =
            if let Some(hmac_pol) = binding.route.policy.as_ref().and_then(|p| p.hmac.as_ref()) {
                let max_bytes = max_payload_bytes.map_or(DEFAULT_MAX_HMAC_BODY_BYTES, |b| {
                    usize::try_from(b).unwrap_or(DEFAULT_MAX_HMAC_BODY_BYTES)
                });
                match http_body_util::Limited::new(body, max_bytes)
                    .collect()
                    .await
                {
                    Ok(collected) => {
                        let bytes = collected.to_bytes();
                        if let Err(denied) = policy::check_hmac(&parts.headers, &bytes, hmac_pol) {
                            return policy_denied_response(denied);
                        }
                        if let Some(limit) = fallback_buf_limit
                            && bytes.len() <= limit
                        {
                            fallback_snapshot = Some((
                                parts.method.clone(),
                                parts.uri.clone(),
                                parts.headers.clone(),
                                bytes.clone(),
                            ));
                        }
                        let len = bytes.len() as u64;
                        let throttled = MeteredRequestBody {
                            inner: Body::from(bytes),
                            meter: Arc::clone(&binding.session.meter),
                            limiter: Arc::clone(&binding.session.limiter),
                            seen: 0,
                            limit: None,
                            meter_bytes: false,
                            pending_data: None,
                            sleep: None,
                        };
                        (Body::new(throttled), len)
                    }
                    Err(_) => {
                        return plain_response(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "request body exceeds limit",
                        );
                    }
                }
            } else if let Some(limit) = fallback_buf_limit {
                let declared_exceeds = parts
                    .headers
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<usize>().ok())
                    .is_some_and(|len| len > limit);
                if declared_exceeds {
                    let metered_in = MeteredRequestBody {
                        inner: body,
                        meter: Arc::clone(&binding.session.meter),
                        limiter: Arc::clone(&binding.session.limiter),
                        seen: 0,
                        limit: max_payload_bytes,
                        meter_bytes: true,
                        pending_data: None,
                        sleep: None,
                    };
                    (Body::new(metered_in), 0)
                } else {
                    match collect_body_up_to(body, limit).await {
                        Ok(CollectedBody::Full(bytes)) => {
                            let len = bytes.len() as u64;
                            if let Some(max) = max_payload_bytes
                                && len > max
                            {
                                return plain_response(
                                    StatusCode::PAYLOAD_TOO_LARGE,
                                    "request body exceeds limit",
                                );
                            }
                            fallback_snapshot = Some((
                                parts.method.clone(),
                                parts.uri.clone(),
                                parts.headers.clone(),
                                bytes.clone(),
                            ));
                            let throttled = MeteredRequestBody {
                                inner: Body::from(bytes),
                                meter: Arc::clone(&binding.session.meter),
                                limiter: Arc::clone(&binding.session.limiter),
                                seen: 0,
                                limit: None,
                                meter_bytes: false,
                                pending_data: None,
                                sleep: None,
                            };
                            (Body::new(throttled), len)
                        }
                        Ok(CollectedBody::Exceeded(chained_body)) => {
                            let metered_in = MeteredRequestBody {
                                inner: chained_body,
                                meter: Arc::clone(&binding.session.meter),
                                limiter: Arc::clone(&binding.session.limiter),
                                seen: 0,
                                limit: max_payload_bytes,
                                meter_bytes: true,
                                pending_data: None,
                                sleep: None,
                            };
                            (Body::new(metered_in), 0)
                        }
                        Err(_) => {
                            return plain_response(
                                StatusCode::BAD_REQUEST,
                                "failed reading request body",
                            );
                        }
                    }
                }
            } else {
                let metered_in = MeteredRequestBody {
                    inner: body,
                    meter: Arc::clone(&binding.session.meter),
                    limiter: Arc::clone(&binding.session.limiter),
                    seen: 0,
                    limit: max_payload_bytes,
                    meter_bytes: true,
                    pending_data: None,
                    sleep: None,
                };
                (Body::new(metered_in), 0)
            };

        let mut req = Request::from_parts(parts, forward_body);
        let trace_id = Uuid::new_v4();
        let header = StreamHeader {
            kind: if is_ws {
                StreamKind::Ws
            } else {
                StreamKind::Http
            },
            route_id: binding.route.id.clone(),
            client_ip: client_ip.to_string(),
            host: Some(host.clone()),
            tls_sni: Some(host.clone()),
            trace_id,
        };

        let stream = match binding.session.open_stream(&header).await {
            Ok(s) => s,
            Err(_) => {
                return self
                    .fallback
                    .handle(&host, req, OfflineReason::UpstreamUnavailable)
                    .await;
            }
        };

        binding.session.meter.inc_requests();
        if body_bytes_in > 0 {
            binding.session.meter.add_in(body_bytes_in);
        }

        // Capture visitor upgrade future before handing the request to Hyper.
        let visitor_upgrade = if is_ws {
            Some(hyper::upgrade::on(&mut req))
        } else {
            None
        };

        let (mut sender, conn) = match hyper::client::conn::http1::Builder::new()
            .handshake(TokioIo::new(stream))
            .await
        {
            Ok(pair) => pair,
            Err(err) => {
                debug!(error = %err, "hyper http1 handshake over yamux failed");
                return plain_response(StatusCode::BAD_GATEWAY, "upstream handshake failed");
            }
        };

        if is_ws {
            tokio::spawn(async move {
                if let Err(err) = conn.with_upgrades().await {
                    debug!(error = %err, "ws yamux http1 upgrade driver ended");
                }
            });
        } else {
            tokio::spawn(async move {
                if let Err(err) = conn.await {
                    debug!(error = %err, "http1 yamux driver ended");
                }
            });
        }

        let mut upstream_resp = match sender.send_request(req).await {
            Ok(r) => r,
            Err(err) => {
                debug!(error = %err, "upstream request over yamux failed");
                return plain_response(StatusCode::BAD_GATEWAY, "upstream request failed");
            }
        };

        // If the connected tunnel reported that its local target is unreachable (`502` +
        // `x-telpora-upstream-down`), hand the buffered request to `Fallback` (e.g. Always-200
        // offline webhook inbox capture) instead of returning a bare `502` to the sender.
        if upstream_resp.status() == StatusCode::BAD_GATEWAY
            && upstream_resp.headers().contains_key(UPSTREAM_DOWN_HEADER)
            && let Some((saved_method, saved_uri, saved_headers, saved_body)) = fallback_snapshot
        {
            let mut fb_req = Request::new(Body::from(saved_body));
            *fb_req.method_mut() = saved_method;
            *fb_req.uri_mut() = saved_uri;
            *fb_req.headers_mut() = saved_headers;
            fb_req.extensions_mut().insert(ClientIp(client_ip));
            return self
                .fallback
                .handle(&host, fb_req, OfflineReason::UpstreamUnavailable)
                .await;
        }
        upstream_resp.headers_mut().remove(UPSTREAM_DOWN_HEADER);

        // Handle WebSocket 101 Switching Protocols bidirectional tunnel.
        if is_ws && upstream_resp.status() == StatusCode::SWITCHING_PROTOCOLS {
            let upstream_upgrade = hyper::upgrade::on(&mut upstream_resp);
            let meter = Arc::clone(&binding.session.meter);
            let limiter = Arc::clone(&binding.session.limiter);
            let cancel = binding.session.cancel.clone();
            if let Some(visitor_upgrade) = visitor_upgrade {
                tokio::spawn(async move {
                    let Ok(visitor_io) = visitor_upgrade.await else {
                        return;
                    };
                    let Ok(upstream_io) = upstream_upgrade.await else {
                        return;
                    };
                    let mut v = MeteredIo::new(TokioIo::new(visitor_io), meter, limiter, None);
                    let mut u = TokioIo::new(upstream_io);
                    tokio::select! {
                        () = cancel.cancelled() => {}
                        _ = tokio::io::copy_bidirectional(&mut v, &mut u) => {}
                    }
                });
            }
        }

        // Convert Hyper `Incoming` directly into Axum `Body` with zero intermediate buffering
        // so Server-Sent Events (SSE) chunks flush immediately to the visitor.
        let (resp_parts, incoming) = upstream_resp.into_parts();
        let metered_body = MeteredBody {
            inner: incoming,
            meter: Arc::clone(&binding.session.meter),
            limiter: Arc::clone(&binding.session.limiter),
            pending_data: None,
            sleep: None,
        };
        Response::from_parts(resp_parts, Body::new(metered_body))
    }
}

impl<S, C, F> Service<Request<Body>> for Proxy<S, C, F>
where
    S: Store,
    C: Client,
    F: Fallback,
{
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, req: Request<Body>) -> Self::Future {
        let proxy = self.clone();
        Box::pin(async move { Ok(proxy.handle_request(req).await) })
    }
}

/// WSS tunnel control-plane upgrade handler (`GET /_telpora/connect`).
async fn handle_ws_connect<S: Store, C: Client, F: Fallback>(
    State(proxy): State<Proxy<S, C, F>>,
    uri: Uri,
    headers: HeaderMap,
    extensions: Extensions,
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response<Body> {
    if reject_query_token(uri.query()).is_err() {
        return plain_response(
            StatusCode::UNAUTHORIZED,
            "tokens are forbidden in query strings",
        );
    }

    let Some(raw_auth) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return plain_response(
            StatusCode::UNAUTHORIZED,
            "missing Authorization Bearer header",
        );
    };

    let Ok(token) = extract_bearer(raw_auth) else {
        return plain_response(
            StatusCode::UNAUTHORIZED,
            "invalid Authorization Bearer header",
        );
    };

    let Ok(ws) = ws else {
        return plain_response(StatusCode::UPGRADE_REQUIRED, "websocket upgrade required");
    };

    let token = token.to_owned();
    let workspace_id = headers
        .get("x-telpora-workspace")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| uuid::Uuid::parse_str(s.trim()).ok());
    let client_ip = extensions
        .get::<ClientIp>()
        .map(|ClientIp(ip)| ip.to_string())
        .or_else(|| {
            extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|ConnectInfo(addr)| addr.ip().to_string())
        })
        .unwrap_or_else(|| IpAddr::V4(Ipv4Addr::LOCALHOST).to_string());

    ws.on_upgrade(move |socket| async move {
        if let Err(err) = run_tunnel_session(proxy, socket, token, workspace_id, client_ip).await {
            debug!(error = %err, "tunnel session terminated");
        }
    })
}

async fn run_tunnel_session<S: Store, C: Client, F: Fallback>(
    proxy: Proxy<S, C, F>,
    socket: axum::extract::ws::WebSocket,
    token: String,
    workspace_id: Option<uuid::Uuid>,
    client_ip: String,
) -> Result<(), crate::Error> {
    let io = WsIo::new(socket);
    let mut conn = server_yamux(io);

    // Wait for Stream 0 opened by client carrying ControlFrame::Hello (bounded by HANDSHAKE_TIMEOUT).
    let mut control_stream = tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        std::future::poll_fn(|cx| conn.poll_next_inbound(cx)),
    )
    .await
    .map_err(|_| crate::Error::SessionClosed)?
    .ok_or(crate::Error::SessionClosed)?
    .map_err(|e| crate::Error::Yamux(e.to_string()))?;

    let mut control_io = tokio_util::compat::FuturesAsyncReadCompatExt::compat(&mut control_stream);
    let hello = tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        drive_while(&mut conn, read_control(&mut control_io)),
    )
    .await
    .map_err(|_| crate::Error::SessionClosed)???;

    let ControlFrame::Hello {
        protocol_version,
        client_version,
        requested_region,
        resume_session_id,
        reconnect_token,
        routes,
    } = hello
    else {
        send_reject_and_close(
            &mut conn,
            &mut control_io,
            Reject {
                code: RejectCode::InvalidRequest,
                message: "expected Hello frame on stream 0".into(),
                retry_after_secs: None,
            },
        )
        .await;
        return Err(crate::Error::SessionClosed);
    };

    if protocol_version != VERSION {
        send_reject_and_close(
            &mut conn,
            &mut control_io,
            Reject {
                code: RejectCode::ClientOutdated,
                message: format!("unsupported protocol version {protocol_version}"),
                retry_after_secs: None,
            },
        )
        .await;
        return Err(crate::Error::Protocol(
            telpora_protocol::Error::UnsupportedVersion(protocol_version),
        ));
    }

    // Attempt fast in-memory grace-hold resume if reconnect token matches; otherwise authenticate via Client.
    let grant = if let (Some(sid), Some(rtok)) = (resume_session_id, reconnect_token.as_deref()) {
        if let Some(resumed) = proxy.pool.validate_reconnect(sid, rtok).await {
            resumed
        } else {
            authenticate_via_client(
                &proxy,
                &mut conn,
                &mut control_io,
                AuthRequest {
                    token,
                    client_version,
                    edge_id: proxy.pool.edge_id().to_owned(),
                    requested_region,
                    resume_session_id,
                    reconnect_token,
                    routes,
                    client_ip,
                    workspace_id,
                },
            )
            .await?
        }
    } else {
        authenticate_via_client(
            &proxy,
            &mut conn,
            &mut control_io,
            AuthRequest {
                token,
                client_version,
                edge_id: proxy.pool.edge_id().to_owned(),
                requested_region,
                resume_session_id,
                reconnect_token,
                routes,
                client_ip,
                workspace_id,
            },
        )
        .await?
    };

    let grant_frame = ControlFrame::from_grant(&grant)?;
    let (inbound_tx, _inbound_rx) = mpsc::channel::<TunnelStream>(8);

    // Register into pool BEFORE sending Grant so visitor traffic can immediately resolve the route.
    let handle = match proxy.pool.try_register(grant, conn, Some(inbound_tx)).await {
        Ok(h) => h,
        Err((crate::Error::RouteTaken(host), mut conn)) => {
            send_reject_and_close(
                &mut conn,
                &mut control_io,
                Reject {
                    code: RejectCode::RouteTaken,
                    message: format!("route already active: {host}"),
                    retry_after_secs: None,
                },
            )
            .await;
            return Err(crate::Error::RouteTaken(host));
        }
        Err((err, _conn)) => return Err(err),
    };

    // Now that Yamux driver is running in background, write Grant. If writing fails,
    // immediately clean up the registered handle and Store locks so nothing leaks (`POST-H33`).
    if let Err(err) = write_control(&mut control_io, &grant_frame).await {
        proxy
            .pool
            .disconnect_handle_with_grace(&handle, true, Arc::clone(&proxy.client))
            .await;
        return Err(err);
    }
    let _ = control_io.flush().await;

    // Enforce immutable session deadline (`handle.expires_at`) across reconnects (`POST-H32`).
    if let Some(deadline) = handle.expires_at {
        let timer_handle = handle.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = timer_handle.cancel.cancelled() => {}
                () = tokio::time::sleep_until(deadline) => {
                    timer_handle.trigger_force_close("session_expired");
                }
            }
        });
    }

    let mut skip_grace = false;
    loop {
        tokio::select! {
            () = handle.cancel.cancelled() => {
                // Only skip grace-hold on server-initiated cancellation (max_session_seconds,
                // lost lock, force_disconnect). Abrupt client transport EOF also cancels the
                // Yamux driver token and MUST still enter grace-hold (`POST-H32`).
                if handle.force_close.load(std::sync::atomic::Ordering::Acquire) {
                    skip_grace = true;
                    let reason = handle.force_close_reason_or_default();
                    let _ = write_control(
                        &mut control_io,
                        &ControlFrame::Shutdown { reason },
                    )
                    .await;
                    let _ = control_io.flush().await;
                    let _ = control_io.shutdown().await;
                }
                break;
            }
            frame = read_control(&mut control_io) => {
                match frame {
                    Ok(ControlFrame::Ping { nonce }) => {
                        if write_control(&mut control_io, &ControlFrame::Pong { nonce }).await.is_err() {
                            break;
                        }
                    }
                    Ok(ControlFrame::Shutdown { .. }) => {
                        skip_grace = true;
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    }

    proxy
        .pool
        .disconnect_handle_with_grace(&handle, skip_grace, Arc::clone(&proxy.client))
        .await;
    Ok(())
}

/// Polls `conn.poll_next_inbound` concurrently while awaiting `fut` so multi-frame Yamux
/// handshakes and outbound `ControlFrame::Reject` writes make progress before `drive_yamux` starts.
async fn drive_while<T, F, O>(conn: &mut yamux::Connection<T>, fut: F) -> Result<O, crate::Error>
where
    T: futures_util::io::AsyncRead + futures_util::io::AsyncWrite + Unpin,
    F: Future<Output = O>,
{
    tokio::pin!(fut);
    std::future::poll_fn(|cx| {
        loop {
            match conn.poll_next_inbound(cx) {
                Poll::Ready(Some(Ok(_))) => {}
                Poll::Ready(Some(Err(err))) => {
                    return Poll::Ready(Err(crate::Error::Yamux(err.to_string())));
                }
                Poll::Ready(None) => return Poll::Ready(Err(crate::Error::SessionClosed)),
                Poll::Pending => break,
            }
        }
        if let Poll::Ready(out) = fut.as_mut().poll(cx) {
            let _ = conn.poll_next_inbound(cx);
            return Poll::Ready(Ok(out));
        }
        Poll::Pending
    })
    .await
}

async fn send_reject_and_close<T, W>(
    conn: &mut yamux::Connection<T>,
    control_io: &mut W,
    reject: Reject,
) where
    T: futures_util::io::AsyncRead + futures_util::io::AsyncWrite + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let frame = ControlFrame::Reject(reject);
    let _ = tokio::time::timeout(
        Duration::from_secs(3),
        drive_while(conn, async {
            let _ = write_control(control_io, &frame).await;
            let _ = control_io.flush().await;
            let _ = control_io.shutdown().await;
        }),
    )
    .await;
    // Drain outbound Yamux DATA/FIN frames to the WebSocket and let the client read Reject
    // before sending GoAway/TCP FIN (exits immediately once peer closes, capped at 100ms).
    let _ = tokio::time::timeout(
        Duration::from_millis(100),
        drive_while(conn, std::future::pending::<()>()),
    )
    .await;
    let _ = tokio::time::timeout(
        Duration::from_secs(2),
        std::future::poll_fn(|cx| conn.poll_close(cx)),
    )
    .await;
}

async fn authenticate_via_client<S: Store, C: Client, F: Fallback, T, W>(
    proxy: &Proxy<S, C, F>,
    conn: &mut yamux::Connection<T>,
    control_io: &mut W,
    req: AuthRequest,
) -> Result<telpora_protocol::Grant, crate::Error>
where
    T: futures_util::io::AsyncRead + futures_util::io::AsyncWrite + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    match proxy.client.authenticate(req).await? {
        Ok(grant) => Ok(grant),
        Err(reject) => {
            send_reject_and_close(conn, control_io, reject).await;
            Err(crate::Error::SessionClosed)
        }
    }
}

/// Streams visitor request body chunks while enforcing optional `max_payload_bytes`,
/// accounting exact `bytes_in`, and pacing via the session's [`BandwidthLimiter`].
struct MeteredRequestBody {
    inner: Body,
    meter: Arc<crate::meter::Meter>,
    limiter: Arc<BandwidthLimiter>,
    seen: u64,
    limit: Option<u64>,
    meter_bytes: bool,
    pending_data: Option<bytes::Bytes>,
    sleep: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl hyper::body::Body for MeteredRequestBody {
    type Data = bytes::Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        if let Some(sleep) = self.sleep.as_mut() {
            match sleep.as_mut().poll(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(()) => self.sleep = None,
            }
        }

        if let Some(mut data) = self.pending_data.take() {
            let chunk = if self.limiter.is_limited() && data.len() > THROTTLE_CHUNK_BYTES {
                let c = data.split_to(THROTTLE_CHUNK_BYTES);
                self.pending_data = Some(data);
                c
            } else {
                data
            };
            let len = chunk.len() as u64;
            if self.meter_bytes {
                self.meter.add_in(len);
            }
            let wait = self.limiter.reserve(len);
            if !wait.is_zero() {
                self.sleep = Some(Box::pin(tokio::time::sleep(wait)));
            }
            return Poll::Ready(Some(Ok(hyper::body::Frame::data(chunk))));
        }

        match Pin::new(&mut self.inner).poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => {
                if frame.is_data() {
                    let mut data = match frame.into_data() {
                        Ok(d) => d,
                        Err(orig) => return Poll::Ready(Some(Ok(orig))),
                    };
                    let total_len = data.len() as u64;
                    self.seen = self.seen.saturating_add(total_len);
                    if let Some(limit) = self.limit
                        && self.seen > limit
                    {
                        return Poll::Ready(Some(Err(axum::Error::new(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "request body exceeds limit",
                        )))));
                    }
                    if data.is_empty() {
                        return Poll::Ready(Some(Ok(hyper::body::Frame::data(data))));
                    }
                    let chunk = if self.limiter.is_limited() && data.len() > THROTTLE_CHUNK_BYTES {
                        let c = data.split_to(THROTTLE_CHUNK_BYTES);
                        self.pending_data = Some(data);
                        c
                    } else {
                        data
                    };
                    let len = chunk.len() as u64;
                    if self.meter_bytes {
                        self.meter.add_in(len);
                    }
                    let wait = self.limiter.reserve(len);
                    if !wait.is_zero() {
                        self.sleep = Some(Box::pin(tokio::time::sleep(wait)));
                    }
                    Poll::Ready(Some(Ok(hyper::body::Frame::data(chunk))))
                } else {
                    Poll::Ready(Some(Ok(frame)))
                }
            }
            other => other,
        }
    }
}

/// Streams Hyper response chunks zero-buffered while accounting exact `bytes_out`
/// and pacing via the session's [`BandwidthLimiter`].
struct MeteredBody {
    inner: hyper::body::Incoming,
    meter: Arc<crate::meter::Meter>,
    limiter: Arc<BandwidthLimiter>,
    pending_data: Option<bytes::Bytes>,
    sleep: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl hyper::body::Body for MeteredBody {
    type Data = bytes::Bytes;
    type Error = hyper::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        if let Some(sleep) = self.sleep.as_mut() {
            match sleep.as_mut().poll(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(()) => self.sleep = None,
            }
        }

        if let Some(mut data) = self.pending_data.take() {
            let chunk = if self.limiter.is_limited() && data.len() > THROTTLE_CHUNK_BYTES {
                let c = data.split_to(THROTTLE_CHUNK_BYTES);
                self.pending_data = Some(data);
                c
            } else {
                data
            };
            let len = chunk.len() as u64;
            self.meter.add_out(len);
            let wait = self.limiter.reserve(len);
            if !wait.is_zero() {
                self.sleep = Some(Box::pin(tokio::time::sleep(wait)));
            }
            return Poll::Ready(Some(Ok(hyper::body::Frame::data(chunk))));
        }

        match Pin::new(&mut self.inner).poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => {
                if frame.is_data() {
                    let mut data = match frame.into_data() {
                        Ok(d) => d,
                        Err(orig) => return Poll::Ready(Some(Ok(orig))),
                    };
                    if data.is_empty() {
                        return Poll::Ready(Some(Ok(hyper::body::Frame::data(data))));
                    }
                    let chunk = if self.limiter.is_limited() && data.len() > THROTTLE_CHUNK_BYTES {
                        let c = data.split_to(THROTTLE_CHUNK_BYTES);
                        self.pending_data = Some(data);
                        c
                    } else {
                        data
                    };
                    let len = chunk.len() as u64;
                    self.meter.add_out(len);
                    let wait = self.limiter.reserve(len);
                    if !wait.is_zero() {
                        self.sleep = Some(Box::pin(tokio::time::sleep(wait)));
                    }
                    Poll::Ready(Some(Ok(hyper::body::Frame::data(chunk))))
                } else {
                    Poll::Ready(Some(Ok(frame)))
                }
            }
            other => other,
        }
    }
}

fn extract_host(headers: &HeaderMap, uri: &Uri) -> Option<String> {
    let raw = headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| uri.host())?
        .trim();
    let host = if let Some(rest) = raw.strip_prefix('[') {
        // Bracketed IPv6 literal: `[::1]:8080` or `[::1]`
        let end = rest.find(']')?;
        &raw[..=end + 1]
    } else {
        raw.split(':').next().unwrap_or(raw).trim()
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

fn extract_client_ip(req: &Request<Body>) -> IpAddr {
    if let Some(ClientIp(ip)) = req.extensions().get::<ClientIp>() {
        return *ip;
    }
    if let Some(ConnectInfo(addr)) = req.extensions().get::<ConnectInfo<SocketAddr>>() {
        return addr.ip();
    }
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}

fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    let has_upgrade = headers
        .get_all(UPGRADE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|tok| tok.trim().eq_ignore_ascii_case("websocket"));
    let has_conn = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|tok| tok.trim().eq_ignore_ascii_case("upgrade"));
    has_upgrade && has_conn
}

fn plain_response(status: StatusCode, body: &'static str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("content-type", "text/plain; charset=utf-8")
        .body(Body::from(body))
        .expect("valid plain response")
}

fn policy_denied_response(denied: policy::PolicyDenied) -> Response<Body> {
    let mut builder = Response::builder()
        .status(denied.status)
        .header("content-type", "text/plain; charset=utf-8");
    if let Some(auth) = denied.www_authenticate {
        builder = builder.header(WWW_AUTHENTICATE, auth);
    }
    builder
        .body(Body::from(denied.message))
        .expect("valid policy denied response")
}

enum CollectedBody {
    Full(Bytes),
    Exceeded(Body),
}

async fn collect_body_up_to(mut body: Body, limit: usize) -> Result<CollectedBody, axum::Error> {
    let mut buf = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame?;
        if let Ok(chunk) = frame.into_data() {
            if buf.len().saturating_add(chunk.len()) <= limit {
                buf.extend_from_slice(&chunk);
            } else {
                let mut prefix: Vec<Result<Bytes, axum::Error>> = Vec::with_capacity(2);
                if !buf.is_empty() {
                    prefix.push(Ok(Bytes::from(buf)));
                }
                prefix.push(Ok(chunk));
                let chained = futures_util::stream::iter(prefix).chain(body.into_data_stream());
                return Ok(CollectedBody::Exceeded(Body::from_stream(chained)));
            }
        }
    }
    Ok(CollectedBody::Full(Bytes::from(buf)))
}
