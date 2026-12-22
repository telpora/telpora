use clap::Parser;
use telpora_cli::cli::{Cli, run_with_cli};
use telpora_cli::embed::inspector_spa_router;
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::server::{DaemonServerHandle, DaemonStartOptions};

#[test]
fn cli_locked_command_tree_parses_all_groups_and_aliases() {
    let valid_invocations: &[&[&str]] = &[
        &[
            "telpora",
            "share",
            "3000",
            "--qr",
            "--copy",
            "--prevent-cors",
            "--save",
            "-d",
        ],
        &[
            "telpora",
            "share",
            "3000",
            "--no-saved",
            "--no-prevent-cors",
        ],
        &["telpora", "share", "./dist", "--no-spa", "--no-dir-listing"],
        &["telpora", "target", "ls", "--kind", "http"],
        &["telpora", "target", "show", "tgt_123"],
        &["telpora", "target", "start", "tgt_123", "-d"],
        &["telpora", "target", "rm", "tgt_123"],
        &[
            "telpora",
            "http",
            "8080",
            "--route",
            "/api=127.0.0.1:4000",
            "--host-header",
            "preserve",
        ],
        &[
            "telpora",
            "share",
            "--basic-auth",
            "u:p",
            "--bearer-token",
            "tok",
            "--allow-ip",
            "127.0.0.1/32",
            "--deny-ip",
            "10.0.0.0/8",
        ],
        &["telpora", "tcp", "5432", "--remote-port", "15432", "-d"],
        &["telpora", "up", "--config", "telpora.toml", "-d"],
        &["telpora", "ls", "--json"],
        &["telpora", "list"],
        &["telpora", "attach"],
        &["telpora", "attach", "tun_123"],
        &["telpora", "open"],
        &["telpora", "open", "tun_123"],
        &["telpora", "url"],
        &["telpora", "url", "tun_123"],
        &["telpora", "replay"],
        &["telpora", "replay", "--last-5xx"],
        &["telpora", "stop", "--all"],
        &["telpora", "stop", "tun_123"],
        &["telpora", "status", "--json"],
        &["telpora", "inspect", "--print-only"],
        &["telpora", "logs", "-n", "25"],
        &[
            "telpora",
            "auth",
            "login",
            "--server",
            "http://127.0.0.1:8080",
            "--token",
            "tlp_srv_abc",
        ],
        &["telpora", "auth", "logout", "--all"],
        &["telpora", "auth", "whoami"],
        &["telpora", "auth", "token", "set", "--stdin", "--mcp"],
        &["telpora", "auth", "token", "show", "--mcp"],
        &["telpora", "profile", "list"],
        &["telpora", "profile", "use", "local"],
        &[
            "telpora",
            "profile",
            "add",
            "local",
            "http://127.0.0.1:8080",
            "--edition",
            "server",
        ],
        &["telpora", "profile", "remove", "local"],
        &["telpora", "profile", "status"],
        &["telpora", "workspace", "list"],
        &["telpora", "workspace", "use", "acme"],
        &["telpora", "stack", "init", "--detect"],
        &["telpora", "stack", "ls"],
        &["telpora", "stack", "preset", "ls"],
        &["telpora", "daemon", "run", "--inspector-port", "4040"],
        &["telpora", "daemon", "start"],
        &["telpora", "daemon", "stop"],
        &["telpora", "daemon", "restart"],
        &["telpora", "daemon", "install"],
        &["telpora", "daemon", "uninstall"],
        &["telpora", "mcp", "--read-only"],
        &["telpora", "mcp", "--http", "127.0.0.1:4041", "--read-only"],
        &["telpora", "mcp", "serve", "--read-only"],
        &[
            "telpora",
            "mcp",
            "expose",
            "--subdomain",
            "agent",
            "--",
            "node",
            "server.js",
        ],
        &[
            "telpora",
            "mcp",
            "allow-port",
            "5432",
            "--reason",
            "local db",
            "--yes",
        ],
        &["telpora", "mcp", "revoke-port", "5432"],
        &["telpora", "mcp", "list-ports"],
        &["telpora", "ai", "status"],
        &["telpora", "ai", "install-mcp", "cursor", "--read-only"],
        &["telpora", "ai", "uninstall-mcp", "cursor"],
        &["telpora", "ai", "install-skill", "--global"],
        &["telpora", "config", "regions"],
        &["telpora", "config", "decoder", "list"],
        &["telpora", "config", "decoder", "validate"],
        &["telpora", "config", "decoder", "reload"],
        &["telpora", "config", "warning", "list"],
        &["telpora", "config", "path"],
        &["telpora", "config", "validate"],
        &[
            "telpora",
            "config",
            "validate",
            "telpora.toml",
            "--kind",
            "preset",
        ],
        &[
            "telpora",
            "config",
            "validate",
            "webhook.toml",
            "--kind",
            "decoder",
        ],
        &["telpora", "completion", "zsh"],
        &["telpora", "update", "--check"],
    ];

    for argv in valid_invocations {
        let parsed = Cli::try_parse_from(*argv);
        assert!(
            parsed.is_ok(),
            "expected CLI args {:?} to parse, got error: {:?}",
            argv,
            parsed.err()
        );
    }

    // Security invariant (D19 #5): `--include-secrets` must NEVER exist on `telpora mcp`.
    let forbidden = Cli::try_parse_from(["telpora", "mcp", "--include-secrets"]);
    assert!(
        forbidden.is_err(),
        "`telpora mcp --include-secrets` must be rejected"
    );

    // D33 canonical tree invariants: removed duplicates/legacy top-level commands must be rejected.
    for removed in [
        &["telpora", "login"][..],
        &["telpora", "daemon", "status"][..],
        &["telpora", "mcp-expose", "--", "node"][..],
        &["telpora", "share-tcp", "5432"][..],
    ] {
        assert!(
            Cli::try_parse_from(removed).is_err(),
            "removed command {:?} must be rejected",
            removed
        );
    }
}

