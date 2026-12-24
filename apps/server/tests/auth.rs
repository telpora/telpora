mod common;

use axum::http::{Method, StatusCode};
use common::TestServer;
use serde_json::json;

#[tokio::test]
async fn capabilities_advertises_personal_server_edition_only() {
    let srv = TestServer::start_default().await;
    let (status, _, body) = srv
        .json_request(Method::GET, "/api/v1/capabilities", None, None, None)
        .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["edition"], "server");
    assert_eq!(body["features"]["custom_domains"], true);
    assert_eq!(body["features"]["tcp"], true);
    assert_eq!(body["features"]["billing"], false);
    assert_eq!(body["features"]["workspaces"], false);
    assert_eq!(body["features"]["multi_region"], false);
    assert_eq!(body["features"]["inbox"], false);
}

#[tokio::test]
async fn owner_setup_is_singleton_and_session_lifecycle_works() {
    let srv = TestServer::start_default().await;

    // Uninitialized initially
    let (status, _, body) = srv
        .json_request(Method::GET, "/panel/api/status", None, None, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["initialized"], false);

    // First setup succeeds and sets HttpOnly; SameSite=Lax cookie
    let (status, headers, body) = srv
        .json_request(
            Method::POST,
            "/panel/api/setup",
            Some(json!({ "email": "owner@example.com", "password": "correct-horse-battery" })),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["email"], "owner@example.com");
    let set_cookie = headers
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .expect("Set-Cookie present");
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    let cookie = common::extract_cookie_pair(&headers).unwrap();

    // Second owner setup MUST be rejected with 409 Conflict
    let (status, _, _) = srv
        .json_request(
            Method::POST,
            "/panel/api/setup",
            Some(json!({ "email": "attacker@example.com", "password": "another-password" })),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // /panel/api/me requires valid session cookie
    let (status, _, _) = srv
        .json_request(Method::GET, "/panel/api/me", None, None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, body) = srv
        .json_request(Method::GET, "/panel/api/me", None, Some(&cookie), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["email"], "owner@example.com");

    // Logout invalidates session cookie
    let (status, _, _) = srv
        .json_request(Method::POST, "/panel/api/logout", None, Some(&cookie), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, _) = srv
        .json_request(Method::GET, "/panel/api/me", None, Some(&cookie), None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Login with wrong password fails; correct password succeeds
    let (status, _, _) = srv
        .json_request(
            Method::POST,
            "/panel/api/login",
            Some(json!({ "email": "owner@example.com", "password": "wrong-password" })),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, headers, _) = srv
        .json_request(
            Method::POST,
            "/panel/api/login",
            Some(json!({ "email": "owner@example.com", "password": "correct-horse-battery" })),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let new_cookie = common::extract_cookie_pair(&headers).unwrap();
    let (status, _, _) = srv
        .json_request(Method::GET, "/panel/api/me", None, Some(&new_cookie), None)
        .await;
    assert_eq!(status, StatusCode::OK);

    // /panel/api/settings must NEVER leak internal secret material (e.g. token_pepper)
    let (status, _, settings) = srv
        .json_request(
            Method::GET,
            "/panel/api/settings",
            None,
            Some(&new_cookie),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let custom = settings["custom"].as_object().expect("custom object");
    assert!(
        !custom.contains_key("token_pepper"),
        "token_pepper must never be exposed by /panel/api/settings"
    );
}

#[tokio::test]
async fn server_tokens_enforce_bearer_only_reject_query_string_and_support_revocation() {
    let srv = TestServer::start_default().await;
    let cookie = srv
        .setup_owner("owner@example.com", "strong-password-123")
        .await;

    // Mint tlp_srv_ token
    let (status, _, created) = srv
        .json_request(
            Method::POST,
            "/panel/api/tokens",
            Some(json!({ "name": "laptop", "scopes": ["tunnel:http", "tunnel:tcp"] })),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let token_id = created["token"]["id"].as_str().unwrap().to_owned();
    let plaintext = created["plaintext"].as_str().unwrap().to_owned();
    assert!(plaintext.starts_with("tlp_srv_"));

    // Valid Bearer succeeds on /api/v1/whoami
    let (status, _, whoami) = srv
        .json_request(Method::GET, "/api/v1/whoami", None, None, Some(&plaintext))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(whoami["edition"], "server");
    assert_eq!(whoami["token_prefix"], "tlp_srv_");
    assert_eq!(whoami["email"], "owner@example.com");
    assert!(whoami["workspace_id"].is_null());

    // Query-string ?token= MUST be rejected with 401 (even if Bearer header is also present!)
    let (status, _, _) = srv
        .json_request(
            Method::GET,
            &format!("/api/v1/whoami?token={plaintext}"),
            None,
            None,
            Some(&plaintext),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Revoke token -> subsequent Bearer call returns 401
    let (status, _, _) = srv
        .json_request(
            Method::DELETE,
            &format!("/panel/api/tokens/{token_id}"),
            None,
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, _) = srv
        .json_request(Method::GET, "/api/v1/whoami", None, None, Some(&plaintext))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn rfc8628_device_flow_approve_poll_and_deny() {
    let srv = TestServer::start_default().await;
    let cookie = srv
        .setup_owner("owner@example.com", "strong-password-123")
        .await;

    // 1. Start device login
    let (status, _, start) = srv
        .json_request(
            Method::POST,
            "/api/v1/auth/device/code",
            Some(json!({ "client_name": "macbook-cli" })),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let device_code = start["device_code"].as_str().unwrap().to_owned();
    let user_code = start["user_code"].as_str().unwrap().to_owned();
    assert_eq!(user_code.len(), 9); // XXXX-XXXX
    assert_eq!(start["expires_in"], 600);

    // 2. Poll before approval -> authorization_pending
    let (status, _, pending) = srv
        .json_request(
            Method::POST,
            "/api/v1/auth/device/poll",
            Some(json!({ "device_code": device_code })),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(pending["error"], "authorization_pending");

    // 3. Owner approves via panel (lowercase without hyphen tests Crockford normalization)
    let normalized_input = user_code.replace('-', "").to_ascii_lowercase();
    let (status, _, _) = srv
        .json_request(
            Method::POST,
            "/panel/api/device/approve",
            Some(json!({ "user_code": normalized_input })),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // 4. First poll returns minted tlp_srv_ access_token
    let (status, _, approved) = srv
        .json_request(
            Method::POST,
            "/api/v1/auth/device/poll",
            Some(json!({ "device_code": device_code })),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let minted_token = approved["access_token"].as_str().unwrap().to_owned();
    assert!(minted_token.starts_with("tlp_srv_"));

    // 5. Second poll fails (one-time token delivery)
    let (status, _, replay) = srv
        .json_request(
            Method::POST,
            "/api/v1/auth/device/poll",
            Some(json!({ "device_code": device_code })),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(replay["error"], "expired_token");

    // 6. Minted token authenticates /api/v1/whoami
    let (status, _, whoami) = srv
        .json_request(
            Method::GET,
            "/api/v1/whoami",
            None,
            None,
            Some(&minted_token),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(whoami["token_prefix"], "tlp_srv_");

    // 7. Denied device code returns access_denied on poll
    let (_, _, start2) = srv
        .json_request(Method::POST, "/api/v1/auth/device/code", None, None, None)
        .await;
    let dc2 = start2["device_code"].as_str().unwrap().to_owned();
    let uc2 = start2["user_code"].as_str().unwrap().to_owned();

    let (status, _, _) = srv
        .json_request(
            Method::POST,
            "/panel/api/device/deny",
            Some(json!({ "user_code": uc2 })),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, denied) = srv
        .json_request(
            Method::POST,
            "/api/v1/auth/device/poll",
            Some(json!({ "device_code": dc2 })),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(denied["error"], "access_denied");
}

#[tokio::test]
async fn server_hardening_utf8_user_code_h2_multi_cookie_and_panel_csrf() {
    use axum::body::Body;
    use axum::http::Request;
    use std::net::SocketAddr;
    use telpora_server::auth::Auth;

    // 1. RUST-H2: Multi-byte UTF-8 input whose byte len == 8 must never panic.
    assert_eq!(Auth::normalize_user_code("éééé"), "éééé");
    assert_eq!(Auth::normalize_user_code("😀😀"), "😀😀");

    let srv = TestServer::start_default().await;
    let cookie = srv
        .setup_owner("owner@example.com", "strong-password-123")
        .await;
    let peer = SocketAddr::from(([127, 0, 0, 1], 40000));

    // 2. RUST-H13: HTTP/2 multiple Cookie headers authenticate panel sessions & set X-Frame-Options: DENY.
    let h2_req = Request::builder()
        .method(Method::GET)
        .uri("/panel/api/me")
        .header("host", "tunnel.test")
        .header("cookie", "other=1")
        .header("cookie", &cookie)
        .body(Body::empty())
        .unwrap();
    let h2_resp = srv.oneshot_with_peer(h2_req, peer).await;
    assert_eq!(h2_resp.status(), StatusCode::OK);
    assert_eq!(
        h2_resp
            .headers()
            .get("x-frame-options")
            .and_then(|v| v.to_str().ok()),
        Some("DENY")
    );

    // 3. RUST-H13: Cross-origin POST /panel/api/tokens rejected with 403 Forbidden.
    let csrf_req = Request::builder()
        .method(Method::POST)
        .uri("/panel/api/tokens")
        .header("host", "tunnel.test")
        .header("origin", "https://evil.example")
        .header("cookie", &cookie)
        .header("content-type", "application/json")
        .body(Body::from(r#"{"name":"evil","scopes":["tunnel:http"]}"#))
        .unwrap();
    let csrf_resp = srv.oneshot_with_peer(csrf_req, peer).await;
    assert_eq!(csrf_resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn device_approval_is_atomic_and_ephemeral_slots_persist_across_restart() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let cfg1 = telpora_server::config::Config {
        data_dir: tmp.path().to_path_buf(),
        base_domain: "test.local".into(),
        ephemeral_slots: 16,
        ..telpora_server::config::Config::default()
    };

    let srv1 = telpora_server::App::build(cfg1)
        .await
        .expect("start server 1");
    assert_eq!(srv1.bridge.slots().max_slots(), 16);

    srv1.storage
        .set_setting("ephemeral_slots", "48")
        .await
        .expect("save ephemeral_slots");

    let initiated = srv1
        .storage
        .create_device_code(
            "hash_device_atomic_1",
            "ABCD-EFGH",
            "cli-test",
            &["tunnel:http".into()],
        )
        .await
        .expect("create device code");
    let token_rec = srv1
        .storage
        .approve_device_code(&initiated.user_code, &srv1.auth)
        .await
        .expect("approve device code");
    let tokens = srv1.storage.list_tokens().await.expect("list tokens");
    assert!(
        tokens.iter().any(|t| t.id == token_rec.id),
        "Approved device code token must exist immediately in tokens table"
    );

    drop(srv1);

    let cfg2 = telpora_server::config::Config {
        data_dir: tmp.path().to_path_buf(),
        base_domain: "test.local".into(),
        ephemeral_slots: 16,
        ..telpora_server::config::Config::default()
    };
    let srv2 = telpora_server::App::build(cfg2)
        .await
        .expect("start server 2");
    assert_eq!(
        srv2.bridge.slots().max_slots(),
        48,
        "Persisted ephemeral_slots must survive server restart"
    );
}
