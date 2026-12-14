mod common;

use std::net::IpAddr;
use std::sync::Arc;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Request, Response, StatusCode};
use axum::routing::{get, post};
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use telpora_edge::{ClientIp, Fallback, Memory, OfflineReason, Pool, Proxy};
use telpora_protocol::{CONNECT_PATH, Edition, Grant, Limits, Route, RouteKind, RouteRequest};
use tokio::net::TcpStream;
use tower::{Service, ServiceExt};
use uuid::Uuid;

struct CustomOfflineFallback;

#[async_trait]
impl Fallback for CustomOfflineFallback {
    async fn handle(
        &self,
        host: &str,
        _req: Request<Body>,
        reason: OfflineReason,
    ) -> Response<Body> {
        Response::builder()
            .status(StatusCode::OK)
            .header("x-telpora-offline", format!("{reason:?}:{host}"))
            .body(Body::from("captured_offline"))
            .unwrap()
    }
}

fn sample_http_grant(host: &str) -> Grant {
    Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_http_test_token_0123456789".into(),
        grace_hold_secs: 0,
        routes: vec![Route {
            id: "rt_http".into(),
            kind: RouteKind::Http,
            host: Some(host.into()),
            region: None,
            port: None,
            target: "127.0.0.1:3000".into(),
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    }
}

async fn send_http(
    addr: std::net::SocketAddr,
    req: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let io = TokioIo::new(TcpStream::connect(addr).await.unwrap());
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let resp = sender.send_request(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    (status, headers, body)
}

#[tokio::test]
async fn forwards_concurrent_http_requests_and_accounts_bytes() {
    let upstream = common::spawn_router(
        Router::new()
            .route("/hello", get(|| async { "world" }))
            .route(
                "/echo",
                post(|body: String| async move { format!("echo:{body}") }),
            ),
    )
    .await;

    let grant = sample_http_grant("demo.example.test");
    let client = common::MockClient::new("tlp_srv_valid", grant.clone());
    let (edge_addr, pool, _proxy) = common::spawn_edge(client).await;

    let (_granted, cancel) = common::connect_client(
        edge_addr,
        "tlp_srv_valid",
        upstream,
        vec![RouteRequest {
            id: "rt_http".into(),
            kind: RouteKind::Http,
            subdomain: Some("demo".into()),
            domain: None,
            port: None,
            target: upstream.to_string(),
            policy: None,
            extra: None,
        }],
        None,
    )
    .await
    .unwrap();

    // Fire 8 concurrent multiplexed requests over the single WSS+Yamux tunnel.
    let mut tasks = Vec::new();
    for i in 0..8 {
        tasks.push(tokio::spawn(async move {
            let req = Request::builder()
                .method("POST")
                .uri("/echo")
                .header("host", "demo.example.test")
                .body(Body::from(format!("payload-{i}")))
                .unwrap();
            let (status, _, body) = send_http(edge_addr, req).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body, format!("echo:payload-{i}"));
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }

    // Verify usage meter captured all 8 requests and outbound bytes.
    let deltas = pool.drain_usage_deltas().await;
    assert_eq!(deltas.len(), 1);
    assert_eq!(deltas[0].requests, 8);
    assert!(deltas[0].bytes_out > 0);

    // Unknown host returns 404 via DefaultFallback.
    let (status, _, _) = send_http(
        edge_addr,
        Request::builder()
            .uri("/hello")
            .header("host", "missing.example.test")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    cancel.cancel();
}

#[tokio::test]
async fn rejects_query_string_and_missing_bearer_tokens_on_connect() {
    let grant = sample_http_grant("sec.example.test");
    let client = common::MockClient::new("tlp_srv_valid", grant);
    let (edge_addr, _pool, _proxy) = common::spawn_edge(client).await;

    // Query-string token MUST be rejected with 401 before upgrade.
    let (status, _, _) = send_http(
        edge_addr,
        Request::builder()
            .uri(format!("{CONNECT_PATH}?token=tlp_srv_valid"))
            .header("host", "edge.example.test")
            .header("authorization", "Bearer tlp_srv_valid")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Missing Authorization header rejected with 401.
    let (status, _, _) = send_http(
        edge_addr,
        Request::builder()
            .uri(CONNECT_PATH)
            .header("host", "edge.example.test")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn supports_custom_fallback_and_outer_tower_layer_composition() {
    let grant = sample_http_grant("offline.example.test");
    let client = common::MockClient::new("tlp_srv_valid", grant);
    let store = Arc::new(Memory::new());
    let pool = Pool::new("test-edge", store);
    let proxy = Proxy::new(pool, client, Arc::new(CustomOfflineFallback));

    // Compose Proxy as a standard tower::Service wrapped by a custom outer layer.
    let mut svc = tower::ServiceBuilder::new()
        .map_request(|mut req: Request<Body>| {
            req.extensions_mut()
                .insert(ClientIp("203.0.113.9".parse::<IpAddr>().unwrap()));
            req
        })
        .map_response(|mut resp: Response<Body>| {
            resp.headers_mut()
                .insert("x-outer-layer", HeaderValue::from_static("applied"));
            resp
        })
        .service(proxy);

    let resp = svc
        .ready()
        .await
        .unwrap()
        .call(
            Request::builder()
                .uri("/webhooks/test")
                .header("host", "offline.example.test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get("x-outer-layer").unwrap(), "applied");
    assert_eq!(
        resp.headers().get("x-telpora-offline").unwrap(),
        "NotFound:offline.example.test"
    );
    let body = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert_eq!(body, "captured_offline");
}

#[tokio::test]
async fn flushes_yamux_reject_frame_to_client_on_invalid_token() {
    use futures_util::future::poll_fn;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_util::compat::FuturesAsyncReadCompatExt;

    let grant = sample_http_grant("reject.example.test");
    let client = common::MockClient::new("tlp_srv_valid", grant);
    let (edge_addr, _pool, _proxy) = common::spawn_edge(client).await;

    let mut req = format!("ws://{edge_addr}{CONNECT_PATH}")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "authorization",
        HeaderValue::from_static("Bearer tlp_srv_wrong_token"),
    );
    let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let mut conn = telpora_edge::client_yamux(common::ClientWsIo::new(ws));

    let stream = poll_fn(|cx| conn.poll_new_outbound(cx)).await.unwrap();
    let mut compat = stream.compat();

    let hello = telpora_protocol::ControlFrame::Hello {
        protocol_version: telpora_protocol::VERSION,
        client_version: "0.1.0".into(),
        requested_region: None,
        resume_session_id: None,
        reconnect_token: None,
        routes: vec![],
    };

    let received = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let driver =
            async { while let Some(Ok(_)) = poll_fn(|cx| conn.poll_next_inbound(cx)).await {} };
        let exchange = async {
            telpora_edge::write_control(&mut compat, &hello)
                .await
                .unwrap();
            telpora_edge::read_control(&mut compat).await
        };
        tokio::select! {
            res = exchange => res,
            () = driver => Err(telpora_edge::Error::SessionClosed),
        }
    })
    .await
    .expect("reject handshake timed out")
    .expect("client must receive ControlFrame::Reject instead of EOF");

    match received {
        telpora_protocol::ControlFrame::Reject(rej) => {
            assert_eq!(rej.code, telpora_protocol::RejectCode::Unauthorized);
        }
        other => panic!("expected ControlFrame::Reject, got {other:?}"),
    }
}

#[tokio::test]
async fn enforces_max_payload_bytes_on_non_hmac_requests() {
    let upstream =
        common::spawn_router(Router::new().route("/upload", post(|| async { "ok" }))).await;
    let mut grant = sample_http_grant("cap.example.test");
    grant.limits.max_payload_bytes = Some(16);
    let client = common::MockClient::new("tlp_srv_valid", grant);
    let (edge_addr, _pool, _proxy) = common::spawn_edge(client).await;

    let (_granted, cancel) = common::connect_client(
        edge_addr,
        "tlp_srv_valid",
        upstream,
        vec![RouteRequest {
            id: "rt_http".into(),
            kind: RouteKind::Http,
            subdomain: Some("cap".into()),
            domain: None,
            port: None,
            target: upstream.to_string(),
            policy: None,
            extra: None,
        }],
        None,
    )
    .await
    .unwrap();

    // 1. Oversized Content-Length -> immediate 413 Payload Too Large (even without HMAC policy).
    let (status, _, _) = send_http(
        edge_addr,
        Request::builder()
            .method(axum::http::Method::POST)
            .uri("/upload")
            .header("host", "cap.example.test")
            .body(Body::from("this payload exceeds sixteen bytes"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    // 2. Small payload within limit -> 200 OK.
    let (status, _, _) = send_http(
        edge_addr,
        Request::builder()
            .method(axum::http::Method::POST)
            .uri("/upload")
            .header("host", "cap.example.test")
            .body(Body::from("tiny"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    cancel.cancel();
}
