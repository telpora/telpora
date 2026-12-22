//! WSS + Yamux tunnel client with Stream 0 control framing (`Hello`/`Grant`/`Ping`/`Shutdown`),
//! automatic grace-hold reconnect using `(session_id, reconnect_token)`, and Streams 1..N
//! local forwarding (`forwarder`) with Breakpoints, Local Mocks, WS/SSE capture, and Inspector tap.

pub mod config;
pub mod forwarder;
pub mod manager;
pub mod proxy_warnings;
pub mod stack;

use std::collections::HashMap;
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures_util::{Sink, Stream};
use telpora_protocol::{
    ControlFrame, Grant, MAX_FRAME_BYTES, Reject, RouteRequest, StreamHeader, VERSION,
    decode_control, decode_stream_header, encode_control,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tokio_util::compat::{Compat, FuturesAsyncReadCompatExt, TokioAsyncReadCompatExt};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::inspector::Inspector;
use crate::tunnel::forwarder::{
    LocalTarget, TunnelRouteTable, TunnelRoutingMap, build_local_http_client, handle_stream,
};
use crate::{Error, Result};

/// Reconnect backoff configuration for transient tunnel disconnects.
#[derive(Debug, Clone)]
pub struct ReconnectPolicy {
    pub enabled: bool,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    pub max_attempts: Option<u32>,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            initial_backoff: Duration::from_millis(250),
            max_backoff: Duration::from_secs(10),
            max_attempts: None,
        }
    }
}

/// Async callback invoked on initial connect and every reconnect to supply a fresh
/// Bearer token (e.g. via [`crate::daemon::refresh::TokenRefreshCoordinator`]).
pub type TokenProvider = Arc<
    dyn Fn() -> Pin<Box<dyn std::future::Future<Output = Result<String>> + Send>> + Send + Sync,
>;

/// Configuration for opening a Telpora tunnel session.
#[derive(Clone)]
pub struct TunnelConfig {
    /// Edge WebSocket URL (e.g. `wss://edge.example.com/_telpora/connect` or `ws://127.0.0.1:8080/_telpora/connect`).
    pub edge_ws_url: String,
    /// Bearer API token sent strictly via `Authorization: Bearer <token>` header.
    pub token: String,
    /// Optional dynamic token provider used on reconnects to silently refresh OAuth tokens.
    pub token_provider: Option<TokenProvider>,
    /// Optional Telpora Cloud workspace ID sent via `X-Telpora-Workspace`.
    pub workspace_id: Option<Uuid>,
    /// Client version string reported in `ControlFrame::Hello`.
    pub client_version: String,
    /// Optional region slug requested by the client.
    pub requested_region: Option<String>,
    /// Routes to register on the edge.
    pub routes: Vec<RouteRequest>,
    /// Automatic reconnect policy using `(session_id, reconnect_token)`.
    pub reconnect: ReconnectPolicy,
    /// Optional local HTTP/WS/SSE inspector to capture forwarded exchanges and run Breakpoints/Mocks.
    pub inspector: Option<Inspector>,
}

/// Lifecycle events emitted by a running [`TunnelHandle`].
#[derive(Debug, Clone)]
pub enum TunnelEvent {
    Connected(Grant),
    Reconnecting {
        attempt: u32,
        session_id: Uuid,
        delay: Duration,
    },
    Warning(String),
    RouteChanged {
        host: String,
        new_edge_id: String,
        new_session_id: Uuid,
    },
    Rejected(Reject),
    Shutdown(String),
}

/// Running tunnel handle allowing callers to observe the active [`Grant`], subscribe to
/// lifecycle events, and initiate graceful shutdown.
#[derive(Clone)]
pub struct TunnelHandle {
    grant_rx: watch::Receiver<Option<Grant>>,
    events: broadcast::Sender<TunnelEvent>,
    cancel: CancellationToken,
}

impl TunnelHandle {
    /// Returns the most recently granted [`Grant`], if connected.
    #[must_use]
    pub fn current_grant(&self) -> Option<Grant> {
        self.grant_rx.borrow().clone()
    }

    /// Subscribes to tunnel lifecycle events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<TunnelEvent> {
        self.events.subscribe()
    }

    /// Signals graceful shutdown of the tunnel session and reconnect loop.
    pub fn shutdown(&self) {
        self.cancel.cancel();
    }

    /// Returns `true` if shutdown has been requested.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

