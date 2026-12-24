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
        !sign_py.contains("_ed_mul") && !sign_py.contains("_ed_add"),
        "scripts/release/sign.py must not contain hand-rolled curve math"
    );
    assert!(
        sign_py.contains("pkeyutl") && sign_py.contains("-rawin"),
        "scripts/release/sign.py must sign raw .sig via OpenSSL pkeyutl -rawin"
    );
    assert!(
        sign_py.contains("os.environ.get(\"TELPORA_SIGNING_PRIVATE_KEY\""),
        "scripts/release/sign.py must read private key from environment variable"
    );
}

#[test]
fn sign_py_raw_sig_verifies_with_ed25519_dalek_and_sshsig_with_stock_ssh_keygen() {
    use std::process::Command;

    let root = repo_root();
    let sign_script = root.join("scripts/release/sign.py");
    let tmp = tempfile::tempdir().expect("tempdir");
    let key_path = tmp.path().join("rel_key");
    let wrong_key_path = tmp.path().join("wrong_key");
    let sums_path = tmp.path().join("SHA256SUMS.txt");
    let signers_path = tmp.path().join("allowed_signers");
    let sample =
        b"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  telpora.tar.gz\n";
    std::fs::write(&sums_path, sample).expect("write SHA256SUMS.txt");

    // 1. Fail closed on tag push with missing private key
    let missing_key = Command::new("python3")
        .arg(&sign_script)
        .env_remove("TELPORA_SIGNING_PRIVATE_KEY")
        .env("IS_TAG_PUSH", "true")
        .env("SUMS_PATH", &sums_path)
        .output()
        .expect("run sign.py missing key");
    assert!(
        !missing_key.status.success(),
        "sign.py must fail closed when IS_TAG_PUSH=true and private key is missing"
    );

    // 2. Generate throwaway Ed25519 keypairs via stock ssh-keygen
    let gen_key = Command::new("/usr/bin/ssh-keygen")
        .args([
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "release@telpora.com",
            "-f",
        ])
        .arg(&key_path)
        .status()
        .expect("ssh-keygen");
    assert!(gen_key.success());
    let gen_wrong = Command::new("/usr/bin/ssh-keygen")
        .args([
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "release@telpora.com",
            "-f",
        ])
        .arg(&wrong_key_path)
        .status()
        .expect("ssh-keygen wrong");
    assert!(gen_wrong.success());

    let priv_pem = std::fs::read_to_string(&key_path).expect("read priv");
    let pub_ssh = std::fs::read_to_string(key_path.with_extension("pub")).expect("read pub");
    let wrong_pub_ssh =
        std::fs::read_to_string(wrong_key_path.with_extension("pub")).expect("read wrong pub");

    // 3. Fail closed on mismatched public key
    let mismatch = Command::new("python3")
        .arg(&sign_script)
        .env("TELPORA_SIGNING_PRIVATE_KEY", &priv_pem)
        .env("TELPORA_SIGNING_PUBLIC_KEY", &wrong_pub_ssh)
        .env("IS_TAG_PUSH", "true")
        .env("SUMS_PATH", &sums_path)
        .output()
        .expect("run sign.py mismatch");
    assert!(
        !mismatch.status.success(),
        "sign.py must fail closed on public-key mismatch"
    );

    // 4. Sign SHA256SUMS.txt with matching keypair
    let signed = Command::new("python3")
        .arg(&sign_script)
        .env("TELPORA_SIGNING_PRIVATE_KEY", &priv_pem)
        .env("TELPORA_SIGNING_PUBLIC_KEY", &pub_ssh)
        .env("IS_TAG_PUSH", "true")
        .env("SUMS_PATH", &sums_path)
        .output()
        .expect("run sign.py valid");
    assert!(
        signed.status.success(),
        "sign.py failed: {}",
        String::from_utf8_lossy(&signed.stderr)
    );

    // 5. Independent cross-impl check A: Rust ed25519-dalek verifies OpenSSL raw .sig
    let sig_hex =
        std::fs::read_to_string(tmp.path().join("SHA256SUMS.txt.sig")).expect("read .sig");
    let pub_hex = Command::new("python3")
        .args([
            "-c",
            "import base64, os, struct; b=base64.b64decode(os.environ['P'].split()[1]); k=b[struct.unpack('>I', b[:4])[0]+4:]; l=struct.unpack('>I', k[:4])[0]; print(k[4:4+l].hex())",
        ])
        .env("P", &pub_ssh)
        .output()
        .expect("extract pub hex");
    assert!(pub_hex.status.success());
    let pub_hex_str = String::from_utf8(pub_hex.stdout).expect("utf8");
    assert!(
        telpora_client::updater::verify_ed25519_hex(sample, sig_hex.trim(), pub_hex_str.trim()),
        "raw .sig from OpenSSL must verify independently with Rust ed25519-dalek"
    );

    // 6. Independent cross-impl check B: stock /usr/bin/ssh-keygen verifies .sshsig
    std::fs::write(&signers_path, format!("release@telpora.com {pub_ssh}"))
        .expect("allowed_signers");
    let verify_sshsig = Command::new("/usr/bin/ssh-keygen")
        .args(["-Y", "verify", "-f"])
        .arg(&signers_path)
        .args(["-I", "release@telpora.com", "-n", "telpora-release", "-s"])
        .arg(tmp.path().join("SHA256SUMS.txt.sshsig"))
        .stdin(std::fs::File::open(&sums_path).expect("open sums"))
        .output()
        .expect("stock ssh-keygen verify");
    assert!(
        verify_sshsig.status.success(),
        ".sshsig must verify with stock /usr/bin/ssh-keygen: {}",
        String::from_utf8_lossy(&verify_sshsig.stderr)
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
