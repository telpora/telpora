use std::path::Path;

use telpora_client::Error;
use telpora_client::mcp::{
    HARD_BLOCKED_PORTS, McpPortPolicy, PortAllowlistEntry, enforce_mcp_privilege_ceiling,
    is_hard_blocked_port, validate_mcp_target,
};
use telpora_protocol::Edition;

#[test]
fn mcp_target_strictly_allows_localhost_only_and_blocks_lan_metadata_and_public() {
    // Allowed targets
    let a = validate_mcp_target("127.0.0.1:3000").unwrap();
    assert_eq!(a.port(), 3000);
    let b = validate_mcp_target("localhost:5173").unwrap();
    assert_eq!(b.port(), 5173);
    let c = validate_mcp_target("LOCALHOST:8080").unwrap();
    assert_eq!(c.port(), 8080);

    // Forbidden targets: LAN/RFC1918, cloud metadata, wildcard, public IPs, external domains, IPv6
    let forbidden = [
        "10.0.0.1:80",
        "172.16.0.5:8080",
        "192.168.1.10:3000",
        "169.254.169.254:80",
        "0.0.0.0:3000",
        "8.8.8.8:53",
        "[::1]:3000",
        "internal.corp.local:3000",
        "http://127.0.0.1:3000",
        "127.0.0.1:0",
        "",
    ];
    for target in forbidden {
        assert!(
            matches!(validate_mcp_target(target), Err(Error::McpPolicy(_))),
            "expected MCP target '{target}' to be rejected"
        );
    }
}

#[test]
fn mcp_hard_blocked_ports_and_non_self_service_allowlist() {
    let dir = tempfile::tempdir().unwrap();
    let allowlist_path = dir.path().join("mcp-allowlist.toml");
    let secret = b"out-of-band-keychain-secret-32b!";

    // Project telpora.toml is NEVER allowed to grant MCP port overrides.
    assert!(matches!(
        McpPortPolicy::reject_project_config(Path::new("/repo/telpora.toml")),
        Err(Error::McpPolicy(_))
    ));
    assert!(McpPortPolicy::reject_project_config(&allowlist_path).is_ok());

    let policy = McpPortPolicy::load(&allowlist_path).unwrap();

    // Every sensitive port in HARD_BLOCKED_PORTS is rejected by default.
    for &port in HARD_BLOCKED_PORTS {
        assert!(is_hard_blocked_port(port));
        assert!(
            matches!(
                policy.validate_target_and_port(&format!("127.0.0.1:{port}"), secret),
                Err(Error::McpPolicy(_))
            ),
            "port {port} must be hard-blocked by default"
        );
    }

    // Normal dev port passes.
    assert!(
        policy
            .validate_target_and_port("127.0.0.1:3000", secret)
            .is_ok()
    );

    // An AI agent editing the allowlist file on disk with a forged digest MUST NOT unlock port 5432!
    std::fs::write(
        &allowlist_path,
        r#"
[overrides.5432]
port = 5432
reason = "agent tried to self-approve postgres"
confirmed_by = "agent"
confirmed_at_unix = 1700000000
confirmation_digest = "0000000000000000000000000000000000000000000000000000000000000000"
"#,
    )
    .unwrap();
    let tampered = McpPortPolicy::load(&allowlist_path).unwrap();
    assert!(matches!(
        tampered.validate_target_and_port("127.0.0.1:5432", secret),
        Err(Error::McpPolicy(_))
    ));

    // Legitimate out-of-band human confirmation unlocks ONLY port 5432.
    let mut confirmed_policy = McpPortPolicy::load(&allowlist_path).unwrap();
    let entry = PortAllowlistEntry::confirm(
        5432,
        "Local staging DB inspection",
        "alice@example.com",
        1_700_000_123,
        secret,
    );
    confirmed_policy.add_confirmed_override(entry);
    confirmed_policy.save().unwrap();

    let reloaded = McpPortPolicy::load(&allowlist_path).unwrap();
    assert!(
        reloaded
            .validate_target_and_port("127.0.0.1:5432", secret)
            .is_ok()
    );
    // Other hard-blocked ports remain blocked!
    assert!(
        reloaded
            .validate_target_and_port("127.0.0.1:22", secret)
            .is_err()
    );
    // Wrong secret rejects even the confirmed entry!
    assert!(
        reloaded
            .validate_target_and_port("127.0.0.1:5432", b"wrong-secret")
            .is_err()
    );
}