/// Connects to the edge WSS endpoint with default single-target local routing per route.
pub async fn connect(config: TunnelConfig) -> Result<TunnelHandle> {
    connect_with_routing(config, HashMap::new()).await
}

/// Connects to the edge WSS endpoint with explicit per-route [`TunnelRoutingMap`]
/// (supporting path-prefix `--route`, `--host-header`, custom headers, and `--prevent-cors`).
pub async fn connect_with_routing(
    config: TunnelConfig,
    routing: TunnelRoutingMap,
) -> Result<TunnelHandle> {
    if config.token.trim().is_empty() {
        return Err(Error::Tunnel("Bearer token must not be empty".into()));
    }
    if config.edge_ws_url.contains("token=") || config.edge_ws_url.contains("access_token=") {
        return Err(Error::Tunnel(
            "tokens are forbidden in WebSocket query strings; use Authorization Bearer header"
                .into(),
        ));
    }

    let (events_tx, _) = broadcast::channel(64);
    let (grant_tx, grant_rx) = watch::channel(None);
    let cancel = CancellationToken::new();

    // Perform initial handshake synchronously so callers immediately get Grant or Reject/Error.
    let initial = establish_session(&config, None).await?;
    let first_grant = initial.grant.clone();
    let _ = grant_tx.send(Some(first_grant.clone()));
    let _ = events_tx.send(TunnelEvent::Connected(first_grant));

    let driver_cancel = cancel.clone();
    let driver_events = events_tx.clone();
    let driver_grant = grant_tx;
    let routing = Arc::new(routing);
    let http_client = build_local_http_client();

    tokio::spawn(async move {
        let mut resume_state = Some((
            initial.grant.session_id,
            initial.grant.reconnect_token.clone(),
        ));
        let outcome = drive_session(
            initial,
            Arc::clone(&routing),
            config.inspector.clone(),
            http_client.clone(),
            driver_events.clone(),
            driver_cancel.clone(),
        )
        .await;

        if matches!(outcome, SessionEnd::Shutdown | SessionEnd::Cancelled)
            || !config.reconnect.enabled
        {
            return;
        }

        let mut attempt: u32 = 0;
        let mut backoff = config.reconnect.initial_backoff;

        loop {
            if driver_cancel.is_cancelled() {
                break;
            }
            attempt = attempt.saturating_add(1);
            if let Some(max) = config.reconnect.max_attempts
                && attempt > max
            {
                break;
            }

            if let Some((sid, _)) = resume_state {
                let _ = driver_events.send(TunnelEvent::Reconnecting {
                    attempt,
                    session_id: sid,
                    delay: backoff,
                });
            }

            tokio::select! {
                () = driver_cancel.cancelled() => break,
                () = tokio::time::sleep(backoff) => {}
            }

            match establish_session(&config, resume_state.clone()).await {
                Ok(next) => {
                    attempt = 0;
                    backoff = config.reconnect.initial_backoff;
                    resume_state =
                        Some((next.grant.session_id, next.grant.reconnect_token.clone()));
                    let _ = driver_grant.send(Some(next.grant.clone()));
                    let _ = driver_events.send(TunnelEvent::Connected(next.grant.clone()));
                    let end = drive_session(
                        next,
                        Arc::clone(&routing),
                        config.inspector.clone(),
                        http_client.clone(),
                        driver_events.clone(),
                        driver_cancel.clone(),
                    )
                    .await;
                    if matches!(end, SessionEnd::Shutdown | SessionEnd::Cancelled) {
                        break;
                    }
                }
                Err(Error::Rejected {
                    code,
                    message,
                    retry_after_secs,
                }) => {
                    let _ = driver_events.send(TunnelEvent::Rejected(Reject {
                        code,
                        message,
                        retry_after_secs,
                    }));
                    break;
                }
                Err(err) => {
                    warn!(attempt, error = %err, "tunnel reconnect attempt failed");
                    backoff = (backoff * 2).min(config.reconnect.max_backoff);
                }
            }
        }
    });

    Ok(TunnelHandle {
        grant_rx,
        events: events_tx,
        cancel,
    })
}

type ClientWs = WebSocketStream<MaybeTlsStream<TcpStream>>;
type ClientYamux = yamux::Connection<Compat<WsByteStream>>;

