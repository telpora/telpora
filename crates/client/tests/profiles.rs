use std::sync::{Arc, Mutex};

use telpora_client::keychain::{
    ENV_TELPORA_MCP_TOKEN, ENV_TELPORA_TOKEN, FileFallback, Keychain, SecretBackend, TokenSlot,
};
use telpora_client::profile::{Profile, ProfileStore};
use telpora_client::{Error, Result};
use telpora_protocol::Edition;
use uuid::Uuid;

#[test]
fn multi_profile_persistence_and_host_binding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles.toml");

    let mut store = ProfileStore::load(&path).unwrap();
    let ws_id = Uuid::new_v4();

    let cloud = Profile::new(
        "cloud-team",
        "HTTPS://Cloud.Telpora.Example:8443/",
        Edition::Cloud,
        Some(ws_id),
        Some("auto".into()),
    )
    .unwrap();
    assert_eq!(cloud.server_url, "https://cloud.telpora.example:8443");
    assert_eq!(
        cloud.websocket_connect_url().unwrap(),
        "wss://cloud.telpora.example:8443/_telpora/connect"
    );

    let selfhosted =
        Profile::new("home", "http://127.0.0.1:8080", Edition::Server, None, None).unwrap();

    store.upsert(cloud.clone()).unwrap();
    store.upsert(selfhosted.clone()).unwrap();
    assert_eq!(store.active_name(), Some("cloud-team"));

    store.set_active("home").unwrap();
    store.save().unwrap();

    let reloaded = ProfileStore::load(&path).unwrap();
    assert_eq!(reloaded.active_name(), Some("home"));
    assert_eq!(reloaded.list().len(), 2);
    assert_eq!(
        reloaded.get("cloud-team").unwrap().workspace_id,
        Some(ws_id)
    );

    // Host binding: matching origin passes (both https and wss).
    assert!(
        cloud
            .validate_target_url("https://cloud.telpora.example:8443/api/v1/whoami")
            .is_ok()
    );
    assert!(
        cloud
            .validate_target_url("wss://cloud.telpora.example:8443/_telpora/connect")
            .is_ok()
    );

    // Host binding: different host, port, or scheme MUST fail.
    assert!(matches!(
        cloud.validate_target_url("https://evil.example:8443/api/v1/whoami"),
        Err(Error::ServerMismatch { .. })
    ));
    assert!(matches!(
        cloud.validate_target_url("https://cloud.telpora.example:9999/api/v1/whoami"),
        Err(Error::ServerMismatch { .. })
    ));
    assert!(matches!(
        cloud.validate_target_url("http://cloud.telpora.example:8443/api/v1/whoami"),
        Err(Error::ServerMismatch { .. })
    ));
}

#[test]
fn keychain_isolates_interactive_and_mcp_slots_and_enforces_0600() {
    let dir = tempfile::tempdir().unwrap();
    let creds_path = dir.path().join("credentials.toml");
    let keychain = Keychain::file_only(&creds_path);

    let cloud = Profile::new(
        "prod",
        "https://api.cloud.example",
        Edition::Cloud,
        Some(Uuid::new_v4()),
        Some("auto".into()),
    )
    .unwrap();

    // Store interactive user token.
    keychain
        .store_token(&cloud, TokenSlot::Interactive, "tlp_usr_secret123")
        .unwrap();

    // Verify 0600 permissions on Unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&creds_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "fallback credentials file must be 0600");
    }

    // MCP slot MUST NOT see the interactive `tlp_usr_` token.
    assert_eq!(
        keychain
            .resolve_token(
                &cloud,
                TokenSlot::Mcp,
                "https://api.cloud.example/api/v1/whoami"
            )
            .unwrap(),
        None
    );

    // Storing `tlp_usr_` into MCP slot on Cloud MUST be rejected.
    assert!(matches!(
        keychain.store_token(&cloud, TokenSlot::Mcp, "tlp_usr_forbidden"),
        Err(Error::TokenPolicy(_))
    ));

    // Storing `tlp_mcp_` into Interactive slot MUST be rejected.
    assert!(matches!(
        keychain.store_token(&cloud, TokenSlot::Interactive, "tlp_mcp_wrongslot"),
        Err(Error::TokenPolicy(_))
    ));

    // Store dedicated `tlp_mcp_` token in MCP slot.
    keychain
        .store_token(&cloud, TokenSlot::Mcp, "tlp_mcp_isolated999")
        .unwrap();

    assert_eq!(
        keychain
            .resolve_token(
                &cloud,
                TokenSlot::Interactive,
                "https://api.cloud.example/api/v1/whoami"
            )
            .unwrap()
            .as_deref(),
        Some("tlp_usr_secret123")
    );
    assert_eq!(
        keychain
            .resolve_token(
                &cloud,
                TokenSlot::Mcp,
                "https://api.cloud.example/api/v1/whoami"
            )
            .unwrap()
            .as_deref(),
        Some("tlp_mcp_isolated999")
    );

    // Refuses to release token for mismatched host URL!
    assert!(matches!(
        keychain.resolve_token(
            &cloud,
            TokenSlot::Interactive,
            "https://attacker.example/api/v1/whoami"
        ),
        Err(Error::ServerMismatch { .. })
    ));
}

