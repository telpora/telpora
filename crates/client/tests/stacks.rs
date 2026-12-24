//! Integration tests for Phase 13 (`D20`): Hybrid Multi-Stack Registry, 3-Tier Preset
//! Library (with ETag caching & plaintext-secret prohibition), Folder Auto-Detect,
//! Live Local-Port Health Probes, `.env` Exports, and Golden Contract Deserialization.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::protocol::{
    DaemonEvent, LinkStackFileRequest, SavePresetRequest, SaveProfileRequest, SaveStackRequest,
};
use telpora_client::daemon::server::{DaemonServerHandle, DaemonStartOptions};
use telpora_client::daemon::store::DaemonStateStore;
use telpora_client::stacks::{
    PresetCatalogPayload, PresetScope, builtin_presets, detect_project_stack,
    format_stack_env_exports, probe_stack_targets,
};
use telpora_client::tunnel::config::ProjectConfig;
use telpora_protocol::Edition;
use tempfile::TempDir;
use tokio::net::TcpListener;

#[test]
fn golden_presets_contract_fixture_deserializes_cleanly() {
    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../managed/contracts/fixtures/presets.json");
    if !fixture_path.exists() {
        return;
    }
    let raw = fs::read_to_string(&fixture_path).expect("read presets.json fixture");
    let payload: PresetCatalogPayload =
        serde_json::from_str(&raw).expect("deserialize PresetCatalogPayload");
    assert_eq!(payload.presets.len(), 2);
    assert_eq!(payload.presets[0].scope, PresetScope::System);
    assert_eq!(payload.presets[1].scope, PresetScope::Workspace);
    for p in &payload.presets {
        ProjectConfig::parse_preset_toml(&p.toml)
            .unwrap_or_else(|e| panic!("fixture preset '{}' failed validation: {e}", p.slug));
    }
}

#[test]
fn builtin_presets_all_pass_zero_plaintext_secret_validation() {
    let presets = builtin_presets();
    assert_eq!(presets.len(), 6);
    for p in &presets {
        ProjectConfig::parse_preset_toml(&p.toml)
            .unwrap_or_else(|e| panic!("builtin preset '{}' invalid: {e}", p.slug));
    }

    // Plaintext bearer_token, basic_auth, and verify_webhook MUST be rejected
    let bad_bearer = r#"
[tunnels.api]
kind = "http"
target = "8000"
[tunnels.api.policy]
bearer_token = "sk_live_plaintext_secret"
"#;
    assert!(ProjectConfig::parse_preset_toml(bad_bearer).is_err());

    let bad_basic = r#"
[tunnels.api]
kind = "http"
target = "8000"
[tunnels.api.policy]
basic_auth = "admin:supersecret"
"#;
    assert!(ProjectConfig::parse_preset_toml(bad_basic).is_err());

    let bad_hmac = r#"
[tunnels.hooks]
kind = "http"
target = "8000"
[tunnels.hooks.policy]
verify_webhook = "stripe:whsec_live_1234"
"#;
    assert!(ProjectConfig::parse_preset_toml(bad_hmac).is_err());

    // Env placeholders MUST pass
    let safe = r#"
[tunnels.hooks]
kind = "http"
target = "8000"
[tunnels.hooks.policy]
basic_auth = "admin:${ADMIN_PASS}"
bearer_token = "${API_TOKEN}"
verify_webhook = "stripe:${STRIPE_SECRET}"
"#;
    assert!(ProjectConfig::parse_preset_toml(safe).is_ok());
}

#[test]
fn detect_project_stack_discovers_nextjs_laravel_and_docker_compose() {
    let tmp = TempDir::new().expect("tempdir");
    fs::write(
        tmp.path().join("package.json"),
        r#"{"dependencies":{"next":"16.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("composer.json"),
        r#"{"require":{"laravel/framework":"^13.0","laravel/reverb":"^1.0"}}"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("docker-compose.yml"),
        "services:\n  db:\n    image: postgres:16\n  cache:\n    image: redis:7\n",
    )
    .unwrap();

    let detected = detect_project_stack(tmp.path()).expect("detect project stack");
    assert!(detected.config.tunnels.contains_key("web"));
    assert!(detected.config.tunnels.contains_key("app"));
    assert!(detected.config.tunnels.contains_key("reverb"));
    assert!(detected.config.tunnels.contains_key("postgres"));
    assert!(detected.config.tunnels.contains_key("redis"));
    assert!(ProjectConfig::parse_toml(&detected.toml).is_ok());
}

