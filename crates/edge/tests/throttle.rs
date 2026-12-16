mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::routing::{get, post};
use bytes::Bytes;
use futures_util::stream;
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use telpora_edge::{DefaultTcpGuard, Tcp};
use telpora_protocol::{Edition, Grant, Limits, Route, RouteKind, RouteRequest};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[tokio::test]
async fn http_streaming_response_and_request_enforce_max_bytes_per_sec() {
    // Upstream server:
    // - GET /stream streams 160 KiB in 16 KiB chunks
    // - POST /upload drains the request body and replies with total byte count
    let upstream_router = Router::new()
        .route(
            "/stream",
            get(|| async {
                let chunks = (0..10)
                    .map(|_| Ok::<Bytes, std::io::Error>(Bytes::from(vec![b'x'; 16 * 1024])));
                Body::from_stream(stream::iter(chunks))
            }),
        )
        .route(
            "/upload",
            post(|body: Body| async move {
                let collected = body.collect().await.unwrap().to_bytes();
                collected.len().to_string()
            }),
        );
    let upstream_addr = common::spawn_router(upstream_router).await;

    let session_id = Uuid::new_v4();
    // 128 KiB/s rate cap (burst = 32 KiB)
    let rate_bps: u64 = 128 * 1024;
    let grant = Grant {
        session_id,
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_throttle_http_token_0123456789".into(),
        grace_hold_secs: 0,
        routes: vec![Route {
            id: "rt_http".into(),
            kind: RouteKind::Http,
            host: Some("throttle.local".into()),
            region: None,
            port: None,
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits {
            max_bytes_per_sec: Some(rate_bps),
            max_requests_per_min: None,
            max_payload_bytes: None,
            max_session_seconds: None,
        },
        update_notice: None,
        extra: None,
    };

    let client = common::MockClient::new("tlp_srv_throttle_http", grant);
    let (edge_addr, _pool, _proxy) = common::spawn_edge(client).await;

    let (_granted, cancel) = common::connect_client(
        edge_addr,
        "tlp_srv_throttle_http",
        upstream_addr,
        vec![RouteRequest {
            id: "rt_http".into(),
            kind: RouteKind::Http,
            subdomain: Some("throttle".into()),
            domain: None,
            port: None,
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        None,
    )
    .await
    .unwrap();

    // 1. Streaming GET response (160 KiB @ 128 KiB/s, 32 KiB burst => >= ~0.9s)
    let stream_tcp = TcpStream::connect(edge_addr).await.unwrap();
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream_tcp))
        .await
        .unwrap();
    tokio::spawn(async move {
        let _ = conn.await;
    });

    let started_resp = Instant::now();
    let resp = sender
        .send_request(
            axum::http::Request::builder()
                .method("GET")
                .uri("/stream")
                .header("host", "throttle.local")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), axum::http::StatusCode::OK);

    let mut body = resp.into_body();
    let mut first_chunk_elapsed = None;
    let mut total_bytes = 0usize;
    while let Some(frame) = body.frame().await {
        let frame = frame.unwrap();
        if let Some(data) = frame.data_ref() {
            if first_chunk_elapsed.is_none() && !data.is_empty() {
                first_chunk_elapsed = Some(started_resp.elapsed());
            }
            total_bytes += data.len();
        }
    }
    let resp_elapsed = started_resp.elapsed();
    assert_eq!(total_bytes, 160 * 1024);
    // First chunk must arrive promptly (streaming, not whole-body buffered).
    assert!(
        first_chunk_elapsed.unwrap() < Duration::from_millis(500),
        "first chunk was delayed (whole-body buffering?): {:?}",
        first_chunk_elapsed
    );
    // 160 KiB with 32 KiB initial burst at 128 KiB/s => ~1.0s
    assert!(
        resp_elapsed >= Duration::from_millis(800),
        "HTTP response transfer was not throttled: elapsed={resp_elapsed:?}"
    );

    // 2. Streaming POST upload (128 KiB @ 128 KiB/s, bucket drained => ~1.0s)
    let upload_tcp = TcpStream::connect(edge_addr).await.unwrap();
    let (mut upload_sender, upload_conn) =
        hyper::client::conn::http1::handshake(TokioIo::new(upload_tcp))
            .await
            .unwrap();
    tokio::spawn(async move {
        let _ = upload_conn.await;
    });

    let started_req = Instant::now();
    let upload_chunks =
        (0..8).map(|_| Ok::<Bytes, std::io::Error>(Bytes::from(vec![b'u'; 16 * 1024])));
    let upload_resp = upload_sender
        .send_request(
            axum::http::Request::builder()
                .method("POST")
                .uri("/upload")
                .header("host", "throttle.local")
                .body(Body::from_stream(stream::iter(upload_chunks)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(upload_resp.status(), axum::http::StatusCode::OK);
    let reply = upload_resp.into_body().collect().await.unwrap().to_bytes();
    let req_elapsed = started_req.elapsed();
    assert_eq!(reply.as_ref(), (128 * 1024).to_string().as_bytes());
    assert!(
        req_elapsed >= Duration::from_millis(750),
        "HTTP request upload was not throttled: elapsed={req_elapsed:?}"
    );

    cancel.cancel();
}

#[tokio::test]
async fn raw_tcp_enforces_max_bytes_per_sec_and_workspace_throttle_apply_and_clear() {
    // Upstream TCP sink that reads until EOF and sends back 4 bytes "DONE".
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = upstream_listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                while let Ok(n) = sock.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                }
                let _ = sock.write_all(b"DONE").await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let public_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let public_addr = public_listener.local_addr().unwrap();
    let public_port = public_addr.port();

    let workspace_id = Uuid::new_v4();
    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Cloud,
        workspace_id: Some(workspace_id),
        reconnect_token: "rc_tcp_throttle_token_0123456789".into(),
        grace_hold_secs: 0,
        routes: vec![Route {
            id: "rt_tcp".into(),
            kind: RouteKind::Tcp,
            host: None,
            region: Some("us-east".into()),
            port: Some(public_port),
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        // High base plan speed: 2 MiB/s
        limits: Limits {
            max_bytes_per_sec: Some(2 * 1024 * 1024),
            max_requests_per_min: None,
            max_payload_bytes: None,
            max_session_seconds: None,
        },
        update_notice: None,
        extra: None,
    };

    let client = common::MockClient::new("tlp_usr_tcp_throttle", grant);
    let (edge_addr, pool, _proxy) = common::spawn_edge(client).await;

    let (_granted, cancel) = common::connect_client(
        edge_addr,
        "tlp_usr_tcp_throttle",
        upstream_addr,
        vec![RouteRequest {
            id: "rt_tcp".into(),
            kind: RouteKind::Tcp,
            subdomain: None,
            domain: None,
            port: Some(public_port),
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        None,
    )
    .await
    .unwrap();

    let tcp = Tcp::new(pool.clone(), Arc::new(DefaultTcpGuard));
    let tcp_shutdown = CancellationToken::new();
    let tcp_shutdown_clone = tcp_shutdown.clone();
    tokio::spawn(async move {
        let _ = tcp
            .serve(public_listener, public_port, tcp_shutdown_clone)
            .await;
    });

    // Apply workspace grace throttle: 64 KiB/s
    let affected = pool.throttle_workspace(workspace_id, Some(64 * 1024)).await;
    assert_eq!(affected, 1);

    let payload = vec![b't'; 96 * 1024];
    let started_throttled = Instant::now();
    {
        let mut visitor = TcpStream::connect(public_addr).await.unwrap();
        visitor.write_all(&payload).await.unwrap();
        visitor.shutdown().await.unwrap();
        let mut done = [0u8; 4];
        visitor.read_exact(&mut done).await.unwrap();
        assert_eq!(&done, b"DONE");
    }
    let throttled_elapsed = started_throttled.elapsed();
    // 96 KiB at 64 KiB/s (16 KiB burst) => ~1.25s
    assert!(
        throttled_elapsed >= Duration::from_millis(900),
        "raw TCP transfer was not slowed by workspace throttle: {throttled_elapsed:?}"
    );

    // Clear workspace throttle => restores 2 MiB/s immediately
    let cleared = pool.throttle_workspace(workspace_id, None).await;
    assert_eq!(cleared, 1);

    let started_cleared = Instant::now();
    {
        let mut visitor = TcpStream::connect(public_addr).await.unwrap();
        visitor.write_all(&payload).await.unwrap();
        visitor.shutdown().await.unwrap();
        let mut done = [0u8; 4];
        visitor.read_exact(&mut done).await.unwrap();
        assert_eq!(&done, b"DONE");
    }
    let cleared_elapsed = started_cleared.elapsed();
    assert!(
        cleared_elapsed < Duration::from_millis(600),
        "raw TCP transfer did not speed back up after clearing throttle: {cleared_elapsed:?}"
    );

    tcp_shutdown.cancel();
    cancel.cancel();
}
