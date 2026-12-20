//! Integration tests for ADR D28: Daemon-Owned Persistent Saved Targets,
//! isolated `TokenSlot::TargetSecrets`, server-side scope verification,
//! MCP origin-spoofing rejection, fail-closed edition checks, and `TargetsChanged` push events.

use std::fs;
use std::time::Duration;

use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::protocol::{
    DaemonEvent, SaveProfileRequest, SaveTargetRequest, StartSavedTargetRequest,
};
use telpora_client::daemon::server::{DaemonServerHandle, DaemonStartOptions};
use telpora_client::keychain::Keychain;
use telpora_client::targets::{SavedTargetPolicy, SecretUpdate, TargetKind, TargetSecretUpdates};
use telpora_client::tunnel::manager::{StartHttpTunnelRequest, TunnelOrigin};
use telpora_protocol::Edition;
use tempfile::TempDir;

async fn start_test_daemon(tmp: &TempDir) -> (DaemonServerHandle, DaemonClient) {
    let dir = tmp.path().join("daemon");
    let opts = DaemonStartOptions {
        daemon_dir: Some(dir.clone()),
        profiles_path: Some(tmp.path().join("profiles.toml")),
        credentials_path: Some(tmp.path().join("credentials.toml")),
        allowlist_path: Some(tmp.path().join("mcp-allowlist.json")),
        custom_decoders_dir: Some(tmp.path().join("decoders")),
        enable_inspector: false,
        inspector_port: 0,
        inspector_spa_router: None,
    };
    let handle = DaemonServerHandle::start(opts)
        .await
        .expect("start test daemon");
    let client = DaemonClient::try_connect_in(&dir)
        .await
        .expect("connect")
        .expect("daemon present");
    (handle, client)
}