#[tokio::test]
async fn cli_commands_drive_live_daemon_profiles_policy_inspector_and_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().to_path_buf();

    let handle = DaemonServerHandle::start(DaemonStartOptions {
        daemon_dir: Some(cfg.clone()),
        profiles_path: Some(cfg.join("profiles.toml")),
        credentials_path: Some(cfg.join("credentials.toml")),
        allowlist_path: Some(cfg.join("mcp-allowlist.toml")),
        custom_decoders_dir: Some(cfg.join("decoders")),
        enable_inspector: true,
        inspector_port: 0,
        inspector_spa_router: Some(inspector_spa_router()),
    })
    .await
    .unwrap();

    // Verify embedded Inspector SPA is served by telporad on its inspector_url
    let insp_url = handle.metadata.inspector_url.clone().unwrap();
    let html = reqwest::get(&insp_url).await.unwrap().text().await.unwrap();
    assert!(html.contains("<!doctype html>") || html.contains("<!DOCTYPE html>"));

    let cfg_str = cfg.display().to_string();

    // Profile add via CLI -> routed through running daemon
    let cli = Cli::try_parse_from([
        "telpora",
        "--config-dir",
        &cfg_str,
        "profile",
        "add",
        "local",
        "http://127.0.0.1:8080",
        "--edition",
        "server",
    ])
    .unwrap();
    run_with_cli(cli).await.unwrap();

    let daemon = DaemonClient::try_connect_in(&cfg).await.unwrap().unwrap();
    let profiles = daemon.profiles_list().await.unwrap();
    assert!(profiles.iter().any(|p| p.name == "local"));

    // Security invariant (LOW-8): non-TTY subprocesses MUST NOT grant port overrides via `--yes`.
    let non_tty_out = std::process::Command::new(env!("CARGO_BIN_EXE_telpora"))
        .args([
            "--config-dir",
            &cfg_str,
            "mcp",
            "allow-port",
            "5432",
            "--reason",
            "integration test",
            "--yes",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("spawn telpora binary");
    assert!(
        !non_tty_out.status.success(),
        "non-TTY allow-port --yes must be rejected"
    );
    let non_tty_stderr = String::from_utf8_lossy(&non_tty_out.stderr);
    assert!(
        non_tty_stderr.contains("interactive terminal"),
        "unexpected stderr: {non_tty_stderr}"
    );

    // Out-of-band human confirmation via live daemon IPC succeeds and CLI revoke removes it.
    daemon
        .mcp_policy_confirm(&telpora_client::daemon::protocol::ConfirmMcpPortRequest {
            port: 5432,
            reason: "integration test".to_owned(),
            confirmation_phrase: "ALLOW PORT 5432".to_owned(),
        })
        .await
        .unwrap();

    let policy = daemon.mcp_policy_get().await.unwrap();
    assert!(policy.overrides.iter().any(|o| o.port == 5432));

    let revoke = Cli::try_parse_from([
        "telpora",
        "--config-dir",
        &cfg_str,
        "mcp",
        "revoke-port",
        "5432",
    ])
    .unwrap();
    run_with_cli(revoke).await.unwrap();

    let policy_after = daemon.mcp_policy_get().await.unwrap();
    assert!(policy_after.overrides.is_empty());

    // Decoders list via CLI (`telpora config decoder list`)
    let decoders = Cli::try_parse_from([
        "telpora",
        "--config-dir",
        &cfg_str,
        "config",
        "decoder",
        "list",
    ])
    .unwrap();
    run_with_cli(decoders).await.unwrap();

    // Daemon stop via CLI triggers graceful shutdown
    let stop =
        Cli::try_parse_from(["telpora", "--config-dir", &cfg_str, "daemon", "stop"]).unwrap();
    run_with_cli(stop).await.unwrap();

    handle.shutdown().await;
}

#[tokio::test]
async fn cli_config_validate_exits_0_on_warnings_and_1_on_errors() {
    let dir = tempfile::tempdir().unwrap();
    let warn_file = dir.path().join("warn.toml");
    std::fs::write(
        &warn_file,
        "future_field = \"ok\"\n[tunnels.web]\ntarget = \"3000\"\n",
    )
    .unwrap();

    // Warnings-only must succeed (exit 0)
    let cli_warn = Cli::try_parse_from([
        "telpora",
        "config",
        "validate",
        warn_file.to_str().unwrap(),
        "--kind",
        "stack",
    ])
    .unwrap();
    assert!(run_with_cli(cli_warn).await.is_ok());

    // Policy unknown key must fail (exit 1)
    let err_file = dir.path().join("err.toml");
    std::fs::write(
        &err_file,
        "[tunnels.web]\ntarget = \"3000\"\n[tunnels.web.policy]\nallow_cidr = [\"10.0.0.0/8\"]\n",
    )
    .unwrap();
    let cli_err = Cli::try_parse_from([
        "telpora",
        "config",
        "validate",
        err_file.to_str().unwrap(),
        "--kind",
        "stack",
    ])
    .unwrap();
    assert!(run_with_cli(cli_err).await.is_err());

    // Preset with plaintext secret must fail
    let preset_file = dir.path().join("preset.toml");
    std::fs::write(
        &preset_file,
        "[tunnels.api]\ntarget = \"3000\"\n[tunnels.api.policy]\nbearer_token = \"raw_secret\"\n",
    )
    .unwrap();
    let cli_preset = Cli::try_parse_from([
        "telpora",
        "config",
        "validate",
        preset_file.to_str().unwrap(),
        "--kind",
        "preset",
    ])
    .unwrap();
    assert!(run_with_cli(cli_preset).await.is_err());
}
