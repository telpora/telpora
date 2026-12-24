mod common;

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use telpora_edge::Store;
use telpora_protocol::{Edition, Grant, Limits, Route, RouteKind, RouteRequest, RouteState};
use tower::ServiceExt;
use uuid::Uuid;

#[tokio::test]
async fn grace_hold_preserves_route_during_disconnect_and_resumes_on_valid_token() {
    let upstream =
        common::spawn_router(Router::new().route("/ping", get(|| async { "pong" }))).await;

    let session_id = Uuid::new_v4();
    let reconnect_token = "rc_resume_secret_0123456789".to_owned();
    let grant = Grant {
        session_id,
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: reconnect_token.clone(),
        grace_hold_secs: 5,
        routes: vec![Route {
            id: "rt_rc".into(),
            kind: RouteKind::Http,
            host: Some("resume.example.test".into()),
            region: None,
            port: None,
            target: upstream.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    };

    let client = common::MockClient::new("tlp_srv_rc", grant);
    let (edge_addr, pool, proxy) = common::spawn_edge(client).await;

    let route_reqs = vec![RouteRequest {
        id: "rt_rc".into(),
        kind: RouteKind::Http,
        subdomain: Some("resume".into()),
        domain: None,
        port: None,
        target: upstream.to_string(),
        policy: None,
        extra: None,
    }];

    // 1. Connect initial session and verify 200 OK.
    let (_g1, cancel1) =
        common::connect_client(edge_addr, "tlp_srv_rc", upstream, route_reqs.clone(), None)
            .await
            .unwrap();

    let resp = proxy
        .clone()
        .oneshot(
            Request::builder()
                .uri("/ping")
                .header("host", "resume.example.test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. Drop client abruptly -> session enters GraceHold (not immediately released).
    cancel1.cancel();
    tokio::time::timeout(Duration::from_secs(2), async {
        while !pool.is_http_grace_hold("resume.example.test").await {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("session did not enter GraceHold in time");
    assert!(pool.is_http_grace_hold("resume.example.test").await);

    let lock = pool
        .store()
        .get_http("resume.example.test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lock.state, RouteState::GraceHold);

    // Wrong reconnect token cannot hijack held session.
    assert!(
        pool.validate_reconnect(session_id, "wrong_token")
            .await
            .is_none()
    );

    // Visitor request during grace hold gets 502 (GraceHold), NOT 404.
    let resp = proxy
        .clone()
        .oneshot(
            Request::builder()
                .uri("/ping")
                .header("host", "resume.example.test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);

    // 3. Reconnect with valid (session_id, reconnect_token) -> route immediately resumes Active!
    let (resumed, cancel2) = common::connect_client(
        edge_addr,
        "tlp_srv_rc",
        upstream,
        route_reqs,
        Some((session_id, reconnect_token)),
    )
    .await
    .unwrap();
    assert_eq!(resumed.session_id, session_id);
    assert!(!pool.is_http_grace_hold("resume.example.test").await);

    let resp = proxy
        .clone()
        .oneshot(
            Request::builder()
                .uri("/ping")
                .header("host", "resume.example.test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Cumulative request count preserved across reconnect (1 before + 1 after = 2).
    let handle = pool.session(session_id).await.unwrap();
    assert_eq!(handle.meter.totals().requests, 2);

    cancel2.cancel();
}

#[tokio::test]
async fn grace_hold_expiry_releases_route_and_reports_close() {
    let upstream =
        common::spawn_router(Router::new().route("/ping", get(|| async { "pong" }))).await;

    let session_id = Uuid::new_v4();
    let grant = Grant {
        session_id,
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_expire_secret_0123456789".into(),
        grace_hold_secs: 1,
        routes: vec![Route {
            id: "rt_exp".into(),
            kind: RouteKind::Http,
            host: Some("expire.example.test".into()),
            region: None,
            port: None,
            target: upstream.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    };

    let client = common::MockClient::new("tlp_srv_exp", grant);
    let (edge_addr, pool, _proxy) = common::spawn_edge(client.clone()).await;

    let (_g, cancel) = common::connect_client(
        edge_addr,
        "tlp_srv_exp",
        upstream,
        vec![RouteRequest {
            id: "rt_exp".into(),
            kind: RouteKind::Http,
            subdomain: Some("expire".into()),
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

    cancel.cancel();

    // Wait for 1s grace hold to expire and trigger close report.
    tokio::time::timeout(Duration::from_secs(3), async {
        while client.closed_reports.lock().await.is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("grace hold did not expire in time");

    let reports = client.closed_reports.lock().await;
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].session_id, session_id);
    assert_eq!(reports[0].reason, "grace_hold_expired");
    assert!(
        pool.store()
            .get_http("expire.example.test")
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn post_h32_max_session_seconds_expiry_skips_grace_hold_and_rejects_reconnect() {
    let upstream =
        common::spawn_router(Router::new().route("/ping", get(|| async { "pong" }))).await;
    let session_id = Uuid::new_v4();
    let grant = Grant {
        session_id,
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rt_max_ttl".into(),
        grace_hold_secs: 15,
        routes: vec![Route {
            id: "rt_ttl".into(),
            kind: RouteKind::Http,
            host: Some("maxttl.example.test".into()),
            region: None,
            port: None,
            target: upstream.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits {
            max_session_seconds: Some(1),
            ..Limits::default()
        },
        update_notice: None,
        extra: None,
    };

    let client = common::MockClient::new("tlp_srv_ttl", grant);
    let (edge_addr, pool, _proxy) = common::spawn_edge(client.clone()).await;

    let (_g, _cancel) = common::connect_client(
        edge_addr,
        "tlp_srv_ttl",
        upstream,
        vec![RouteRequest {
            id: "rt_ttl".into(),
            kind: RouteKind::Http,
            subdomain: Some("maxttl".into()),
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

    // Wait slightly over 1s for max_session_seconds to fire; it must skip 15s grace-hold immediately.
    tokio::time::timeout(Duration::from_secs(3), async {
        while client.closed_reports.lock().await.is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("max_session_seconds expiry did not fire in time");

    assert_eq!(client.closed_reports.lock().await.len(), 1);
    assert!(
        !pool.is_http_grace_hold("maxttl.example.test").await,
        "max_session_seconds expiry must skip grace-hold"
    );
    assert!(
        pool.validate_reconnect(session_id, "rt_max_ttl")
            .await
            .is_none(),
        "expired session must never be resumable via reconnect_token"
    );
}
