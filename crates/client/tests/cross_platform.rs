//! Regression tests for cross-platform path handling, dual-stack IPv6/IPv4
//! targets, static server traversal/symlink safety, OAuth bundle expiry,
//! managed CLI install detection, and MCP replay SSRF guardrails.

use std::path::PathBuf;

use serde_json::json;
use telpora_client::cli_installer::{
    CliInstallStatus, check_cli_status_for, install_cli_from_to_candidates,
    uninstall_cli_from_candidates,
};
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::server::{DaemonServerHandle, DaemonStartOptions};
use telpora_client::keychain::StoredSecretBundle;
use telpora_client::mcp::tools::call_tool;
use telpora_client::static_server::{StaticServerOptions, start_static_server};
use telpora_client::tunnel::forwarder::LocalTarget;
use telpora_client::tunnel::manager::profile_host_domain;
use telpora_client::{clean_path_str, looks_like_filesystem_path, normalize_path_for_cmp};

#[test]
fn filesystem_paths_and_unc_prefixes_are_handled_cross_platform() {
    #[cfg(windows)]
    {
        assert_eq!(clean_path_str(r"\\?\C:\Users\dev\app"), r"C:\Users\dev\app");
        assert_eq!(
            clean_path_str(r"\\?\UNC\server\share\dir"),
            r"\\server\share\dir"
        );
        assert_eq!(clean_path_str("\\\\?\\C:\\2026\\dist"), r"C:\2026\dist");
        assert_eq!(
            normalize_path_for_cmp(&PathBuf::from(r"\\?\C:\2026\Dist")),
            "c:\\2026\\dist"
        );
    }
    #[cfg(not(windows))]
    {
        assert_eq!(clean_path_str("/tmp/demo"), "/tmp/demo");
        assert_eq!(
            normalize_path_for_cmp(&PathBuf::from("/tmp/demo/")),
            "/tmp/demo"
        );
    }

    assert!(looks_like_filesystem_path(r"C:\2026\dist"));
    assert!(looks_like_filesystem_path("D:/projects/web"));
    assert!(looks_like_filesystem_path("./dist"));
    assert!(looks_like_filesystem_path("~/Sites/demo"));
    assert!(looks_like_filesystem_path(r"\\fileserver\public"));
    assert!(!looks_like_filesystem_path("3000"));
    assert!(!looks_like_filesystem_path("127.0.0.1:8080"));
    assert!(!looks_like_filesystem_path("[::1]:5173"));
}

#[test]
fn local_target_supports_dual_stack_and_ipv6_brackets_and_rejects_windows_paths() {
    let bare = LocalTarget::parse("5173", false).expect("bare port should parse");
    assert_eq!(bare.scheme, "http");
    assert_eq!(bare.host, "localhost");
    assert_eq!(bare.port, 5173);
    assert_eq!(bare.base_url(), "http://localhost:5173");

    let v6 = LocalTarget::parse("[::1]:5173", false).expect("ipv6 target should parse");
    assert_eq!(v6.connect_addr(), "[::1]:5173");
    assert_eq!(v6.base_url(), "http://[::1]:5173");

    let err = LocalTarget::parse(r"C:\2026\dist", false)
        .expect_err("Windows numeric drive path must not parse as scheme:port");
    assert!(err.contains("filesystem path"));

    assert_eq!(profile_host_domain("https://[::1]:8443/api"), "[::1]");
    assert_eq!(
        profile_host_domain("https://cloud.telpora.com:443"),
        "cloud.telpora.com"
    );
}

#[test]
fn oauth_secret_bundle_tracks_client_id_and_expiration() {
    let bundle = StoredSecretBundle {
        access_token: "tlp_usr_access".to_owned(),
        refresh_token: Some("tlp_rfr_refresh".to_owned()),
        expires_at_unix_ms: Some(1_000_000),
        token_type: "Bearer".to_owned(),
        client_id: Some("desktop_app_client".to_owned()),
    };

    let encoded = serde_json::to_string(&bundle).unwrap();
    let parsed = StoredSecretBundle::parse_stored(&encoded);
    assert_eq!(parsed.client_id.as_deref(), Some("desktop_app_client"));
    assert!(!parsed.is_expired(999_999));
    assert!(parsed.is_expired(1_000_000));
    assert!(parsed.needs_refresh(950_000, 60_000));
    assert!(!parsed.needs_refresh(900_000, 60_000));
}