#[test]
fn env_var_ci_fallback_and_primary_failure_fallback() {
    struct FailingPrimary(Arc<Mutex<u32>>);
    impl SecretBackend for FailingPrimary {
        fn get(&self, _slot: TokenSlot, _token_ref: &str) -> Result<Option<String>> {
            *self.0.lock().unwrap() += 1;
            Err(Error::Keychain(
                "headless linux: no dbus secret service".into(),
            ))
        }
        fn set(&self, _slot: TokenSlot, _token_ref: &str, _token: &str) -> Result<()> {
            Err(Error::Keychain(
                "headless linux: no dbus secret service".into(),
            ))
        }
        fn delete(&self, _slot: TokenSlot, _token_ref: &str) -> Result<()> {
            Ok(())
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let fallback = FileFallback::new(dir.path().join("credentials.toml"));
    let attempts = Arc::new(Mutex::new(0));
    let kc = Keychain::with_backends(
        Some(Box::new(FailingPrimary(Arc::clone(&attempts)))),
        fallback,
        true,
    );

    let cloud = Profile::new(
        "ci",
        "https://api.cloud.example",
        Edition::Cloud,
        None,
        None,
    )
    .unwrap();

    // When primary & file are empty, TELPORA_TOKEN resolves for Interactive (`tlp_ci_`).
    let tok = kc
        .resolve_token_with_env(&cloud, TokenSlot::Interactive, |k| {
            (k == ENV_TELPORA_TOKEN).then(|| "tlp_ci_pipeline_xyz".into())
        })
        .unwrap();
    assert_eq!(tok.as_deref(), Some("tlp_ci_pipeline_xyz"));
    assert!(*attempts.lock().unwrap() >= 1);

    // TELPORA_TOKEN MUST NEVER leak into TokenSlot::Mcp!
    let mcp_tok = kc
        .resolve_token_with_env(&cloud, TokenSlot::Mcp, |k| {
            (k == ENV_TELPORA_TOKEN).then(|| "tlp_usr_should_not_leak".into())
        })
        .unwrap();
    assert_eq!(mcp_tok, None);

    // Dedicated TELPORA_MCP_TOKEN with `tlp_mcp_` works for headless MCP.
    let mcp_ok = kc
        .resolve_token_with_env(&cloud, TokenSlot::Mcp, |k| {
            (k == ENV_TELPORA_MCP_TOKEN).then(|| "tlp_mcp_headless_ok".into())
        })
        .unwrap();
    assert_eq!(mcp_ok.as_deref(), Some("tlp_mcp_headless_ok"));

    // Storing when primary fails automatically falls back to `0600` file.
    kc.store_token(&cloud, TokenSlot::Interactive, "tlp_usr_fallback_saved")
        .unwrap();
    let loaded = kc
        .resolve_token(&cloud, TokenSlot::Interactive, "https://api.cloud.example")
        .unwrap();
    assert_eq!(loaded.as_deref(), Some("tlp_usr_fallback_saved"));
}