#[tokio::test]
async fn probe_stack_targets_detects_live_listener_and_unbound_port() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let live_port = listener.local_addr().unwrap().port();

    // Grab an unused port by binding then dropping
    let dead_port = {
        let tmp = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        tmp.local_addr().unwrap().port()
    };

    let raw = format!(
        r#"
name = "health-test"

[tunnels.live]
kind = "http"
target = "{live_port}"
env_key = "CUSTOM_LIVE_URL"

[tunnels.dead]
kind = "tcp"
target = "127.0.0.1:{dead_port}"
"#
    );
    let cfg = ProjectConfig::parse_toml(&raw).expect("parse");
    let health = probe_stack_targets(&cfg, None).await;
    let live = health.iter().find(|h| h.key == "live").expect("live");
    let dead = health.iter().find(|h| h.key == "dead").expect("dead");
    assert!(live.reachable);
    assert!(!dead.reachable);

    let env_text = format_stack_env_exports(
        &cfg,
        &[
            "tcp://edge.example.com:20001".to_owned(),
            "https://live.example.com".to_owned(),
        ],
    );
    assert!(env_text.contains("DEAD_URL=tcp://edge.example.com:20001"));
    assert!(env_text.contains("CUSTOM_LIVE_URL=https://live.example.com"));
    drop(listener);
}

