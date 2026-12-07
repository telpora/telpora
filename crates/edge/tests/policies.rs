mod common;

use std::net::IpAddr;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::{get, post};
use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use telpora_edge::ClientIp;
use telpora_protocol::{
    BasicAuth, Edition, Grant, Hmac as HmacPolicy, HmacAlgorithm, Limits, Policy, Route, RouteKind,
    RouteRequest,
};
use tower::ServiceExt;
use uuid::Uuid;

#[tokio::test]
async fn enforces_basic_auth_ip_allow_hmac_payload_cap_and_rate_limit_end_to_end() {
    let upstream = common::spawn_router(Router::new().route("/ok", get(|| async { "ok" })).route(
        "/hook",
        post(|body: String| async move { format!("hook:{body}") }),
    ))
    .await;

    let pass_hash = hex::encode(Sha256::digest(b"topsecret"));
    let hmac_secret = "whsec_live_test";

    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_pol_test_token_0123456789".into(),
        grace_hold_secs: 0,
        routes: vec![Route {
            id: "rt_pol".into(),
            kind: RouteKind::Http,
            host: Some("pol.example.test".into()),
            region: None,
            port: None,
            target: upstream.to_string(),
            policy: Some(Policy {
                basic_auth: Some(BasicAuth {
                    username: "alice".into(),
                    password_sha256: pass_hash,
                }),
                bearer_token: None,
                ip_allow: vec!["203.0.113.0/24".into()],
                ip_deny: vec!["203.0.113.99/32".into()],
                hmac: Some(HmacPolicy {
                    header: "x-sig".into(),
                    secret: hmac_secret.into(),
                    algorithm: HmacAlgorithm::Sha256,
                    prefix: Some("sha256=".into()),
                }),
            }),
            extra: None,
        }],
        limits: Limits {
            max_bytes_per_sec: None,
            max_requests_per_min: Some(4),
            max_payload_bytes: Some(32),
            max_session_seconds: None,
        },
        update_notice: None,
        extra: None,
    };

    let client = common::MockClient::new("tlp_srv_pol", grant);
    let (edge_addr, _pool, proxy) = common::spawn_edge(client).await;

    let (_granted, cancel) = common::connect_client(
        edge_addr,
        "tlp_srv_pol",
        upstream,
        vec![RouteRequest {
            id: "rt_pol".into(),
            kind: RouteKind::Http,
            subdomain: Some("pol".into()),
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

    let good_basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("alice:topsecret")
    );
    let payload = br#"{"ok":true}"#;
    let mut mac = Hmac::<Sha256>::new_from_slice(hmac_secret.as_bytes()).unwrap();
    mac.update(payload);
    let good_sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));

    // 1. Disallowed client IP -> 403
    let mut req = Request::builder()
        .method("POST")
        .uri("/hook")
        .header("host", "pol.example.test")
        .header("authorization", &good_basic)
        .header("x-sig", &good_sig)
        .body(Body::from(payload.as_slice()))
        .unwrap();
    req.extensions_mut()
        .insert(ClientIp("198.51.100.1".parse::<IpAddr>().unwrap()));
    let resp = proxy.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 2. Allowed IP but missing Basic Auth -> 401 with WWW-Authenticate
    let mut req = Request::builder()
        .method("POST")
        .uri("/hook")
        .header("host", "pol.example.test")
        .header("x-sig", &good_sig)
        .body(Body::from(payload.as_slice()))
        .unwrap();
    req.extensions_mut()
        .insert(ClientIp("203.0.113.10".parse::<IpAddr>().unwrap()));
    let resp = proxy.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert!(resp.headers().contains_key("www-authenticate"));

    // 3. Oversized payload (> 32 bytes) -> 413
    let mut req = Request::builder()
        .method("POST")
        .uri("/hook")
        .header("host", "pol.example.test")
        .header("authorization", &good_basic)
        .header("x-sig", &good_sig)
        .body(Body::from("x".repeat(64)))
        .unwrap();
    req.extensions_mut()
        .insert(ClientIp("203.0.113.10".parse::<IpAddr>().unwrap()));
    let resp = proxy.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // 4. All policies satisfied -> 200 OK
    let mut req = Request::builder()
        .method("POST")
        .uri("/hook")
        .header("host", "pol.example.test")
        .header("authorization", &good_basic)
        .header("x-sig", &good_sig)
        .body(Body::from(payload.as_slice()))
        .unwrap();
    req.extensions_mut()
        .insert(ClientIp("203.0.113.10".parse::<IpAddr>().unwrap()));
    let resp = proxy.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 5. 5th request exceeds max_requests_per_min = 4 -> 429 Too Many Requests
    let mut req = Request::builder()
        .method("POST")
        .uri("/hook")
        .header("host", "pol.example.test")
        .header("authorization", &good_basic)
        .header("x-sig", &good_sig)
        .body(Body::from(payload.as_slice()))
        .unwrap();
    req.extensions_mut()
        .insert(ClientIp("203.0.113.10".parse::<IpAddr>().unwrap()));
    let resp = proxy.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);

    cancel.cancel();
}