struct EstablishedSession {
    grant: Grant,
    conn: ClientYamux,
    control: yamux::Stream,
}

enum SessionEnd {
    Disconnected,
    Shutdown,
    Cancelled,
}

async fn establish_session(
    config: &TunnelConfig,
    resume: Option<(Uuid, String)>,
) -> Result<EstablishedSession> {
    let mut request = config
        .edge_ws_url
        .as_str()
        .into_client_request()
        .map_err(|e| Error::InvalidUrl(e.to_string()))?;
    let active_token = if let Some(provider) = &config.token_provider {
        provider().await?
    } else {
        config.token.clone()
    };
    let auth_val = format!("Bearer {active_token}")
        .parse()
        .map_err(|e: http::header::InvalidHeaderValue| Error::Tunnel(e.to_string()))?;
    request.headers_mut().insert("authorization", auth_val);
    if let Some(ws_id) = config.workspace_id {
        let ws_val = ws_id
            .to_string()
            .parse()
            .map_err(|e: http::header::InvalidHeaderValue| Error::Tunnel(e.to_string()))?;
        request.headers_mut().insert("x-telpora-workspace", ws_val);
    }

    let (ws, _resp) = tokio_tungstenite::connect_async(request)
        .await
        .map_err(|e| Error::Tunnel(format!("WebSocket connect failed: {e}")))?;

    let ws_io = WsByteStream::new(ws).compat();
    let mut cfg = yamux::Config::default();
    cfg.set_max_num_streams(512);
    let mut conn = yamux::Connection::new(ws_io, cfg, yamux::Mode::Client);

    let mut control = poll_fn(|cx| conn.poll_new_outbound(cx))
        .await
        .map_err(|e| Error::Tunnel(format!("failed opening Stream 0: {e}")))?;

    let (resume_session_id, reconnect_token) = match resume {
        Some((sid, tok)) => (Some(sid), Some(tok)),
        None => (None, None),
    };

    let hello = ControlFrame::Hello {
        protocol_version: VERSION,
        client_version: config.client_version.clone(),
        requested_region: config.requested_region.clone(),
        resume_session_id,
        reconnect_token,
        routes: config.routes.clone(),
    };

    let mut control_io = control.compat();
    let handshake_res = async {
        write_control(&mut control_io, &hello).await?;
        read_control(&mut control_io).await
    };

    let mut handshake_fut = Box::pin(handshake_res);
    let frame = loop {
        tokio::select! {
            res = &mut handshake_fut => break res?,
            inbound = poll_fn(|cx| conn.poll_next_inbound(cx)) => {
                match inbound {
                    Some(Ok(_)) => {}
                    Some(Err(err)) => {
                        return Err(Error::Tunnel(format!("yamux error during handshake: {err}")));
                    }
                    None => {
                        return Err(Error::Tunnel("edge closed connection during handshake".into()));
                    }
                }
            }
        }
    };
    drop(handshake_fut);
    control = control_io.into_inner();

    match frame {
        ControlFrame::Grant { .. } => {
            let grant = frame
                .parse_grant()?
                .ok_or_else(|| Error::Tunnel("empty grant frame".into()))?;
            Ok(EstablishedSession {
                grant,
                conn,
                control,
            })
        }
        ControlFrame::Reject(rej) => Err(Error::Rejected {
            code: rej.code,
            message: rej.message,
            retry_after_secs: rej.retry_after_secs,
        }),
        other => Err(Error::Tunnel(format!(
            "unexpected control frame during handshake: {other:?}"
        ))),
    }
}