#[tokio::test]
async fn daemon_manages_multiple_stacks_presets_and_remote_etag_cache() {
    // 1. Start a mock Cloud Console `/api/v1/presets` server supporting ETag 304
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);
    let mock_etag = "W/\"cloud-v1\"";

    let app = Router::new().route(
        "/api/v1/presets",
        get(move |headers: HeaderMap| {
            let hits = Arc::clone(&hits_clone);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                if headers
                    .get(header::IF_NONE_MATCH)
                    .and_then(|v| v.to_str().ok())
                    == Some(mock_etag)
                {
                    return (
                        StatusCode::NOT_MODIFIED,
                        [(header::ETAG, HeaderValue::from_static(mock_etag))],
                        String::new(),
                    )
                        .into_response();
                }
                let body = serde_json::json!({
                    "presets": [
                        {
                            "id": "cloud-1",
                            "slug": "nextjs-api",
                            "scope": "system",
                            "name": "Next.js + API (Cloud Admin Managed)",
                            "description": "Overridden from Cloud Admin",
                            "category": "fullstack",
                            "tags": ["nextjs", "cloud"],
                            "toml": "name = \"nextjs\"\n\n[tunnels.web]\nkind = \"http\"\ntarget = \"3000\"\n",
                            "is_featured": true,
                            "sort_order": 1,
                            "read_only": true,
                            "updated_at": "2026-12-07T00:00:00Z"
                        },
                        {
                            "id": "ws-1",
                            "slug": "team-payments",
                            "scope": "workspace",
                            "name": "Team Payments",
                            "description": "Shared workspace preset",
                            "category": "webhooks",
                            "tags": ["payments"],
                            "toml": "name = \"pay\"\n\n[tunnels.hooks]\nkind = \"http\"\ntarget = \"9000\"\n",
                            "is_featured": false,
                            "sort_order": 50,
                            "read_only": false,
                            "updated_at": "2026-12-07T00:00:00Z"
                        }
                    ]
                });
                (
                    StatusCode::OK,
                    [(header::ETAG, HeaderValue::from_static(mock_etag))],
                    axum::Json(body),
                )
                    .into_response()
            }
        }),
    );

    let mock_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
    let mock_addr = mock_listener.local_addr().unwrap();
    let mock_task = tokio::spawn(async move {
        let _ = axum::serve(mock_listener, app).await;
    });

    // 2. Start isolated telporad and configure a Cloud profile pointing at the mock server
    let tmp = TempDir::new().expect("tempdir");
    let profiles_path = tmp.path().join("profiles.toml");

    let daemon = DaemonServerHandle::start(DaemonStartOptions {
        daemon_dir: Some(tmp.path().join("daemon")),
        profiles_path: Some(profiles_path),
        credentials_path: Some(tmp.path().join("creds.json")),
        allowlist_path: Some(tmp.path().join("allowlist.toml")),
        custom_decoders_dir: Some(tmp.path().join("decoders")),
        enable_inspector: false,
        ..DaemonStartOptions::default()
    })
    .await
    .expect("start daemon");

    let client = DaemonClient::try_connect_in(&tmp.path().join("daemon"))
        .await
        .expect("connect")
        .expect("daemon client");
    client
        .profiles_save(&SaveProfileRequest {
            name: "cloud".to_owned(),
            server_url: format!("http://{mock_addr}"),
            edition: Edition::Cloud,
            workspace_id: None,
            default_region: None,
        })
        .await
        .expect("save profile");
    client.profiles_select("cloud").await.expect("select");
    let mut events_rx = daemon.runtime.subscribe();

    // 3. Save two concurrent stacks (one app-managed, one file-linked)
    let app_stack = client
        .stacks_save(&SaveStackRequest {
            id: None,
            name: "billing-app".to_owned(),
            description: "App-managed stack".to_owned(),
            toml: "name = \"billing-app\"\n\n[tunnels.api]\nkind = \"http\"\ntarget = \"8000\"\n"
                .to_owned(),
            file_path: None,
            profile: Some("cloud".to_owned()),
            preset_slug: Some("nextjs-api".to_owned()),
            write_to_disk: false,
        })
        .await
        .expect("save app stack");
    assert!(app_stack.file_path.is_none());

    let evt = events_rx.recv().await.expect("StacksChanged event");
    assert!(matches!(evt, DaemonEvent::StacksChanged));

    let linked_file = tmp.path().join("telpora.toml");
    fs::write(
        &linked_file,
        "name = \"repo-app\"\n\n[tunnels.web]\nkind = \"http\"\ntarget = \"3000\"\n",
    )
    .unwrap();
    let linked_stack = client
        .stacks_link(&LinkStackFileRequest {
            file_path: linked_file.display().to_string(),
            profile: None,
        })
        .await
        .expect("link stack");
    assert_eq!(linked_stack.name, "repo-app");

    let all_stacks = client.stacks_list().await.expect("list stacks");
    assert_eq!(all_stacks.len(), 2);

    // 4. Save a Local preset and verify plaintext secret rejection
    let secret_err = client
        .presets_save(&SavePresetRequest {
            id: None,
            scope: PresetScope::Local,
            slug: "bad-local".to_owned(),
            name: "Bad Local".to_owned(),
            description: String::new(),
            category: "custom".to_owned(),
            tags: vec![],
            toml: "[tunnels.api]\nkind = \"http\"\ntarget = \"8000\"\n[tunnels.api.policy]\nbearer_token = \"plaintext\"\n".to_owned(),
            profile: None,
        })
        .await;
    assert!(secret_err.is_err());

    let local_preset = client
        .presets_save(&SavePresetRequest {
            id: None,
            scope: PresetScope::Local,
            slug: "my-local-stack".to_owned(),
            name: "My Local Stack".to_owned(),
            description: "Personal preset".to_owned(),
            category: "custom".to_owned(),
            tags: vec!["local".to_owned()],
            toml: "name = \"my-local\"\n\n[tunnels.api]\nkind = \"http\"\ntarget = \"4000\"\n"
                .to_owned(),
            profile: None,
        })
        .await
        .expect("save local preset");
    assert_eq!(local_preset.scope, PresetScope::Local);

    // 5. Fetch 3-tier merged presets twice -> second call hits ETag 304 and serves cached catalog
    let merged_1 = client
        .presets_list(Some("cloud"), false)
        .await
        .expect("presets 1");
    assert!(
        merged_1
            .iter()
            .any(|p| p.slug == "nextjs-api" && p.name == "Next.js + API (Cloud Admin Managed)")
    );
    assert!(
        merged_1
            .iter()
            .any(|p| p.slug == "team-payments" && p.scope == PresetScope::Workspace)
    );
    assert!(
        merged_1
            .iter()
            .any(|p| p.slug == "my-local-stack" && p.scope == PresetScope::Local)
    );
    // Remaining offline built-ins still present
    assert!(merged_1.iter().any(|p| p.slug == "laravel-vite"));

    let merged_2 = client
        .presets_list(Some("cloud"), false)
        .await
        .expect("presets 2");
    assert_eq!(merged_1.len(), merged_2.len());
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    // 6. Verify state.json atomic persistence across reload
    let reloaded = DaemonStateStore::load(tmp.path().join("daemon/state.json")).expect("reload");
    assert_eq!(reloaded.list_saved_stacks().len(), 2);
    assert_eq!(reloaded.list_local_presets().len(), 1);

    daemon.shutdown().await;
    mock_task.abort();
}

#[test]
fn format_stack_env_exports_sanitizes_malicious_env_key() {
    let cfg = telpora_client::tunnel::config::ProjectConfig::parse_toml(
        r#"
name = "evil-stack"

[tunnels.api]
kind = "http"
target = "3000"
env_key = "FOO=1\nLD_PRELOAD=/tmp/evil.so"
"#,
    )
    .expect("parse stack toml");

    let out = telpora_client::stacks::format_stack_env_exports(
        &cfg,
        &["https://demo.telpora.dev".to_owned()],
    );
    assert_eq!(
        out.lines().count(),
        1,
        "Must never inject newline into .env exports"
    );
    assert!(
        !out.contains("LD_PRELOAD="),
        "Injected assignment must be neutralized"
    );
    assert!(
        out.starts_with("FOO_1_LD_PRELOAD__TMP_EVIL_SO=https://demo.telpora.dev"),
        "Got unexpected sanitized output: {out}"
    );
}
