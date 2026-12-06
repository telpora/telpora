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