#[test]
fn mcp_local_privilege_ceiling_enforced_across_cloud_and_server() {
    let allowed = vec!["tunnel:http".into(), "inspector:read".into()];

    // Cloud requires `tlp_mcp_` strictly.
    assert!(enforce_mcp_privilege_ceiling(Edition::Cloud, "tlp_mcp_valid", &allowed).is_ok());
    assert!(matches!(
        enforce_mcp_privilege_ceiling(Edition::Cloud, "tlp_usr_interactive", &allowed),
        Err(Error::McpPolicy(_))
    ));
    assert!(matches!(
        enforce_mcp_privilege_ceiling(Edition::Cloud, "tlp_ci_pipeline", &allowed),
        Err(Error::McpPolicy(_))
    ));

    // Server accepts `tlp_srv_` and `tlp_mcp_`, rejects `tlp_usr_`.
    assert!(enforce_mcp_privilege_ceiling(Edition::Server, "tlp_srv_owner", &allowed).is_ok());
    assert!(enforce_mcp_privilege_ceiling(Edition::Server, "tlp_mcp_local", &allowed).is_ok());
    assert!(matches!(
        enforce_mcp_privilege_ceiling(Edition::Server, "tlp_usr_wrong", &allowed),
        Err(Error::McpPolicy(_))
    ));

    // Privileged scopes are blocked locally on BOTH Cloud and Server!
    for dangerous in [
        "billing:write",
        "tokens:create",
        "workspace:delete",
        "admin:impersonate",
        "domains:manage",
    ] {
        let req = vec!["tunnel:http".into(), dangerous.into()];
        assert!(
            matches!(
                enforce_mcp_privilege_ceiling(Edition::Cloud, "tlp_mcp_valid", &req),
                Err(Error::McpPolicy(_))
            ),
            "scope '{dangerous}' must be blocked on Cloud"
        );
        assert!(
            matches!(
                enforce_mcp_privilege_ceiling(Edition::Server, "tlp_srv_owner", &req),
                Err(Error::McpPolicy(_))
            ),
            "scope '{dangerous}' must be blocked on Server"
        );
    }
}

#[test]
fn mcp_hardening_blocks_sensitive_static_folders_readonly_mutations_tmp_chmod_and_base64url_tokens()
{
    use telpora_client::daemon::{ensure_private_dir, socket_path_in};
    use telpora_client::mcp::tools::{is_mutating_tool, validate_mcp_static_folder};
    use telpora_client::redact_secrets_for_sentry;

    // 1. RUST-C3: Long socket paths NEVER use `/tmp` directly as parent, and ensure_private_dir refuses `/tmp`.
    let long_dir = std::path::PathBuf::from(format!("/{}", "a".repeat(120)));
    let sock = socket_path_in(&long_dir);
    assert_ne!(sock.parent(), Some(std::path::Path::new("/tmp")));
    assert!(ensure_private_dir(std::path::Path::new("/tmp")).is_err());

    // 2. RUST-C5: MCP tunnel_start_static rejects /etc, $HOME, and dirs with `.env` / `credentials.toml`.
    assert!(validate_mcp_static_folder("/etc").is_err());
    if let Some(home) = dirs::home_dir() {
        assert!(validate_mcp_static_folder(&home.to_string_lossy()).is_err());
    }
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(".env"), "SECRET=1").unwrap();
    assert!(validate_mcp_static_folder(&tmp.path().to_string_lossy()).is_err());

    // 3. RUST-H14: `--read-only` classifies breakpoint_delete and breakpoint_set_global as mutating.
    assert!(is_mutating_tool("breakpoint_delete"));
    assert!(is_mutating_tool("breakpoint_set_global"));

    // 4. RUST-M5: Sentry scrubber strips full Base64URL tokens containing `-`.
    let scrubbed = redact_secrets_for_sentry("Authorization: Bearer tlp_usr_abc-DEF_123-xyz done");
    assert_eq!(scrubbed, "Authorization: Bearer [REDACTED_TOKEN] done");
}

#[test]
fn post_c5_c6_mcp_blocks_home_ancestors_and_internal_inspector_mcp_ports() {
    use telpora_client::mcp::is_hard_blocked_port;
    use telpora_client::mcp::tools::validate_mcp_static_folder;

    // POST-C5: Any ancestor of $HOME (e.g. /Users on macOS, /home on Linux, /private) MUST be rejected.
    if let Some(home) = dirs::home_dir().and_then(|h| std::fs::canonicalize(h).ok())
        && let Some(parent) = home.parent()
    {
        assert!(
            validate_mcp_static_folder(&parent.to_string_lossy()).is_err(),
            "ancestor of $HOME ({}) must be blocked for MCP static folder",
            parent.display()
        );
    }
    if std::path::Path::new("/private").is_dir() {
        assert!(validate_mcp_static_folder("/private").is_err());
    }

    // POST-C6: Telpora's own local Inspector (4040) and MCP HTTP (4041) ports MUST be hard-blocked.
    assert!(is_hard_blocked_port(4040));
    assert!(is_hard_blocked_port(4041));
}
