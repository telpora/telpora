#![allow(dead_code)]

use std::future::poll_fn;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_trait::async_trait;
use axum::Router;
use bytes::{Bytes, BytesMut};
use futures_util::{Sink, Stream};
use telpora_edge::{
    Client, DefaultFallback, Error, Fallback, Memory, Pool, Proxy, client_yamux, read_control,
    write_control,
};
use telpora_protocol::{
    AuthRequest, CONNECT_PATH, CloseReport, ControlFrame, Grant, Reject, RejectCode, RouteRequest,
    UsageFlush, UsageFlushResponse, VERSION, decode_stream_header,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tokio_util::compat::FuturesAsyncReadCompatExt;
use tokio_util::sync::CancellationToken;

/// Adapts a `tokio-tungstenite` client WebSocket into `AsyncRead + AsyncWrite` for Yamux.
pub struct ClientWsIo {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    read_buf: BytesMut,
    pending_write: Option<Bytes>,
}

impl ClientWsIo {
    pub fn new(ws: WebSocketStream<MaybeTlsStream<TcpStream>>) -> Self {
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

/// Deterministic in-process control plane client for integration tests.
pub struct MockClient {
    pub expected_token: String,
    pub grant: Mutex<Grant>,
    pub closed_reports: Mutex<Vec<CloseReport>>,
}

impl MockClient {
    pub fn new(expected_token: impl Into<String>, grant: Grant) -> Arc<Self> {
        Arc::new(Self {
            expected_token: expected_token.into(),
            grant: Mutex::new(grant),
            closed_reports: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait]
impl Client for MockClient {
    async fn authenticate(&self, req: AuthRequest) -> Result<Result<Grant, Reject>, Error> {
        if req.token != self.expected_token {
            return Ok(Err(Reject {
                code: RejectCode::Unauthorized,
                message: "invalid token".into(),
                retry_after_secs: None,
            }));
        }
        let grant = self.grant.lock().await.clone();
        Ok(Ok(grant))
    }

    async fn close(&self, report: CloseReport) -> Result<(), Error> {
        self.closed_reports.lock().await.push(report);
        Ok(())
    }

    async fn flush(&self, _batch: UsageFlush) -> Result<UsageFlushResponse, Error> {
        Ok(UsageFlushResponse::default())
    }

    async fn can_issue_tls(&self, _domain: &str) -> Result<bool, Error> {
        Ok(true)
    }
}

/// Spawns an Axum router on an ephemeral local port and returns its bound address.
pub async fn spawn_router(router: Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    addr
}

/// Spawns a standard `Proxy` with `Memory` store and `DefaultFallback`.
pub async fn spawn_edge(
    client: Arc<MockClient>,
) -> (
    SocketAddr,
    Pool<Memory>,
    Proxy<Memory, MockClient, DefaultFallback>,
) {
    spawn_edge_with_fallback(client, Arc::new(DefaultFallback)).await
}

/// Spawns a `Proxy` with a custom `Fallback`.
pub async fn spawn_edge_with_fallback<F: Fallback>(
    client: Arc<MockClient>,
    fallback: Arc<F>,
) -> (SocketAddr, Pool<Memory>, Proxy<Memory, MockClient, F>) {
    let store = Arc::new(Memory::new());
    let pool = Pool::new("test-edge", store);
    let proxy = Proxy::new(pool.clone(), client, fallback);
    let addr = spawn_router(proxy.clone().into_router()).await;
    (addr, pool, proxy)
}

/// Connects a controllable tunnel client whose cancellation immediately drops the underlying WebSocket.
pub async fn connect_client(
    edge_addr: SocketAddr,
    token: &str,
    upstream_addr: SocketAddr,
    routes: Vec<RouteRequest>,
    resume: Option<(uuid::Uuid, String)>,
) -> Result<(Grant, CancellationToken), Reject> {
    let url = format!("ws://{edge_addr}{CONNECT_PATH}");
    let mut req = url.into_client_request().unwrap();
    req.headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let mut conn = client_yamux(ClientWsIo::new(ws));

    let control = poll_fn(|cx| conn.poll_new_outbound(cx)).await.unwrap();
    let (resume_session_id, reconnect_token) = match resume {
        Some((id, tok)) => (Some(id), Some(tok)),
        None => (None, None),
    };
    let hello = ControlFrame::Hello {
        protocol_version: VERSION,
        client_version: "0.1.0".into(),
        requested_region: None,
        resume_session_id,
        reconnect_token,
        routes,
    };

    let mut control_io = control.compat();
    let (grant_tx, grant_rx) = tokio::sync::oneshot::channel();
    let cancel = CancellationToken::new();
    let driver_cancel = cancel.clone();
    let control_cancel = cancel.clone();

    tokio::spawn(async move {
        tokio::spawn(async move {
            if write_control(&mut control_io, &hello).await.is_err() {
                return;
            }
            let Ok(resp) = read_control(&mut control_io).await else {
                return;
            };
            match resp {
                ControlFrame::Grant { .. } => {
                    let grant = resp.parse_grant().unwrap().unwrap();
                    let _ = grant_tx.send(Ok(grant));
                    loop {
                        tokio::select! {
                            () = control_cancel.cancelled() => break,
                            frame = read_control(&mut control_io) => {
                                if frame.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                }
                ControlFrame::Reject(rej) => {
                    let _ = grant_tx.send(Err(rej));
                }
                other => panic!("unexpected control frame: {other:?}"),
            }
        });

        loop {
            tokio::select! {
                () = driver_cancel.cancelled() => {
                    drop(conn);
                    break;
                }
                inbound = poll_fn(|cx| conn.poll_next_inbound(cx)) => {
                    match inbound {
                        Some(Ok(stream)) => {
                            tokio::spawn(forward_to_upstream(stream.compat(), upstream_addr));
                        }
                        _ => break,
                    }
                }
            }
        }
    });

    let grant = grant_rx.await.unwrap()?;
    Ok((grant, cancel))
}

async fn forward_to_upstream(mut stream: telpora_edge::TunnelStream, upstream_addr: SocketAddr) {
    let mut len_buf = [0u8; 4];
    if stream.read_exact(&mut len_buf).await.is_err() {
        return;
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    let mut raw = vec![0u8; 4 + len];
    raw[..4].copy_from_slice(&len_buf);
    if stream.read_exact(&mut raw[4..]).await.is_err() {
        return;
    }
    let Ok((_header, _)) = decode_stream_header(&raw) else {
        return;
    };

    let Ok(mut local) = TcpStream::connect(upstream_addr).await else {
        return;
    };
    let _ = tokio::io::copy_bidirectional(&mut stream, &mut local).await;
}
