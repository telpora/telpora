mod common;

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::http::header::{AUTHORIZATION, HOST};
use axum::http::{Method, Request, StatusCode};
use axum::routing::post;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::{TestServer, connect_tunnel_client};
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::BodyExt;
use serde_json::json;
use sha2::{Digest, Sha256};
use telpora_protocol::{CONNECT_PATH, Edition, RouteKind, RouteRequest};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn http_tunnel_e2e_enforces_policies_and_supports_panel_live_list_and_disconnect() {
    let srv = TestServer::start_default().await;
    let cookie = srv
        .setup_owner("owner@example.com", "strong-password-123")
        .await;

    // 1. Mint API token
    let (_, _, tok_body) = srv
        .json_request(
            Method::POST,
            "/panel/api/tokens",
            Some(json!({ "name": "dev-cli" })),
            Some(&cookie),
            None,
        )
        .await;
    let token = tok_body["plaintext"].as_str().unwrap().to_owned();

    // 2. Reject query-string token on /_telpora/connect
    let bad_url = format!("ws://{}{CONNECT_PATH}?token={token}", srv.addr);
    let bad_req = bad_url.into_client_request().unwrap();
    let err = tokio_tungstenite::connect_async(bad_req).await;
    assert!(err.is_err(), "query-string token on WS connect must fail");

    // 3. Create reserved subdomain "hook" with BasicAuth + IpAllow + HMAC policy
    let pass_sha256 = hex::encode(Sha256::digest(b"s3cr3t"));
    let hmac_secret = "whsec_telpora_test";
    let (status, _, _) = srv
        .json_request(
            Method::POST,
            "/panel/api/subdomains",
            Some(json!({
                "name": "hook",
                "policy": {
                    "basic_auth": { "username": "alice", "password_sha256": pass_sha256 },
                    "ip_allow": ["203.0.113.0/24"],
                    "hmac": {
                        "header": "x-signature",
                        "secret": hmac_secret,
                        "algorithm": "sha256",
                        "prefix": "sha256="
                    }
                }
            })),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    // 4. Spin up a real local HTTP upstream server
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    let upstream_app = Router::new().route(
        "/webhook",
        post(|body: String| async move { format!("echo:{body}") }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(upstream_listener, upstream_app).await;
    });

    // 5. Connect real WSS+Yamux tunnel client
    let (grant, _client_cancel) = connect_tunnel_client(
        srv.addr,
        &token,
        vec![RouteRequest {
            id: "r1".into(),
            kind: RouteKind::Http,
            subdomain: Some("hook".into()),
            domain: None,
            port: None,
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        upstream_addr,
    )
    .await;

    assert_eq!(grant.edition, Edition::Server);
    assert!(grant.workspace_id.is_none());
    assert_eq!(grant.routes[0].host.as_deref(), Some("hook.tunnel.test"));

    let payload = r#"{"event":"deploy"}"#;
    let mut mac = Hmac::<Sha256>::new_from_slice(hmac_secret.as_bytes()).unwrap();
    mac.update(payload.as_bytes());
    let valid_sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
    let valid_basic = format!("Basic {}", STANDARD.encode("alice:s3cr3t"));
    let trusted_proxy_peer = SocketAddr::from(([127, 0, 0, 1], 45000));

    // 6a. Disallowed IP (via trusted proxy X-Forwarded-For) -> 403 Forbidden
    let req_bad_ip = Request::builder()
        .method(Method::POST)
        .uri("/webhook")
        .header(HOST, "hook.tunnel.test")
        .header("x-forwarded-for", "198.51.100.99")
        .header(AUTHORIZATION, &valid_basic)
        .header("x-signature", &valid_sig)
        .body(Body::from(payload))
        .unwrap();
    let resp = srv.oneshot_with_peer(req_bad_ip, trusted_proxy_peer).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 6b. Missing Basic Auth -> 401 Unauthorized
    let req_no_auth = Request::builder()
        .method(Method::POST)
        .uri("/webhook")
        .header(HOST, "hook.tunnel.test")
        .header("x-forwarded-for", "203.0.113.10")
        .header("x-signature", &valid_sig)
        .body(Body::from(payload))
        .unwrap();
    let resp = srv.oneshot_with_peer(req_no_auth, trusted_proxy_peer).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // 6c. Bad HMAC signature -> 401 Unauthorized
    let req_bad_hmac = Request::builder()
        .method(Method::POST)
        .uri("/webhook")
        .header(HOST, "hook.tunnel.test")
        .header("x-forwarded-for", "203.0.113.10")
        .header(AUTHORIZATION, &valid_basic)
        .header("x-signature", "sha256=deadbeef")
        .body(Body::from(payload))
        .unwrap();
    let resp = srv
        .oneshot_with_peer(req_bad_hmac, trusted_proxy_peer)
        .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // 6d. All policies satisfied -> 200 OK proxied through Yamux to upstream!
    let req_ok = Request::builder()
        .method(Method::POST)
        .uri("/webhook")
        .header(HOST, "hook.tunnel.test")
        .header("x-forwarded-for", "203.0.113.10")
        .header(AUTHORIZATION, &valid_basic)
        .header("x-signature", &valid_sig)
        .body(Body::from(payload))
        .unwrap();
    let resp = srv.oneshot_with_peer(req_ok, trusted_proxy_peer).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body_bytes.as_ref(), format!("echo:{payload}").as_bytes());

    // 7. /panel/api/tunnels lists active session with recorded request count
    let (status, _, tunnels) = srv
        .json_request(Method::GET, "/panel/api/tunnels", None, Some(&cookie), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let list = tunnels.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["session_id"], grant.session_id.to_string());
    assert!(list[0]["requests"].as_u64().unwrap() >= 1);

    // 8. Force-disconnect via /panel/api/tunnels/{id}
    let (status, _, _) = srv
        .json_request(
            Method::DELETE,
            &format!("/panel/api/tunnels/{}", grant.session_id),
            None,
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Tunnel list is now empty and visitor receives 404
    let (_, _, tunnels_after) = srv
        .json_request(Method::GET, "/panel/api/tunnels", None, Some(&cookie), None)
        .await;
    assert!(tunnels_after.as_array().unwrap().is_empty());

    let req_after = Request::builder()
        .method(Method::POST)
        .uri("/webhook")
        .header(HOST, "hook.tunnel.test")
        .header("x-forwarded-for", "203.0.113.10")
        .header(AUTHORIZATION, &valid_basic)
        .header("x-signature", &valid_sig)
        .body(Body::from(payload))
        .unwrap();
    let resp_after = srv.oneshot_with_peer(req_after, trusted_proxy_peer).await;
    assert_eq!(resp_after.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn tcp_tunnel_e2e_forwards_raw_bytes_over_yamux() {
    let srv = TestServer::start_default().await;
    let cookie = srv
        .setup_owner("owner@example.com", "strong-password-123")
        .await;

    let (_, _, tok_body) = srv
        .json_request(
            Method::POST,
            "/panel/api/tokens",
            Some(json!({ "name": "tcp-cli", "scopes": ["tunnel:tcp"] })),
            Some(&cookie),
            None,
        )
        .await;
    let token = tok_body["plaintext"].as_str().unwrap().to_owned();

    // Bind a free local port to serve as the static TCP port
    let public_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let public_addr = public_listener.local_addr().unwrap();
    let static_port = public_addr.port();

    // Register static TCP port in SQLite via panel API
    let (status, _, _) = srv
        .json_request(
            Method::POST,
            "/panel/api/tcp",
            Some(json!({ "port": static_port })),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    // Start TCP proxy listener for that port
    let tcp_cancel = CancellationToken::new();
    let srv_app = srv.app.clone();
    let child_cancel = tcp_cancel.clone();
    tokio::spawn(async move {
        let _ = srv_app
            .serve_tcp_port(public_listener, static_port, child_cancel)
            .await;
    });

    // Spin up a raw TCP echo upstream server
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = upstream_listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 256];
                while let Ok(n) = sock.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    if sock.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });

    // Connect tunnel client claiming the static TCP port
    let (grant, _client_cancel) = connect_tunnel_client(
        srv.addr,
        &token,
        vec![RouteRequest {
            id: "tcp1".into(),
            kind: RouteKind::Tcp,
            subdomain: None,
            domain: None,
            port: Some(static_port),
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        upstream_addr,
    )
    .await;
    assert_eq!(grant.routes[0].port, Some(static_port));

    // Visitor connects to public TCP port and exchanges raw bytes
    let mut visitor = TcpStream::connect(public_addr).await.unwrap();
    visitor.write_all(b"ping-telpora-tcp").await.unwrap();
    let mut reply = [0u8; 16];
    visitor.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"ping-telpora-tcp");

    tcp_cancel.cancel();
}