#[test]
fn cli_installer_respects_standalone_and_homebrew_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let bundled = tmp.path().join("telpora-bundled");
    std::fs::write(&bundled, b"#!/bin/sh\necho bundled\n").unwrap();

    let target = tmp.path().join("bin").join("telpora");
    let installed = install_cli_from_to_candidates(&bundled, std::slice::from_ref(&target))
        .expect("bundled CLI should install");
    assert_eq!(installed, target);

    match check_cli_status_for(Some(&bundled), std::slice::from_ref(&target)) {
        CliInstallStatus::Installed { link_path, .. } => {
            assert_eq!(link_path, target.display().to_string());
        }
        other => panic!("expected Installed status, got {other:?}"),
    }

    let removed = uninstall_cli_from_candidates(&bundled, std::slice::from_ref(&target))
        .expect("uninstall should succeed");
    assert_eq!(removed, Some(target.clone()));
    assert!(!target.exists());

    // Standalone manual binary without marker must be detected as standalone and never removed.
    std::fs::write(&target, b"custom-standalone").unwrap();
    assert_eq!(
        check_cli_status_for(Some(&bundled), std::slice::from_ref(&target)),
        CliInstallStatus::StandaloneDetected {
            existing_path: target.display().to_string(),
        }
    );
    let preserved = uninstall_cli_from_candidates(&bundled, std::slice::from_ref(&target))
        .expect("uninstall must ignore standalone binary");
    assert_eq!(preserved, None);
    assert!(target.exists());

    #[cfg(unix)]
    {
        // Simulated Homebrew relative Cellar symlink must be treated as StandaloneDetected.
        let cellar = tmp
            .path()
            .join("Cellar")
            .join("telpora")
            .join("0.0.2")
            .join("bin");
        std::fs::create_dir_all(&cellar).unwrap();
        let cellar_bin = cellar.join("telpora");
        std::fs::write(&cellar_bin, b"brew-bin").unwrap();

        let brew_link_dir = tmp.path().join("opt").join("homebrew").join("bin");
        std::fs::create_dir_all(&brew_link_dir).unwrap();
        let brew_link = brew_link_dir.join("telpora");
        std::os::unix::fs::symlink(
            std::path::Path::new("../../Cellar/telpora/0.0.2/bin/telpora"),
            &brew_link,
        )
        .unwrap();

        assert_eq!(
            check_cli_status_for(Some(&bundled), std::slice::from_ref(&brew_link)),
            CliInstallStatus::StandaloneDetected {
                existing_path: brew_link.display().to_string(),
            }
        );
    }
}

#[test]
fn cli_installer_creates_tp_alias_conditionally_and_preserves_existing() {
    let tmp = tempfile::tempdir().unwrap();
    let bundled = tmp.path().join("bundled").join("telpora-bin");
    std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
    std::fs::write(&bundled, b"telpora-v1").unwrap();

    let bin_dir = tmp.path().join("bin");
    let target = bin_dir.join("telpora");
    let alias = if cfg!(unix) {
        bin_dir.join("tp")
    } else {
        bin_dir.join("tp.cmd")
    };

    // 1. Fresh install creates `tp` alias alongside `telpora`, and uninstall removes it.
    install_cli_from_to_candidates(&bundled, std::slice::from_ref(&target)).unwrap();
    assert!(alias.symlink_metadata().is_ok());

    uninstall_cli_from_candidates(&bundled, std::slice::from_ref(&target)).unwrap();
    assert!(alias.symlink_metadata().is_err());

    // 2. Existing non-Telpora `tp` must never be overwritten or removed.
    std::fs::write(&alias, b"third-party-tp").unwrap();
    install_cli_from_to_candidates(&bundled, std::slice::from_ref(&target)).unwrap();
    assert_eq!(std::fs::read(&alias).unwrap(), b"third-party-tp");

    uninstall_cli_from_candidates(&bundled, std::slice::from_ref(&target)).unwrap();
    assert_eq!(std::fs::read(&alias).unwrap(), b"third-party-tp");
}