#[tokio::test]
async fn saved_targets_crud_secret_isolation_scope_and_events() {
    let tmp = TempDir::new().unwrap();
    let (daemon, client) = start_test_daemon(&tmp).await;

    let ws_alpha = "11111111-1111-4111-8111-111111111111";
    // Create Cloud profile in workspace A
    client
        .profiles_save(&SaveProfileRequest {
            name: "cloud".to_owned(),
            server_url: "https://app.telpora.com".to_owned(),
            edition: Edition::Cloud,
            workspace_id: Some(ws_alpha.to_owned()),
            default_region: None,
        })
        .await
        .unwrap();

    let mut events = client.subscribe_events().await.unwrap();

    // 1. Save an HTTP target with isolated secrets
    let saved = client
        .targets_save(&SaveTargetRequest {
            id: None,
            kind: TargetKind::Http,
            target: "https://APP.TELPORA.TEST:443/".to_owned(),
            source: Some("valet".to_owned()),
            name: Some("console".to_owned()),
            subdomain: Some("telpora-dev".to_owned()),
            domain: None,
            region: Some("us-east".to_owned()),
            remote_port: None,
            host_header: Some("app.telpora.test".to_owned()),
            routes: vec!["/api=http://127.0.0.1:8000".to_owned()],
            request_headers: vec!["X-Env: local".to_owned()],
            response_headers: Vec::new(),
            prevent_cors: true,
            no_vite: false,
            no_inbox_replay: false,
            spa: false,
            dir_listing: false,
            policy: SavedTargetPolicy {
                allow_cidrs: vec!["10.0.0.0/8".to_owned()],
                email_auth: vec!["@telpora.com".to_owned()],
                rate_limit_rpm: Some(120),
                ..Default::default()
            },
            secret_updates: TargetSecretUpdates {
                basic_auth: SecretUpdate::Set("dev:top_secret_pw_123".to_owned()),
                bearer_token: SecretUpdate::Set("tok_secret_abc_456".to_owned()),
                verify_webhook: SecretUpdate::Set("stripe:whsec_secret_789".to_owned()),
            },
        })
        .await
        .unwrap();

    assert_eq!(saved.target_key, "https://app.telpora.test");
    assert_eq!(saved.profile, "cloud");
    assert_eq!(saved.workspace_id.as_deref(), Some(ws_alpha));
    assert!(saved.secrets.has_basic_auth);
    assert_eq!(saved.secrets.basic_auth_username.as_deref(), Some("dev"));
    assert!(saved.secrets.has_bearer_token);
    assert!(saved.secrets.has_verify_webhook);
    assert_eq!(
        saved.secrets.verify_webhook_provider.as_deref(),
        Some("stripe")
    );

    // Confirm TargetsChanged event pushed over /v1/events
    let evt = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("event timeout")
        .expect("event present");
    assert!(matches!(evt, DaemonEvent::TargetsChanged));

    // Confirm ZERO plaintext secrets in state.json or IPC JSON response
    let state_raw = fs::read_to_string(tmp.path().join("daemon/state.json")).unwrap();
    assert!(!state_raw.contains("top_secret_pw_123"));
    assert!(!state_raw.contains("tok_secret_abc_456"));
    assert!(!state_raw.contains("whsec_secret_789"));

    let listed = client.targets_list(None).await.unwrap();
    assert_eq!(listed.len(), 1);
    let listed_json = serde_json::to_string(&listed).unwrap();
    assert!(!listed_json.contains("top_secret_pw_123"));
    assert!(!listed_json.contains("tok_secret_abc_456"));
    assert!(!listed_json.contains("whsec_secret_789"));

    // 2. Keep / Clear secret update semantics
    let updated = client
        .targets_save(&SaveTargetRequest {
            id: Some(saved.id.clone()),
            kind: TargetKind::Http,
            target: "https://app.telpora.test".to_owned(),
            source: Some("valet".to_owned()),
            name: Some("console".to_owned()),
            subdomain: Some("telpora-dev".to_owned()),
            domain: None,
            region: None,
            remote_port: None,
            host_header: None,
            routes: Vec::new(),
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            prevent_cors: false,
            no_vite: false,
            no_inbox_replay: false,
            spa: false,
            dir_listing: false,
            policy: SavedTargetPolicy::default(),
            secret_updates: TargetSecretUpdates {
                basic_auth: SecretUpdate::Keep,
                bearer_token: SecretUpdate::Clear,
                verify_webhook: SecretUpdate::Keep,
            },
        })
        .await
        .unwrap();
    assert_eq!(updated.id, saved.id);
    assert!(!updated.prevent_cors);
    assert!(updated.secrets.has_basic_auth);
    assert!(!updated.secrets.has_bearer_token);
    assert!(updated.secrets.has_verify_webhook);

    // 3. 127.0.0.1 and [::1] remain strictly distinct saved targets
    let v4 = client
        .targets_save(&SaveTargetRequest {
            id: None,
            kind: TargetKind::Http,
            target: "http://localhost:3000".to_owned(),
            source: Some("localhost".to_owned()),
            name: Some("v4".to_owned()),
            subdomain: Some("v4-app".to_owned()),
            domain: None,
            region: None,
            remote_port: None,
            host_header: None,
            routes: Vec::new(),
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            prevent_cors: false,
            no_vite: false,
            no_inbox_replay: false,
            spa: false,
            dir_listing: false,
            policy: SavedTargetPolicy::default(),
            secret_updates: TargetSecretUpdates::default(),
        })
        .await
        .unwrap();
    let v6 = client
        .targets_save(&SaveTargetRequest {
            id: None,
            kind: TargetKind::Http,
            target: "http://[::1]:3000".to_owned(),
            source: Some("localhost".to_owned()),
            name: Some("v6".to_owned()),
            subdomain: Some("v6-app".to_owned()),
            domain: None,
            region: None,
            remote_port: None,
            host_header: None,
            routes: Vec::new(),
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            prevent_cors: false,
            no_vite: false,
            no_inbox_replay: false,
            spa: false,
            dir_listing: false,
            policy: SavedTargetPolicy::default(),
            secret_updates: TargetSecretUpdates::default(),
        })
        .await
        .unwrap();
    assert_eq!(v4.target_key, "http://127.0.0.1:3000");
    assert_eq!(v6.target_key, "http://[::1]:3000");
    assert_ne!(v4.id, v6.id);

    // 4. Server-side scope isolation: switching to a different profile/workspace hides & blocks delete/start
    client
        .profiles_save(&SaveProfileRequest {
            name: "server".to_owned(),
            server_url: "https://tunnel.selfhosted.example".to_owned(),
            edition: Edition::Server,
            workspace_id: None,
            default_region: None,
        })
        .await
        .unwrap();
    client.profiles_select("server").await.unwrap();

    assert!(client.targets_list(None).await.unwrap().is_empty());
    assert!(client.targets_delete(&saved.id).await.is_err());
    assert!(
        client
            .targets_start(&saved.id, &StartSavedTargetRequest::default())
            .await
            .is_err()
    );

    // 5. Switch back to cloud and delete -> removes both state.json entry and credentials.toml secret
    client.profiles_select("cloud").await.unwrap();
    assert!(client.targets_delete(&saved.id).await.unwrap());
    let kc = Keychain::file_only(tmp.path().join("credentials.toml"));
    assert!(kc.get_target_secrets(&saved.id).unwrap().is_empty());

    daemon.shutdown().await;
}

