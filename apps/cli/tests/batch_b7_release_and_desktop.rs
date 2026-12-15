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
        wf.contains("TELPORA_UPDATE_PUBKEY: ${{ secrets.TELPORA_UPDATE_PUBKEY }}"),
        "release.yml must pass TELPORA_UPDATE_PUBKEY when building telpora CLI"
    );
    assert!(
        wf.contains("SHA256SUMS.txt.sig"),
        "release.yml must generate and upload Ed25519 signature SHA256SUMS.txt.sig"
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
