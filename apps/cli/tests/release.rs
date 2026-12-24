use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn post_h6_desktop_csp_allows_us_sentry_ingest() {
    let conf = std::fs::read_to_string(repo_root().join("apps/desktop/src-tauri/tauri.conf.json"))
        .expect("read tauri.conf.json");
    assert!(
        conf.contains("https://*.ingest.us.sentry.io"),
        "Desktop CSP connect-src must include https://*.ingest.us.sentry.io"
    );
}

#[test]
fn post_h8_release_workflow_injects_update_pubkey_and_signs_sha256sums() {
    let wf = std::fs::read_to_string(repo_root().join(".github/workflows/release.yml"))
        .expect("read release.yml");
    assert!(
        wf.contains("8d1462d6-447b-435b-bfb0-b52a0158bad7 > TELPORA_SIGNING_PUBLIC_KEY"),
        "release.yml must load TELPORA_SIGNING_PUBLIC_KEY from Bitwarden"
    );
    assert!(
        wf.contains("56c0a66f-fc6e-4cec-96d6-b52a01589979 > TELPORA_SIGNING_PRIVATE_KEY"),
        "release.yml must load TELPORA_SIGNING_PRIVATE_KEY from Bitwarden"
    );
    assert!(
        wf.contains("aa155c0b-54b5-404f-88af-b52a0159252e > CLOUDFLARE_CACHE_PURGE_TOKEN"),
        "release.yml must load CLOUDFLARE_CACHE_PURGE_TOKEN from Bitwarden"
    );
    assert!(
        wf.contains("SHA256SUMS.txt.sig"),
        "release.yml must generate and upload raw hex Ed25519 signature SHA256SUMS.txt.sig"
    );
    assert!(
        wf.contains("SHA256SUMS.txt.sshsig"),
        "release.yml must generate and upload OpenSSH signature SHA256SUMS.txt.sshsig"
    );
    assert!(
        wf.contains("release.json"),
        "release.yml must generate and upload canonical release.json"
    );
    assert!(
        wf.contains("purge-get-cache"),
        "release.yml must purge get.telpora.com cache after publishing"
    );

    let sign_py = std::fs::read_to_string(repo_root().join("scripts/release/sign.py"))
        .expect("read scripts/release/sign.py");
    assert!(
        !sign_py.contains("from cryptography"),
        "scripts/release/sign.py must use Python stdlib only"
    );
    assert!(
        sign_py.contains("os.environ.get(\"TELPORA_SIGNING_PRIVATE_KEY\""),
        "scripts/release/sign.py must read private key from environment variable"
    );
}

#[test]
fn post_h35_desktop_cloud_commands_use_shared_refresh_coordinator() {
    let cloud_rs =
        std::fs::read_to_string(repo_root().join("apps/desktop/src-tauri/src/commands/cloud.rs"))
            .expect("read cloud.rs");
    assert!(
        !cloud_rs.contains("TokenRefreshCoordinator::new()"),
        "Desktop cloud commands must never instantiate a fresh TokenRefreshCoordinator per IPC call"
    );
    assert!(
        cloud_rs.contains(".refresh_coordinator()"),
        "Desktop cloud commands must share AppState::refresh_coordinator()"
    );
}

#[test]
fn post_m28_l1_l12_l13_desktop_cli_inspector_hardening_guards() {
    let stacks_rs =
        std::fs::read_to_string(repo_root().join("apps/desktop/src-tauri/src/commands/stacks.rs"))
            .expect("read stacks.rs");
    assert!(
        stacks_rs.contains("fs::canonicalize") && stacks_rs.contains("resolve_config_dir"),
        "POST-M28: validate_stack_toml_path must canonicalize symlinks and block Telpora config dir"
    );

    let drawer =
        std::fs::read_to_string(repo_root().join("apps/desktop/src/components/tunnel-drawer.tsx"))
            .expect("read tunnel-drawer.tsx");
    assert!(
        !drawer.contains("setSpa(false);"),
        "POST-L1: TunnelDrawer must preserve spa=true default on open"
    );

    let api_ts = std::fs::read_to_string(repo_root().join("apps/inspector/src/api.ts"))
        .expect("read inspector api.ts");
    assert!(
        api_ts.contains("let parsedError"),
        "POST-L12: Inspector readJson must not catch its own parsed.error throw"
    );

    let cli_rs =
        std::fs::read_to_string(repo_root().join("apps/cli/src/cli.rs")).expect("read cli.rs");
    assert!(
        cli_rs.contains("existing_same_server"),
        "POST-L13: cli.rs run_login must only preserve workspace_id/default_region for same server_url"
    );
}