async fn drive_session(
    session: EstablishedSession,
    custom_routing: Arc<TunnelRoutingMap>,
    inspector: Option<Inspector>,
    http_client: reqwest::Client,
    events: broadcast::Sender<TunnelEvent>,
    cancel: CancellationToken,
) -> SessionEnd {
    let EstablishedSession {
        grant,
        mut conn,
        control,
    } = session;

    let mut effective_routing: TunnelRoutingMap = HashMap::new();
    for route in &grant.routes {
        if let Some(existing) = custom_routing.get(&route.id) {
            effective_routing.insert(route.id.clone(), existing.clone());
        } else if let Ok(lt) = LocalTarget::parse(&route.target, false) {
            let scope = route.host.clone().unwrap_or_else(|| route.id.clone());
            effective_routing.insert(
                route.id.clone(),
                TunnelRouteTable::single(scope, Arc::new(lt)),
            );
        }
    }
    let effective_routing = Arc::new(effective_routing);

    let session_cancel = CancellationToken::new();
    let ctrl_cancel = session_cancel.clone();
    let ctrl_events = events.clone();
    let (ctrl_end_tx, mut ctrl_end_rx) = oneshot::channel::<SessionEnd>();

    tokio::spawn(async move {
        let mut control_io = control.compat();
        let mut end_reason = SessionEnd::Disconnected;
        loop {
            tokio::select! {
                () = ctrl_cancel.cancelled() => {
                    let _ = write_control(&mut control_io, &ControlFrame::Shutdown {
                        reason: "client shutdown".into(),
                    }).await;
                    let _ = control_io.flush().await;
                    let _ = control_io.shutdown().await;
                    end_reason = SessionEnd::Cancelled;
                    break;
                }
                res = read_control(&mut control_io) => {
                    match res {
                        Ok(ControlFrame::Ping { nonce }) => {
                            if write_control(&mut control_io, &ControlFrame::Pong { nonce }).await.is_err() {
                                break;
                            }
                        }
                        Ok(ControlFrame::Pong { .. }) => {}
                        Ok(ControlFrame::Warning { message }) => {
                            let _ = ctrl_events.send(TunnelEvent::Warning(message));
                        }
                        Ok(ControlFrame::RouteChanged { host, new_edge_id, new_session_id }) => {
                            let _ = ctrl_events.send(TunnelEvent::RouteChanged {
                                host,
                                new_edge_id,
                                new_session_id,
                            });
                        }
                        Ok(ControlFrame::Shutdown { reason }) => {
                            let _ = ctrl_events.send(TunnelEvent::Shutdown(reason));
                            end_reason = SessionEnd::Shutdown;
                            break;
                        }
                        Ok(ControlFrame::Reject(rej)) => {
                            let _ = ctrl_events.send(TunnelEvent::Rejected(rej));
                            end_reason = SessionEnd::Shutdown;
                            break;
                        }
                        Ok(_) => {}
                        Err(err) => {
                            debug!(error = %err, "control stream ended");
                            break;
                        }
                    }
                }
            }
        }
        let _ = ctrl_end_tx.send(end_reason);
    });

    let mut final_end = SessionEnd::Disconnected;
    let mut graceful_cancel = false;
    let mut transport_ended = false;
    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                session_cancel.cancel();
                final_end = SessionEnd::Cancelled;
                graceful_cancel = true;
                break;
            }
            ctrl_res = &mut ctrl_end_rx => {
                if let Ok(end) = ctrl_res {
                    final_end = end;
                }
                break;
            }
            inbound = poll_fn(|cx| conn.poll_next_inbound(cx)) => {
                match inbound {
                    Some(Ok(stream)) => {
                        let routes = Arc::clone(&effective_routing);
                        let insp = inspector.clone();
                        let client = http_client.clone();
                        tokio::spawn(async move {
                            let mut compat = stream.compat();
                            let header = match read_stream_header(&mut compat).await {
                                Ok(h) => h,
                                Err(err) => {
                                    debug!(error = %err, "failed to read StreamHeader");
                                    return;
                                }
                            };
                            let Some(table) = routes.get(&header.route_id).cloned() else {
                                debug!(route_id = %header.route_id, "unknown route_id on incoming stream");
                                return;
                            };
                            handle_stream(compat, header, table, insp, client).await;
                        });
                    }
                    Some(Err(err)) => {
                        debug!(error = %err, "yamux connection error");
                        transport_ended = true;
                        break;
                    }
                    None => {
                        debug!("yamux connection closed by edge");
                        transport_ended = true;
                        break;
                    }
                }
            }
        }
    }

    if transport_ended {
        // Give the spawned control-stream task a brief window to finish decoding any buffered
        // `ControlFrame::Shutdown` or `ControlFrame::Reject` that arrived right before GoAway/EOF
        // so server-initiated force-disconnects never fall through into the auto-reconnect loop.
        if let Ok(Ok(end)) =
            tokio::time::timeout(Duration::from_millis(200), &mut ctrl_end_rx).await
        {
            final_end = end;
        }
    }

    session_cancel.cancel();
    if graceful_cancel {
        // Keep pumping Yamux while the control task writes and flushes ControlFrame::Shutdown,
        // then close the Yamux connection cleanly so the edge releases route locks immediately
        // instead of holding a 15-second grace-hold.
        let flush_deadline = tokio::time::sleep(Duration::from_millis(800));
        tokio::pin!(flush_deadline);
        loop {
            tokio::select! {
                _ = &mut flush_deadline => break,
                _ = &mut ctrl_end_rx => break,
                inbound = poll_fn(|cx| conn.poll_next_inbound(cx)) => {
                    if matches!(inbound, None | Some(Err(_))) {
                        break;
                    }
                }
            }
        }
        let _ = tokio::time::timeout(
            Duration::from_millis(500),
            poll_fn(|cx| conn.poll_close(cx)),
        )
        .await;
    }
    drop(conn);
    final_end
}