#[tokio::test]
async fn mcp_caller_cannot_spoof_user_origin_or_access_saved_targets() {
    let tmp = TempDir::new().unwrap();
    let (daemon, user_client) = start_test_daemon(&tmp).await;
    let mcp_client = user_client.with_mcp_origin();

    user_client
        .profiles_save(&SaveProfileRequest {
            name: "cloud".to_owned(),
            server_url: "https://app.telpora.com".to_owned(),
            edition: Edition::Cloud,
            workspace_id: Some("22222222-2222-4222-8222-222222222222".to_owned()),
            default_region: None,
        })
        .await
        .unwrap();

    // User saves a target with secret
    let saved = user_client
        .targets_save(&SaveTargetRequest {
            id: None,
            kind: TargetKind::Http,
            target: "http://127.0.0.1:3000".to_owned(),
            source: Some("localhost".to_owned()),
            name: Some("secret-app".to_owned()),
            subdomain: Some("reserved-sub".to_owned()),
            domain: None,
            region: None,
            remote_port: None,
            host_header: None,
            routes: Vec::new(),
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            prevent_cors: true,
            no_vite: false,
            no_inbox_replay: false,
            spa: false,
            dir_listing: false,
            policy: SavedTargetPolicy::default(),
            secret_updates: TargetSecretUpdates {
                bearer_token: SecretUpdate::Set("tok_user_only_secret".to_owned()),
                ..Default::default()
            },
        })
        .await
        .unwrap();

    // 1. MCP client is rejected with 403 on all /v1/targets* endpoints
    assert!(mcp_client.targets_list(None).await.is_err());
    assert!(mcp_client.targets_delete(&saved.id).await.is_err());
    assert!(
        mcp_client
            .targets_start(&saved.id, &StartSavedTargetRequest::default())
            .await
            .is_err()
    );
    assert!(
        mcp_client
            .targets_save(&SaveTargetRequest {
                id: None,
                kind: TargetKind::Http,
                target: "http://127.0.0.1:4000".to_owned(),
                source: None,
                name: None,
                subdomain: None,
                domain: None,
                region: None,
                remote_port: None,
                host_header: None,
                routes: Vec::new(),
                request_headers: Vec::new(),
                response_headers: Vec::new(),
                prevent_cors: false,
                no_vite: false,
                no_inbox_replay: false,
                spa: false,
                dir_listing: false,
                policy: SavedTargetPolicy::default(),
                secret_updates: TargetSecretUpdates::default(),
            })
            .await
            .is_err()
    );

    // 2. MCP client spoofing origin=User + apply_saved=true + save_target=true on /v1/tunnels/http
    // MUST still be forced to TunnelOrigin::Mcp (blocked on custom subdomain & never mutates saved targets)
    let spoof_err = mcp_client
        .tunnels_start_http(&StartHttpTunnelRequest {
            profile: Some("cloud".to_owned()),
            target: "http://127.0.0.1:3000".to_owned(),
            subdomain: Some("hijack".to_owned()),
            origin: TunnelOrigin::User,
            apply_saved: true,
            save_target: true,
            ..StartHttpTunnelRequest::default()
        })
        .await
        .expect_err("MCP spoofed start must fail");
    assert!(
        !spoof_err.is_empty(),
        "MCP spoofed request should be rejected"
    );

    // 3. Verify user's saved target was NOT mutated by the spoofed MCP request
    let after = user_client.targets_list(None).await.unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].subdomain.as_deref(), Some("reserved-sub"));

    // 4. Discovery from MCP never leaks saved_target metadata
    let mcp_svcs = mcp_client.services_discover().await.unwrap();
    assert!(mcp_svcs.iter().all(|s| s.saved_target.is_none()));

    daemon.shutdown().await;
}

#[tokio::test]
async fn server_profile_fails_closed_when_saved_target_has_cloud_only_policy() {
    let tmp = TempDir::new().unwrap();
    let (daemon, client) = start_test_daemon(&tmp).await;

    client
        .profiles_save(&SaveProfileRequest {
            name: "selfhost".to_owned(),
            server_url: "https://tunnel.example.com".to_owned(),
            edition: Edition::Server,
            workspace_id: None,
            default_region: None,
        })
        .await
        .unwrap();

    // Store a dummy server token so resolution reaches the edition capability guard.
    let kc = Keychain::file_only(tmp.path().join("credentials.toml"));
    let pstore =
        telpora_client::profile::ProfileStore::load(tmp.path().join("profiles.toml")).unwrap();
    let prof = pstore.get("selfhost").unwrap();
    kc.store_token(
        prof,
        telpora_client::keychain::TokenSlot::Interactive,
        "tlp_srv_1234567890abcdef1234567890abcdef",
    )
    .unwrap();

    let saved = client
        .targets_save(&SaveTargetRequest {
            id: None,
            kind: TargetKind::Http,
            target: "http://127.0.0.1:3000".to_owned(),
            source: None,
            name: None,
            subdomain: None,
            domain: None,
            region: None,
            remote_port: None,
            host_header: None,
            routes: Vec::new(),
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            prevent_cors: false,
            no_vite: false,
            no_inbox_replay: false,
            spa: false,
            dir_listing: false,
            policy: SavedTargetPolicy {
                email_auth: vec!["@company.com".to_owned()],
                ..Default::default()
            },
            secret_updates: TargetSecretUpdates::default(),
        })
        .await
        .unwrap();

    let err = client
        .targets_start(&saved.id, &StartSavedTargetRequest::default())
        .await
        .expect_err("must fail closed instead of dropping email_auth");
    assert!(
        err.contains("email_auth"),
        "expected fail-closed email_auth error, got: {err}"
    );

    daemon.shutdown().await;
}
