//! Integration tests for the unified `telporad` daemon:
//! - Authenticated Unix socket IPC (`401` on wrong/missing token)
//! - Zero-polling `/v1/events` WebSocket push across independent clients
//! - Breakpoint & Mock rule persistence across daemon restart (`state.json`)
//! - Vite `public/hot` crash-recovery journal on daemon startup
//! - Daemon-backed Local MCP v2 JSON-RPC (20 tools, 5 resources, 4 prompts, `--read-only`,
//!   `origin=mcp` sensitive port hard-blocks + OOB human confirmation)

use std::time::Duration;

use serde_json::json;
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::protocol::{ConfirmMcpPortRequest, DaemonEvent, SaveProfileRequest};
use telpora_client::daemon::server::{DaemonServerHandle, DaemonStartOptions};
use telpora_client::detect::vite::ViteHotGuard;
use telpora_client::inspector::breakpoints::BreakpointRule;
use telpora_client::inspector::mocks::MockRule;
use telpora_client::mcp::handle_jsonrpc_message;
use telpora_protocol::Edition;

#[tokio::test]
async fn daemon_ipc_auth_zero_polling_ws_push_state_persistence_and_vite_recovery() {
    let tmp = tempfile::tempdir().unwrap();
    let daemon_dir = tmp.path().join("daemon");
    let profiles_path = tmp.path().join("profiles.toml");
    let credentials_path = tmp.path().join("credentials.toml");
    let allowlist_path = tmp.path().join("mcp-allowlist.toml");
    let decoders_dir = tmp.path().join("decoders");

    // 1. Seed a simulated crashed Vite `public/hot` rewrite in the crash-recovery journal.
    let fake_project = tmp.path().join("vite-app");
    std::fs::create_dir_all(fake_project.join("public")).unwrap();
    let hot_path = fake_project.join("public").join("hot");
    std::fs::write(&hot_path, "http://127.0.0.1:5173\n").unwrap();
    let journal_path = daemon_dir.join("vite-hot-journal.json");
    let guard = ViteHotGuard::rewrite(
        hot_path.clone(),
        "https://demo.telpora.test",
        Some(journal_path.clone()),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&hot_path).unwrap().trim(),
        "https://demo.telpora.test"
    );
    // Simulate abrupt crash (skip Drop restore).
    std::mem::forget(guard);
    assert!(journal_path.exists());

    // 2. Start `telporad` -> crash journal immediately restores `public/hot`!
    let handle = DaemonServerHandle::start(DaemonStartOptions {
        daemon_dir: Some(daemon_dir.clone()),
        profiles_path: Some(profiles_path.clone()),
        credentials_path: Some(credentials_path.clone()),
        allowlist_path: Some(allowlist_path.clone()),
        custom_decoders_dir: Some(decoders_dir.clone()),
        enable_inspector: true,
        inspector_port: 0,
        inspector_spa_router: None,
    })
    .await
    .unwrap();

    assert_eq!(
        std::fs::read_to_string(&hot_path).unwrap().trim(),
        "http://127.0.0.1:5173"
    );
    assert!(!journal_path.exists());

    // 3. Verify two independent pure IPC clients connect and share zero-polling WS push.
    let client_a = DaemonClient::try_connect_in(&daemon_dir)
        .await
        .unwrap()
        .expect("daemon client A should connect");
    let client_b = DaemonClient::try_connect_in(&daemon_dir)
        .await
        .unwrap()
        .expect("daemon client B should connect");

    let health = client_a.health().await.unwrap();
    assert!(health.ok);
    assert!(health.inspector_url.is_some());

    // Verify wrong daemon IPC token is rejected with 401 over the Unix socket.
    #[cfg(unix)]
    {
        use bytes::Bytes;
        use http::{Method, Request};
        use http_body_util::Full;
        use hyper::client::conn::http1;
        use hyper_util::rt::TokioIo;
        use telpora_client::daemon::protocol::HEADER_DAEMON_TOKEN;
        let sock = handle.metadata.socket_path.as_deref().unwrap();
        let stream = tokio::net::UnixStream::connect(sock).await.unwrap();
        let (mut sender, conn) = http1::handshake(TokioIo::new(stream)).await.unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let bad_req = Request::builder()
            .method(Method::GET)
            .uri("/v1/health")
            .header("host", "telporad.local")
            .header(HEADER_DAEMON_TOKEN, "wrong-token")
            .body(Full::new(Bytes::new()))
            .unwrap();
        let resp = sender.send_request(bad_req).await.unwrap();
        assert_eq!(resp.status(), http::StatusCode::UNAUTHORIZED);
    }

    // Subscribe on Client B BEFORE mutating via Client A -> zero polling!
    let mut events_rx = client_b.subscribe_events().await.unwrap();

    // Save profile via Client A -> Client B receives ProfileChanged immediately!
    let saved_prof = client_a
        .profiles_save(&SaveProfileRequest {
            name: "local-server".into(),
            server_url: "http://127.0.0.1:8080".into(),
            edition: Edition::Server,
            workspace_id: None,
            default_region: None,
        })
        .await
        .unwrap();
    assert_eq!(saved_prof.name, "local-server");

    let evt = tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("event should arrive immediately without polling")
        .unwrap();
    assert!(matches!(evt, DaemonEvent::ProfileChanged { .. }));

    // Add Breakpoint + Mock via Client A -> Client B receives RulesChanged immediately!
    let bp = client_a
        .breakpoints_upsert(&BreakpointRule {
            id: String::new(),
            name: "Webhook pause".into(),
            enabled: true,
            scope_key: None,
            method: Some("POST".into()),
            path_pattern: "/webhooks/*".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(!bp.id.is_empty());

    let mock = client_a
        .mocks_upsert(&MockRule {
            id: String::new(),
            name: "Mock health".into(),
            enabled: true,
            scope_key: None,
            method: Some("GET".into()),
            path_pattern: "/mock/ping".into(),
            status: 201,
            headers: vec![("x-mocked".into(), "yes".into())],
            body: r#"{"ok":true}"#.into(),
            delay_ms: 0,
        })
        .await
        .unwrap();
    assert!(!mock.id.is_empty());

    let evt2 = tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(evt2, DaemonEvent::RulesChanged));

    // 4. Test Local MCP v2 JSON-RPC directly against `telporad`!
    let tools_reply = handle_jsonrpc_message(
        &client_a,
        false,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await
    .unwrap();
    let tools = tools_reply["result"]["tools"].as_array().unwrap();
    assert!(
        tools.len() >= 20,
        "expected >=20 MCP tools, got {}",
        tools.len()
    );
    for t in tools {
        assert!(
            t.get("annotations").is_some(),
            "every MCP tool must declare ToolAnnotations"
        );
    }

    // --read-only hides & rejects mutating tools!
    let ro_reply = handle_jsonrpc_message(
        &client_a,
        true,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "mock_delete", "arguments": { "id": mock.id } }
        }),
    )
    .await
    .unwrap();
    assert!(ro_reply.get("error").is_some());

    // Resources (5) & Prompts (4)
    let res_reply = handle_jsonrpc_message(
        &client_a,
        false,
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list" }),
    )
    .await
    .unwrap();
    assert_eq!(
        res_reply["result"]["resources"].as_array().unwrap().len(),
        5
    );

    let prompts_reply = handle_jsonrpc_message(
        &client_a,
        false,
        &json!({ "jsonrpc": "2.0", "id": 4, "method": "prompts/list" }),
    )
    .await
    .unwrap();
    assert_eq!(
        prompts_reply["result"]["prompts"].as_array().unwrap().len(),
        4
    );

    // MCP OOB port confirmation via daemon IPC (wrong phrase rejected, exact phrase accepted).
    assert!(
        client_a
            .mcp_policy_confirm(&ConfirmMcpPortRequest {
                port: 5432,
                reason: "Local PG debug".into(),
                confirmation_phrase: "WRONG PHRASE".into(),
            })
            .await
            .is_err()
    );
    let pol = client_a
        .mcp_policy_confirm(&ConfirmMcpPortRequest {
            port: 5432,
            reason: "Local PG debug".into(),
            confirmation_phrase: "ALLOW PORT 5432".into(),
        })
        .await
        .unwrap();
    assert!(pol.overrides.iter().any(|o| o.port == 5432));

    // 5. Shut down daemon and reboot -> verify breakpoints & mocks persist via `state.json`!
    handle.shutdown().await;
    assert!(
        DaemonClient::try_connect_in(&daemon_dir)
            .await
            .unwrap()
            .is_none()
    );

    let handle2 = DaemonServerHandle::start(DaemonStartOptions {
        daemon_dir: Some(daemon_dir.clone()),
        profiles_path: Some(profiles_path),
        credentials_path: Some(credentials_path),
        allowlist_path: Some(allowlist_path),
        custom_decoders_dir: Some(decoders_dir),
        enable_inspector: false,
        inspector_port: 0,
        inspector_spa_router: None,
    })
    .await
    .unwrap();

    let client_c = DaemonClient::try_connect_in(&daemon_dir)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(client_c.breakpoints_list().await.unwrap().len(), 1);
    assert_eq!(client_c.mocks_list().await.unwrap().len(), 1);

    handle2.shutdown().await;
}