#[tokio::test]
async fn static_server_blocks_encoded_and_backslash_traversal_and_resolves_percent_encoded_names() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("public");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(tmp.path().join("secret.txt"), "top-secret").unwrap();
    std::fs::write(root.join("hello world.txt"), "ok-space").unwrap();

    #[cfg(unix)]
    std::os::unix::fs::symlink(tmp.path().join("secret.txt"), root.join("escape.txt")).unwrap();

    let handle = start_static_server(StaticServerOptions {
        root: root.clone(),
        spa: false,
        dir_listing: true,
    })
    .await
    .expect("static server should start");
    let base = format!("http://{}", handle.addr());
    let client = reqwest::Client::new();

    let ok_resp = client
        .get(format!("{base}/hello%20world.txt"))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_resp.status().as_u16(), 200);
    assert_eq!(ok_resp.text().await.unwrap(), "ok-space");

    for bad_path in [
        "/%2e%2e/secret.txt",
        "/%2e%2e%5csecret.txt",
        "/..\\secret.txt",
        "/missing.txt",
    ] {
        let resp = client
            .get(format!("{base}{bad_path}"))
            .send()
            .await
            .unwrap();
        assert_ne!(
            resp.status().as_u16(),
            200,
            "path '{bad_path}' must not succeed"
        );
    }

    #[cfg(unix)]
    {
        let sym = client
            .get(format!("{base}/escape.txt"))
            .send()
            .await
            .unwrap();
        assert_ne!(sym.status().as_u16(), 200);

        let listing = client.get(format!("{base}/")).send().await.unwrap();
        let html = listing.text().await.unwrap();
        assert!(!html.contains("escape.txt"));
        assert!(html.contains("hello world.txt"));
    }

    handle.shutdown();
}

#[tokio::test]
async fn mcp_replay_tools_enforce_loopback_and_hard_blocked_port_guardrails() {
    let tmp = tempfile::tempdir().unwrap();
    let daemon_dir = tmp.path().join("daemon");
    let daemon = DaemonServerHandle::start(DaemonStartOptions {
        daemon_dir: Some(daemon_dir.clone()),
        profiles_path: Some(tmp.path().join("profiles.toml")),
        credentials_path: Some(tmp.path().join("credentials.toml")),
        allowlist_path: Some(tmp.path().join("mcp-allowlist.toml")),
        custom_decoders_dir: Some(tmp.path().join("decoders")),
        enable_inspector: false,
        inspector_port: 0,
        inspector_spa_router: None,
    })
    .await
    .expect("daemon should start");

    let client = DaemonClient::try_connect_in(&daemon_dir)
        .await
        .unwrap()
        .expect("daemon client should connect");

    // Metadata IP SSRF blocked on traffic_replay_modified
    let ssrf_err = call_tool(
        &client,
        false,
        "traffic_replay_modified",
        &json!({
            "target_base_url": "http://169.254.169.254:80",
            "method": "GET",
            "path": "/latest/meta-data/"
        }),
    )
    .await
    .expect_err("non-loopback MCP replay target must be rejected");
    assert!(
        ssrf_err.contains("forbidden") || ssrf_err.contains("loopback"),
        "unexpected error: {ssrf_err}"
    );

    // Hard-blocked Postgres port (5432) rejected without out-of-band confirmation
    let blocked_port_err = call_tool(
        &client,
        false,
        "traffic_replay_modified",
        &json!({
            "target_base_url": "http://127.0.0.1:5432",
            "method": "GET",
            "path": "/"
        }),
    )
    .await
    .expect_err("hard-blocked port 5432 must be rejected without OOB override");
    assert!(blocked_port_err.contains("hard-blocked") || blocked_port_err.contains("rejected"));

    // Hard-blocked port also checked on traffic_replay `target`
    let replay_blocked = call_tool(
        &client,
        false,
        "traffic_replay",
        &json!({
            "id": "00000000-0000-0000-0000-000000000001",
            "target": "http://[::1]:6379"
        }),
    )
    .await
    .expect_err("hard-blocked Redis port 6379 on [::1] must be rejected");
    assert!(replay_blocked.contains("hard-blocked") || replay_blocked.contains("rejected"));

    daemon.shutdown().await;
}
