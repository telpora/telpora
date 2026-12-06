#![allow(dead_code)]

use std::future::poll_fn;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::header::{CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{Method, Request, Response, StatusCode};
use bytes::{Bytes, BytesMut};
use futures_util::{Sink, Stream};
use http_body_util::BodyExt;
use serde_json::Value;
use telpora_edge::{client_yamux, read_control, write_control};
use telpora_protocol::{
    CONNECT_PATH, ControlFrame, Grant, RouteRequest, VERSION, decode_stream_header,
};
use telpora_server::App;
use telpora_server::config::{Config, TlsMode};
use tempfile::TempDir;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tokio_util::compat::FuturesAsyncReadCompatExt;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

/// Ephemeral test server instance backed by a temporary SQLite database.
pub struct TestServer {
    pub _dir: TempDir,
    pub app: App,
    pub addr: SocketAddr,
    pub shutdown: CancellationToken,
}

impl TestServer {
    pub async fn start(mut config: Config) -> Self {
        let dir = TempDir::new().expect("create temp dir");
        config.data_dir = dir.path().to_path_buf();
        config.tls_mode = TlsMode::Proxy;
        config.bind = SocketAddr::from(([127, 0, 0, 1], 0));
        config.http_bind = None;

        let app = App::build(config).await.expect("build test app");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test listener");
        let addr = listener.local_addr().expect("local addr");
        let shutdown = CancellationToken::new();

        let srv_app = app.clone();
        let srv_cancel = shutdown.clone();
        tokio::spawn(async move {
            let _ = srv_app.serve_plain(listener, srv_cancel).await;
        });

        Self {
            _dir: dir,
            app,
            addr,
            shutdown,
        }
    }

    pub async fn start_default() -> Self {
        let cfg = Config {
            base_domain: "tunnel.test".into(),
            ephemeral_slots: 4,
            internal_secret: Some("test-internal-secret".into()),
            ..Default::default()
        };
        Self::start(cfg).await
    }

    /// Sends an in-process request directly through the Axum router with an explicit peer IP.
    pub async fn oneshot_with_peer(
        &self,
        mut req: Request<Body>,
        peer: SocketAddr,
    ) -> Response<Body> {
        req.extensions_mut().insert(ConnectInfo(peer));
        self.app
            .router()
            .oneshot(req)
            .await
            .expect("infallible router")
    }

    /// Sends a JSON request to the router as loopback `127.0.0.1:50000`.
    pub async fn json_request(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        cookie: Option<&str>,
        bearer: Option<&str>,
    ) -> (StatusCode, axum::http::HeaderMap, Value) {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(c) = cookie {
            builder = builder.header(COOKIE, c);
        }
        if let Some(b) = bearer {
            builder = builder.header("authorization", format!("Bearer {b}"));
        }
        let req = if let Some(json) = body {
            builder = builder.header(CONTENT_TYPE, "application/json");
            builder
                .body(Body::from(serde_json::to_vec(&json).unwrap()))
                .unwrap()
        } else {
            builder.body(Body::empty()).unwrap()
        };

        let resp = self
            .oneshot_with_peer(req, SocketAddr::from(([127, 0, 0, 1], 50000)))
            .await;
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let parsed = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        (status, headers, parsed)
    }

    /// Initializes the single owner and returns the `telpora_session=...` cookie string.
    pub async fn setup_owner(&self, email: &str, password: &str) -> String {
        let (status, headers, _) = self
            .json_request(
                Method::POST,
                "/panel/api/setup",
                Some(serde_json::json!({ "email": email, "password": password })),
                None,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
        extract_cookie_pair(&headers).expect("Set-Cookie header present")
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

pub fn extract_cookie_pair(headers: &axum::http::HeaderMap) -> Option<String> {
    let raw = headers.get(SET_COOKIE)?.to_str().ok()?;
    let pair = raw.split(';').next()?.trim();
    Some(pair.to_owned())
}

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

/// Connects a real WSS+Yamux tunnel client to `server_addr`, completes `Hello`/`Grant` handshake,
/// and forwards every incoming Yamux data stream to `upstream_addr`.
pub async fn connect_tunnel_client(
    server_addr: SocketAddr,
    token: &str,
    routes: Vec<RouteRequest>,
    upstream_addr: SocketAddr,
) -> (Grant, CancellationToken) {
    let url = format!("ws://{server_addr}{CONNECT_PATH}");
    let mut req = url.into_client_request().expect("ws request");
    req.headers_mut().insert(
        "authorization",
        format!("Bearer {token}").parse().expect("auth header"),
    );

    let (ws, _) = tokio_tungstenite::connect_async(req)
        .await
        .expect("connect tunnel ws");
    let mut conn = client_yamux(ClientWsIo::new(ws));

    let control_stream = poll_fn(|cx| conn.poll_new_outbound(cx))
        .await
        .expect("open control stream");
    let mut control = control_stream.compat();

    write_control(
        &mut control,
        &ControlFrame::Hello {
            protocol_version: VERSION,
            client_version: "0.1.0-test".into(),
            requested_region: None,
            resume_session_id: None,
            reconnect_token: None,
            routes,
        },
    )
    .await
    .expect("write Hello");

    // Drive connection concurrently while reading Grant frame.
    let grant = loop {
        tokio::select! {
            frame = read_control(&mut control) => {
                match frame.expect("read Grant") {
                    ControlFrame::Grant { grant_json } => {
                        break serde_json::from_str::<Grant>(&grant_json).expect("valid Grant JSON");
                    }
                    other => panic!("expected Grant frame, got {other:?}"),
                }
            }
            inbound = poll_fn(|cx| conn.poll_next_inbound(cx)) => {
                if inbound.is_none() {
                    panic!("yamux connection closed during handshake");
                }
            }
        }
    };

    let cancel = CancellationToken::new();
    let driver_cancel = cancel.clone();
    tokio::spawn(async move {
        let _keep_control = control;
        loop {
            tokio::select! {
                () = driver_cancel.cancelled() => return,
                inbound = poll_fn(|cx| conn.poll_next_inbound(cx)) => {
                    match inbound {
                        Some(Ok(stream)) => {
                            tokio::spawn(async move {
                                let mut compat = stream.compat();
                                let mut len_buf = [0u8; 4];
                                if compat.read_exact(&mut len_buf).await.is_err() {
                                    return;
                                }
                                let len = u32::from_be_bytes(len_buf) as usize;
                                let mut frame_buf = vec![0u8; 4 + len];
                                frame_buf[..4].copy_from_slice(&len_buf);
                                if compat.read_exact(&mut frame_buf[4..]).await.is_err() {
                                    return;
                                }
                                if decode_stream_header(&frame_buf).is_err() {
                                    return;
                                }
                                if let Ok(mut upstream) = TcpStream::connect(upstream_addr).await {
                                    let _ = tokio::io::copy_bidirectional(&mut compat, &mut upstream).await;
                                    let _ = upstream.shutdown().await;
                                }
                            });
                        }
                        _ => return,
                    }
                }
            }
        }
    });

    (grant, cancel)
}