#[test]
fn default_daemon_dir_matches_profile_and_credentials_dir() {
    if std::env::var_os("TELPORA_DAEMON_DIR").is_some()
        || std::env::var_os("TELPORA_CONFIG_DIR").is_some()
    {
        return;
    }
    let daemon = telpora_client::daemon::daemon_dir().unwrap();
    let profiles = telpora_client::profile::ProfileStore::default_path().unwrap();
    let creds = telpora_client::keychain::FileFallback::default_path().unwrap();
    assert_eq!(daemon, profiles.parent().unwrap());
    assert_eq!(daemon, creds.parent().unwrap());
}

#[tokio::test]
async fn mcp_breakpoints_v2_quick_filter_global_mute_delete_and_secret_redaction() {
    use telpora_client::inspector::breakpoints::{BreakpointPhase, PausedRequest};

    let tmp = tempfile::tempdir().unwrap();
    let daemon_dir = tmp.path().join("daemon");
    let profiles_path = tmp.path().join("profiles.toml");
    let credentials_path = tmp.path().join("credentials.toml");
    let allowlist_path = tmp.path().join("mcp-allowlist.toml");
    let decoders_dir = tmp.path().join("decoders");

    let handle = DaemonServerHandle::start(DaemonStartOptions {
        daemon_dir: Some(daemon_dir.clone()),
        profiles_path: Some(profiles_path.clone()),
        credentials_path: Some(credentials_path.clone()),
        allowlist_path: Some(allowlist_path.clone()),
        custom_decoders_dir: Some(decoders_dir.clone()),
        enable_inspector: true,
        inspector_port: 0,
        inspector_spa_router: None,
    })
    .await
    .unwrap();

    let client = DaemonClient::try_connect_in(&daemon_dir)
        .await
        .unwrap()
        .unwrap();

    // 1. MCP `breakpoint_upsert` using Quick Filter DSL
    let upsert_reply = handle_jsonrpc_message(
        &client,
        false,
        &json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "breakpoint_upsert",
                "arguments": {
                    "name": "Stripe Fail Once",
                    "quick_filter": "POST /webhooks/* status:5xx json:$.type=invoice.failed oneshot:true"
                }
            }
        }),
    )
    .await
    .unwrap();
    assert!(upsert_reply.get("error").is_none(), "reply: {upsert_reply}");
    let rules = client.breakpoints_list().await.unwrap();
    assert_eq!(rules.len(), 1);
    let rule = &rules[0];
    assert_eq!(rule.method.as_deref(), Some("POST"));
    assert_eq!(rule.path_pattern, "/webhooks/*");
    assert_eq!(rule.max_hits, Some(1));
    assert_eq!(rule.phase, BreakpointPhase::Response);
    assert_eq!(rule.conditions.len(), 2);

    // 2. MCP `breakpoint_set_global` + persistence across restart
    let mute_reply = handle_jsonrpc_message(
        &client,
        false,
        &json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "breakpoint_set_global",
                "arguments": { "enabled": false }
            }
        }),
    )
    .await
    .unwrap();
    assert!(mute_reply.get("error").is_none());
    assert!(!client.breakpoints_global_status().await.unwrap().enabled);

    // Verify `breakpoints_list` reports global_enabled = false
    let list_reply = handle_jsonrpc_message(
        &client,
        false,
        &json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": { "name": "breakpoints_list", "arguments": {} }
        }),
    )
    .await
    .unwrap();
    let list_text = list_reply["result"]["content"][0]["text"].as_str().unwrap();
    assert!(list_text.contains(r#""global_enabled": false"#));

    // Restart daemon and verify global mute persisted!
    let rule_id = rule.id.clone();
    handle.shutdown().await;
    let handle2 = DaemonServerHandle::start(DaemonStartOptions {
        daemon_dir: Some(daemon_dir.clone()),
        profiles_path: Some(profiles_path),
        credentials_path: Some(credentials_path),
        allowlist_path: Some(allowlist_path),
        custom_decoders_dir: Some(decoders_dir),
        enable_inspector: true,
        inspector_port: 0,
        inspector_spa_router: None,
    })
    .await
    .unwrap();
    let client2 = DaemonClient::try_connect_in(&daemon_dir)
        .await
        .unwrap()
        .unwrap();
    assert!(!client2.breakpoints_global_status().await.unwrap().enabled);

    // 3. MCP `breakpoint_delete` removes the rule cleanly
    let del_reply = handle_jsonrpc_message(
        &client2,
        false,
        &json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": {
                "name": "breakpoint_delete",
                "arguments": { "id": rule_id }
            }
        }),
    )
    .await
    .unwrap();
    assert!(del_reply.get("error").is_none());
    assert!(client2.breakpoints_list().await.unwrap().is_empty());

    // 4. Verify `PausedRequest::for_ai()` scrubs sensitive headers and body tokens
    let raw_paused = PausedRequest {
        id: "p_secret".into(),
        rule_id: "r1".into(),
        rule_name: "Secret Check".into(),
        scope_key: "local:app".into(),
        route_id: "rt_1".into(),
        host: Some("app.local.test".into()),
        tunnel_name: Some("app".into()),
        phase: BreakpointPhase::Response,
        method: "POST".into(),
        path: "/api/auth".into(),
        headers: vec![
            ("authorization".into(), "Bearer tlp_usr_secret123".into()),
            ("cookie".into(), "session=supersecret".into()),
            ("x-safe".into(), "visible".into()),
        ],
        body: b"token=sk_live_abcdefgh1234567890".to_vec(),
        body_truncated: false,
        body_is_binary: false,
        body_size_bytes: 32,
        response_status: Some(200),
        response_headers: vec![
            ("set-cookie".into(), "sid=topsecret".into()),
            ("content-type".into(), "application/json".into()),
        ],
        response_body: br#"{"key":"ghp_1234567890abcdefghij1234567890"}"#.to_vec(),
        response_body_truncated: false,
        response_body_is_binary: false,
        response_body_size_bytes: 44,
        response_decoded_from: None,
        ws_direction: None,
        ws_opcode: None,
        ws_seq: None,
        ws_entry_id: None,
        paused_at_unix_ms: 1_700_000_000_000,
        expires_at_unix_ms: 1_700_000_300_000,
    };
    let redacted = raw_paused.for_ai();
    let dumped = serde_json::to_string(&redacted).unwrap();
    assert!(!dumped.contains("tlp_usr_secret123"));
    assert!(!dumped.contains("supersecret"));
    assert!(!dumped.contains("topsecret"));
    assert!(!dumped.contains("sk_live_abcdefgh1234567890"));
    assert!(!dumped.contains("ghp_1234567890"));
    assert!(dumped.contains("visible"));

    handle2.shutdown().await;
}
