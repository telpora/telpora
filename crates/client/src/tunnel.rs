//! WSS + Yamux tunnel client with Stream 0 control framing (`Hello`/`Grant`/`Ping`/`Shutdown`),
//! automatic grace-hold reconnect using `(session_id, reconnect_token)`, and Streams 1..N
//! forwarding to local targets with live HTTP capture into [`Inspector`].

use std::collections::HashMap;
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use futures_util::{Sink, Stream};
use telpora_protocol::{
    ControlFrame, Grant, MAX_FRAME_BYTES, Reject, RouteRequest, StreamHeader, StreamKind, VERSION,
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

use crate::inspector::{CapturedExchange, Inspector, MAX_CAPTURED_BODY_BYTES, now_unix_ms};
use crate::{Error, Result};

const MAX_CAPTURE_BUFFER_BYTES: usize = MAX_CAPTURED_BODY_BYTES + 32 * 1024;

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

/// Configuration for opening a Telpora tunnel session.
#[derive(Clone)]
pub struct TunnelConfig {
    /// Edge WebSocket URL (e.g. `wss://edge.example.com/_telpora/connect` or `ws://127.0.0.1:8080/_telpora/connect`).
    pub edge_ws_url: String,
    /// Bearer API token sent strictly via `Authorization: Bearer <token>` header.
    pub token: String,
    /// Client version string reported in `ControlFrame::Hello`.
    pub client_version: String,
    /// Optional region slug requested by the client.
    pub requested_region: Option<String>,
    /// Routes to register on the edge.
    pub routes: Vec<RouteRequest>,
    /// Automatic reconnect policy using `(session_id, reconnect_token)`.
    pub reconnect: ReconnectPolicy,
    /// Optional local HTTP inspector to capture forwarded HTTP exchanges.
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

/// Connects to the edge WSS endpoint, completes the Stream 0 `Hello` -> `Grant` handshake,
/// and spawns the background Yamux data/control driver with automatic grace-hold reconnect.
pub async fn connect(config: TunnelConfig) -> Result<TunnelHandle> {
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

    tokio::spawn(async move {
        let mut resume_state = Some((
            initial.grant.session_id,
            initial.grant.reconnect_token.clone(),
        ));
        let outcome = drive_session(
            initial,
            config.inspector.clone(),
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
                Ok(session) => {
                    attempt = 0;
                    backoff = config.reconnect.initial_backoff;
                    resume_state = Some((
                        session.grant.session_id,
                        session.grant.reconnect_token.clone(),
                    ));
                    let _ = driver_grant.send(Some(session.grant.clone()));
                    let _ = driver_events.send(TunnelEvent::Connected(session.grant.clone()));

                    let end = drive_session(
                        session,
                        config.inspector.clone(),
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

enum SessionEnd {
    Disconnected,
    Shutdown,
    Cancelled,
}

struct EstablishedSession {
    grant: Grant,
    conn: yamux::Connection<Compat<ClientWsIo>>,
    control_io: Compat<yamux::Stream>,
}

async fn establish_session(
    config: &TunnelConfig,
    resume: Option<(Uuid, String)>,
) -> Result<EstablishedSession> {
    let mut req = config
        .edge_ws_url
        .as_str()
        .into_client_request()
        .map_err(|e| Error::Tunnel(format!("invalid websocket URL: {e}")))?;
    let bearer = format!("Bearer {}", config.token);
    req.headers_mut().insert(
        "authorization",
        bearer
            .parse()
            .map_err(|e| Error::Tunnel(format!("invalid authorization header: {e}")))?,
    );

    let (ws, _) = tokio_tungstenite::connect_async(req)
        .await
        .map_err(|e| Error::Tunnel(format!("websocket connect failed: {e}")))?;

    let ws_io = ClientWsIo::new(ws);
    let mut conn = yamux::Connection::new(
        ws_io.compat(),
        yamux::Config::default(),
        yamux::Mode::Client,
    );

    // Open Stream 0 for control handshake.
    let control_stream = poll_fn(|cx| conn.poll_new_outbound(cx))
        .await
        .map_err(|e| Error::Tunnel(format!("failed to open yamux stream 0: {e}")))?;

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

    let mut control_io = control_stream.compat();

    // Drive Yamux concurrently while exchanging Hello -> Grant on Stream 0.
    let (done_tx, mut done_rx) = oneshot::channel::<Result<(Grant, Compat<yamux::Stream>)>>();
    tokio::spawn(async move {
        let res = async {
            write_control(&mut control_io, &hello).await?;
            let resp = read_control(&mut control_io).await?;
            match resp {
                ControlFrame::Grant { .. } => {
                    let grant = resp
                        .parse_grant()?
                        .ok_or_else(|| Error::Tunnel("empty Grant frame".into()))?;
                    Ok((grant, control_io))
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
        .await;
        let _ = done_tx.send(res);
    });

    // Pump Yamux inbound until handshake resolves.
    loop {
        tokio::select! {
            res = &mut done_rx => {
                let (grant, control_io) = res
                    .map_err(|_| Error::Tunnel("handshake task dropped".into()))??;
                return Ok(EstablishedSession {
                    grant,
                    conn,
                    control_io,
                });
            }
            inbound = poll_fn(|cx| conn.poll_next_inbound(cx)) => {
                match inbound {
                    Some(Ok(_early_stream)) => {
                        // Edge registers route before Grant; ignore any premature stream before handshake completes.
                    }
                    Some(Err(e)) => {
                        return Err(Error::Tunnel(format!("yamux error during handshake: {e}")));
                    }
                    None => {
                        // Connection closed before handshake completed; check if Reject already arrived.
                        if let Ok(res) = done_rx.await {
                            let (grant, control_io) = res?;
                            return Ok(EstablishedSession {
                                grant,
                                conn,
                                control_io,
                            });
                        }
                        return Err(Error::Tunnel("edge closed connection during handshake".into()));
                    }
                }
            }
        }
    }
}

async fn drive_session(
    session: EstablishedSession,
    inspector: Option<Inspector>,
    events: broadcast::Sender<TunnelEvent>,
    cancel: CancellationToken,
) -> SessionEnd {
    let EstablishedSession {
        grant,
        mut conn,
        mut control_io,
    } = session;

    let routes_map: Arc<HashMap<String, String>> = Arc::new(
        grant
            .routes
            .iter()
            .map(|r| (r.id.clone(), r.target.clone()))
            .collect(),
    );

    let session_cancel = cancel.child_token();
    let ctrl_cancel = session_cancel.clone();
    let ctrl_events = events.clone();

    let (ctrl_end_tx, mut ctrl_end_rx) = oneshot::channel::<SessionEnd>();

    // Spawn Stream 0 control loop (Ping -> Pong, Shutdown, Warning, RouteChanged).
    tokio::spawn(async move {
        let mut end_reason = SessionEnd::Disconnected;
        loop {
            tokio::select! {
                () = ctrl_cancel.cancelled() => {
                    let _ = write_control(
                        &mut control_io,
                        &ControlFrame::Shutdown {
                            reason: "client_shutdown".into(),
                        },
                    )
                    .await;
                    end_reason = SessionEnd::Cancelled;
                    break;
                }
                frame = read_control(&mut control_io) => {
                    match frame {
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

    // Pump Yamux inbound data streams (Streams 1..N).
    let mut final_end = SessionEnd::Disconnected;
    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                session_cancel.cancel();
                final_end = SessionEnd::Cancelled;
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
                        let routes = Arc::clone(&routes_map);
                        let insp = inspector.clone();
                        tokio::spawn(async move {
                            handle_data_stream(stream.compat(), routes, insp).await;
                        });
                    }
                    Some(Err(err)) => {
                        debug!(error = %err, "yamux connection error");
                        break;
                    }
                    None => {
                        debug!("yamux connection closed by edge");
                        break;
                    }
                }
            }
        }
    }

    session_cancel.cancel();
    drop(conn);
    final_end
}

async fn handle_data_stream(
    mut stream: Compat<yamux::Stream>,
    routes: Arc<HashMap<String, String>>,
    inspector: Option<Inspector>,
) {
    let header = match read_stream_header(&mut stream).await {
        Ok(h) => h,
        Err(err) => {
            debug!(error = %err, "failed to read StreamHeader");
            return;
        }
    };

    let Some(target) = routes.get(&header.route_id) else {
        debug!(route_id = %header.route_id, "unknown route_id on incoming stream");
        return;
    };

    let mut local = match TcpStream::connect(target).await {
        Ok(s) => s,
        Err(err) => {
            debug!(target = %target, error = %err, "failed to connect to local upstream");
            return;
        }
    };

    if header.kind == StreamKind::Http
        && let Some(inspector) = inspector
    {
        proxy_and_capture_http(stream, local, header, inspector).await;
        return;
    }

    let _ = tokio::io::copy_bidirectional(&mut stream, &mut local).await;
}

async fn proxy_and_capture_http(
    stream: Compat<yamux::Stream>,
    local: TcpStream,
    header: StreamHeader,
    inspector: Inspector,
) {
    let started = Instant::now();
    let (mut edge_read, mut edge_write) = tokio::io::split(stream);
    let (mut local_read, mut local_write) = tokio::io::split(local);

    let req_task = async {
        let mut captured = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match edge_read.read(&mut buf).await {
                Ok(0) => {
                    let _ = local_write.shutdown().await;
                    break;
                }
                Ok(n) => {
                    if captured.len() < MAX_CAPTURE_BUFFER_BYTES {
                        let remain = MAX_CAPTURE_BUFFER_BYTES - captured.len();
                        captured.extend_from_slice(&buf[..n.min(remain)]);
                    }
                    if local_write.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        captured
    };

    let resp_task = async {
        let mut captured = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match local_read.read(&mut buf).await {
                Ok(0) => {
                    let _ = edge_write.shutdown().await;
                    break;
                }
                Ok(n) => {
                    if captured.len() < MAX_CAPTURE_BUFFER_BYTES {
                        let remain = MAX_CAPTURE_BUFFER_BYTES - captured.len();
                        captured.extend_from_slice(&buf[..n.min(remain)]);
                    }
                    if edge_write.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        captured
    };

    let (req_bytes, resp_bytes) = tokio::join!(req_task, resp_task);
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

    if let Some(exchange) = parse_captured_http(&header, &req_bytes, &resp_bytes, duration_ms) {
        inspector.record(exchange);
    }
}

fn parse_captured_http(
    header: &StreamHeader,
    req_bytes: &[u8],
    resp_bytes: &[u8],
    duration_ms: u64,
) -> Option<CapturedExchange> {
    let mut req_headers_buf = [httparse::EMPTY_HEADER; 64];
    let mut req = httparse::Request::new(&mut req_headers_buf);
    let req_body_offset = match req.parse(req_bytes).ok()? {
        httparse::Status::Complete(offset) => offset,
        httparse::Status::Partial => return None,
    };

    let method = req.method?.to_owned();
    let path = req.path?.to_owned();
    let request_headers: Vec<(String, String)> = req
        .headers
        .iter()
        .map(|h| {
            (
                h.name.to_owned(),
                String::from_utf8_lossy(h.value).into_owned(),
            )
        })
        .collect();
    let request_body = req_bytes.get(req_body_offset..).unwrap_or(&[]).to_vec();

    let mut resp_headers_buf = [httparse::EMPTY_HEADER; 64];
    let mut resp = httparse::Response::new(&mut resp_headers_buf);
    let (status, response_headers, response_body) = match resp.parse(resp_bytes) {
        Ok(httparse::Status::Complete(offset)) => {
            let status = resp.code.unwrap_or(0);
            let headers = resp
                .headers
                .iter()
                .map(|h| {
                    (
                        h.name.to_owned(),
                        String::from_utf8_lossy(h.value).into_owned(),
                    )
                })
                .collect();
            let body = resp_bytes.get(offset..).unwrap_or(&[]).to_vec();
            (status, headers, body)
        }
        _ => (0, Vec::new(), Vec::new()),
    };

    Some(CapturedExchange {
        id: Uuid::new_v4(),
        trace_id: Some(header.trace_id),
        route_id: header.route_id.clone(),
        client_ip: header.client_ip.clone(),
        timestamp_unix_ms: now_unix_ms(),
        duration_ms,
        method,
        path,
        host: header.host.clone(),
        request_headers,
        request_body,
        status,
        response_headers,
        response_body,
        decoded_webhook: None,
    })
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
    let mut raw = vec![0u8; 4 + len];
    raw[..4].copy_from_slice(&len_buf);
    reader.read_exact(&mut raw[4..]).await?;
    let (frame, _) = decode_control(&raw)?;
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
    let mut raw = vec![0u8; 4 + len];
    raw[..4].copy_from_slice(&len_buf);
    reader.read_exact(&mut raw[4..]).await?;
    let (header, _) = decode_stream_header(&raw)?;
    Ok(header)
}

/// Adapts a `tokio-tungstenite` client WebSocket into `AsyncRead + AsyncWrite` for Yamux.
struct ClientWsIo {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    read_buf: BytesMut,
    pending_write: Option<Bytes>,
}

impl ClientWsIo {
    fn new(ws: WebSocketStream<MaybeTlsStream<TcpStream>>) -> Self {
        Self {
            ws,
            read_buf: BytesMut::new(),
            pending_write: None,
        }
    }
}

impl AsyncRead for ClientWsIo {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if !self.read_buf.is_empty() {
            let n = self.read_buf.len().min(buf.remaining());
            buf.put_slice(&self.read_buf.split_to(n));
            return Poll::Ready(Ok(()));
        }

        loop {
            match Pin::new(&mut self.ws).poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Ready(Some(Err(e))) => {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, e)));
                }
                Poll::Ready(Some(Ok(msg))) => match msg {
                    Message::Binary(data) => {
                        if data.is_empty() {
                            continue;
                        }
                        let n = data.len().min(buf.remaining());
                        buf.put_slice(&data[..n]);
                        if n < data.len() {
                            self.read_buf.extend_from_slice(&data[n..]);
                        }
                        return Poll::Ready(Ok(()));
                    }
                    Message::Close(_) => return Poll::Ready(Ok(())),
                    Message::Ping(_) | Message::Pong(_) | Message::Text(_) | Message::Frame(_) => {
                        continue;
                    }
                },
            }
        }
    }
}

impl AsyncWrite for ClientWsIo {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        if let Some(pending) = self.pending_write.take() {
            match Pin::new(&mut self.ws).poll_ready(cx) {
                Poll::Pending => {
                    self.pending_write = Some(pending);
                    return Poll::Pending;
                }
                Poll::Ready(Err(e)) => {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, e)));
                }
                Poll::Ready(Ok(())) => {
                    if let Err(e) = Pin::new(&mut self.ws).start_send(Message::Binary(pending)) {
                        return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, e)));
                    }
                }
            }
        }
        match Pin::new(&mut self.ws).poll_ready(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(e)) => Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, e))),
            Poll::Ready(Ok(())) => {
                let len = buf.len();
                let payload = Bytes::copy_from_slice(buf);
                if let Err(e) = Pin::new(&mut self.ws).start_send(Message::Binary(payload)) {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, e)));
                }
                Poll::Ready(Ok(len))
            }
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some(pending) = self.pending_write.take() {
            match Pin::new(&mut self.ws).poll_ready(cx) {
                Poll::Pending => {
                    self.pending_write = Some(pending);
                    return Poll::Pending;
                }
                Poll::Ready(Err(e)) => {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, e)));
                }
                Poll::Ready(Ok(())) => {
                    if let Err(e) = Pin::new(&mut self.ws).start_send(Message::Binary(pending)) {
                        return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, e)));
                    }
                }
            }
        }
        Pin::new(&mut self.ws)
            .poll_flush(cx)
            .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, e))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.ws)
            .poll_close(cx)
            .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, e))
    }
}
