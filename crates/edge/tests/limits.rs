//! Integration tests for live `Pool::update_workspace_limits` and `RuntimeLimits` enforcement.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::routing::{get, post};
use telpora_protocol::{Edition, Grant, Limits, Route, RouteKind, RouteRequest};
use tower::ServiceExt;
use uuid::Uuid;

fn make_grant(workspace_id: Uuid, host: &str, limits: Limits) -> Grant {
    Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Cloud,
        workspace_id: Some(workspace_id),
        reconnect_token: "rc_limits_test_token_0123456789".into(),
        grace_hold_secs: 5,
        routes: vec![Route {
            id: "rt_limits".into(),
            kind: RouteKind::Http,
            host: Some(host.into()),
            region: Some("us-east".into()),
            port: None,
            target: "127.0.0.1:3000".into(),
            policy: None,
            extra: None,
        }],
        limits,
        update_notice: None,
        extra: None,
    }
}

#[tokio::test]
async fn update_workspace_limits_enforces_rpm_payload_and_bandwidth_live_without_reconnect() {
    let upstream = common::spawn_router(
        Router::new()
            .route("/upload", post(|| async { "ok" }))
            .route("/ping", get(|| async { "pong" })),
    )
    .await;

    let ws = Uuid::new_v4();
    let grant = make_grant(
        ws,
        "live.example.test",
        Limits {
            max_bytes_per_sec: Some(4_000_000),
            max_requests_per_min: Some(100),
            max_payload_bytes: Some(1024),
            max_session_seconds: Some(3600),
        },
    );
    let sid = grant.session_id;
    let (edge_addr, pool, proxy) =
        common::spawn_edge(common::MockClient::new("tlp_lim", grant)).await;

    let (_granted, cancel) = common::connect_client(
        edge_addr,
        "tlp_lim",
        upstream,
        vec![RouteRequest {
            id: "rt_limits".into(),
            kind: RouteKind::Http,
            subdomain: Some("live".into()),
            domain: Some("example.test".into()),
            port: None,
            target: upstream.to_string(),
            policy: None,
            extra: None,
        }],
        None,
    )
    .await
    .unwrap();

    // 1. Initial 32-byte POST succeeds under original 1024-byte cap.
    let resp = proxy
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/upload")
                .header("host", "live.example.test")
                .header("content-length", "32")
                .body(Body::from(vec![b'a'; 32]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. Lower payload cap to 16 bytes, RPM to 2, base bandwidth to 500 KB/s, grace to 100 KB/s.
    let updated = pool
        .update_workspace_limits(ws, 500_000, 2, 16, Some(100_000))
        .await;
    assert_eq!(updated, 1);

    let handle = pool.session(sid).await.unwrap();
    assert_eq!(handle.limits.snapshot().max_session_seconds, Some(3600));
    assert_eq!(handle.limiter.base_rate(), Some(500_000));
    assert_eq!(handle.limiter.override_rate(), Some(100_000));
    assert_eq!(handle.limiter.effective_rate(), Some(100_000));

    // 3. Same live session immediately rejects >16 byte payload with 413 (consumes 2nd RPM slot).
    let too_large = proxy
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/upload")
                .header("host", "live.example.test")
                .header("content-length", "32")
                .body(Body::from(vec![b'a'; 32]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(too_large.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // 4. 3rd request beyond lowered RPM (2) returns 429 on the SAME live session (no reconnect).
    let rate_limited = proxy
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/ping")
                .header("host", "live.example.test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rate_limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(pool.session(sid).await.is_some());

    // 5. Clearing grace restores the UPDATED base rate (500 KB/s), not original 4 MB/s.
    pool.update_workspace_limits(ws, 500_000, 10, 16, None)
        .await;
    assert_eq!(handle.limiter.effective_rate(), Some(500_000));

    // 6. Raising base rate while grace is active keeps min(new_base, grace).
    pool.update_workspace_limits(ws, 2_000_000, 10, 16, Some(150_000))
        .await;
    assert_eq!(handle.limiter.base_rate(), Some(2_000_000));
    assert_eq!(handle.limiter.effective_rate(), Some(150_000));

    cancel.cancel();
}

#[tokio::test]
async fn new_session_inherits_stored_workspace_limits_and_grace_throttle() {
    let upstream =
        common::spawn_router(Router::new().route("/ping", get(|| async { "pong" }))).await;
    let ws = Uuid::new_v4();

    let stale_grant = make_grant(
        ws,
        "new.example.test",
        Limits {
            max_bytes_per_sec: Some(9_000_000),
            max_requests_per_min: Some(999),
            max_payload_bytes: Some(99_999),
            max_session_seconds: Some(1800),
        },
    );
    let sid = stale_grant.session_id;
    let (edge_addr, pool, _proxy) =
        common::spawn_edge(common::MockClient::new("tlp_new", stale_grant)).await;

    // Limits arrive BEFORE the session finishes registering (mid-auth race).
    pool.update_workspace_limits(ws, 750_000, 5, 64, Some(125_000))
        .await;

    let (_granted, cancel) = common::connect_client(
        edge_addr,
        "tlp_new",
        upstream,
        vec![RouteRequest {
            id: "rt_limits".into(),
            kind: RouteKind::Http,
            subdomain: Some("new".into()),
            domain: Some("example.test".into()),
            port: None,
            target: upstream.to_string(),
            policy: None,
            extra: None,
        }],
        None,
    )
    .await
    .unwrap();

    let handle = pool.session(sid).await.unwrap();
    let snap = handle.limits.snapshot();
    assert_eq!(snap.max_bytes_per_sec, Some(750_000));
    assert_eq!(snap.max_requests_per_min, Some(5));
    assert_eq!(snap.max_payload_bytes, Some(64));
    assert_eq!(snap.max_session_seconds, Some(1800));
    assert_eq!(handle.limiter.base_rate(), Some(750_000));
    assert_eq!(handle.limiter.effective_rate(), Some(125_000));

    cancel.cancel();
}