async fn write_control<W: AsyncWrite + Unpin>(writer: &mut W, frame: &ControlFrame) -> Result<()> {
    let encoded = encode_control(frame)?;
    writer.write_all(&encoded).await?;
    writer.flush().await?;
    Ok(())
}

async fn read_control<R: AsyncRead + Unpin>(reader: &mut R) -> Result<ControlFrame> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(Error::Protocol(telpora_protocol::Error::FrameTooLarge {
            size: len,
            max: MAX_FRAME_BYTES,
        }));
    }
    let mut buf = vec![0u8; 4 + len];
    buf[..4].copy_from_slice(&len_buf);
    reader.read_exact(&mut buf[4..]).await?;
    let (frame, _) = decode_control(&buf)?;
    Ok(frame)
}

async fn read_stream_header<R: AsyncRead + Unpin>(reader: &mut R) -> Result<StreamHeader> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(Error::Protocol(telpora_protocol::Error::FrameTooLarge {
            size: len,
            max: MAX_FRAME_BYTES,
        }));
    }
    let mut buf = vec![0u8; 4 + len];
    buf[..4].copy_from_slice(&len_buf);
    reader.read_exact(&mut buf[4..]).await?;
    let (header, _) = decode_stream_header(&buf)?;
    Ok(header)
}

struct WsByteStream {
    ws: ClientWs,
    read_buf: BytesMut,
    read_eof: bool,
}

impl WsByteStream {
    fn new(ws: ClientWs) -> Self {
        Self {
            ws,
            read_buf: BytesMut::with_capacity(8192),
            read_eof: false,
        }
    }
}

impl AsyncRead for WsByteStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if !self.read_buf.is_empty() {
            let n = buf.remaining().min(self.read_buf.len());
            buf.put_slice(&self.read_buf.split_to(n));
            return Poll::Ready(Ok(()));
        }
        if self.read_eof {
            return Poll::Ready(Ok(()));
        }

        loop {
            match Pin::new(&mut self.ws).poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    self.read_eof = true;
                    return Poll::Ready(Ok(()));
                }
                Poll::Ready(Some(Ok(Message::Binary(data)))) => {
                    if data.is_empty() {
                        continue;
                    }
                    let n = buf.remaining().min(data.len());
                    buf.put_slice(&data[..n]);
                    if n < data.len() {
                        self.read_buf.extend_from_slice(&data[n..]);
                    }
                    return Poll::Ready(Ok(()));
                }
                Poll::Ready(Some(Ok(Message::Close(_)))) => {
                    self.read_eof = true;
                    return Poll::Ready(Ok(()));
                }
                Poll::Ready(Some(Ok(_))) => {}
                Poll::Ready(Some(Err(err))) => {
                    return Poll::Ready(Err(io::Error::other(err.to_string())));
                }
            }
        }
    }
}

impl AsyncWrite for WsByteStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        match Pin::new(&mut self.ws).poll_ready(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(err)) => {
                return Poll::Ready(Err(io::Error::other(err.to_string())));
            }
            Poll::Ready(Ok(())) => {}
        }
        let chunk = Bytes::copy_from_slice(buf);
        if let Err(err) = Pin::new(&mut self.ws).start_send(Message::Binary(chunk)) {
            return Poll::Ready(Err(io::Error::other(err.to_string())));
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.ws)
            .poll_flush(cx)
            .map_err(|e| io::Error::other(e.to_string()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.ws)
            .poll_close(cx)
            .map_err(|e| io::Error::other(e.to_string()))
    }
}
