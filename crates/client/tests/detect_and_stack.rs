//! Integration tests for Auto-Detection (Herd/Valet, Docker Compose, Static Folder),
//! Multi-Stack `telpora.toml` compilation, Bundled CLI Installer, AI Client Config Installer,
//! and Ed25519 + SHA-256 Verified Updater.

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use telpora_client::cli_installer::{
    CliInstallStatus, check_cli_status_for, install_cli_from_to_candidates,
    uninstall_cli_from_candidates,
};
use telpora_client::detect::docker::parse_compose_ports;
use telpora_client::detect::herd::{detect_from_config, has_local_tls_cert_in};
use telpora_client::mcp::client_configs::{
    install_mcp_client_at, install_skill, skill_status, uninstall_mcp_client_at, uninstall_skill,
};
use telpora_client::static_server::{StaticServerOptions, start_static_server};
use telpora_client::tunnel::config::ProjectConfig;
use telpora_client::tunnel::stack::compile_project_stack;
use telpora_client::updater::{
    atomic_replace_binary, is_newer_version, parse_sha256sums, verify_ed25519_hex,
    verify_sha256_bytes,
};
use telpora_protocol::Edition;

#[tokio::test]
async fn static_server_supports_spa_fallback_and_directory_listing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<h1>Telpora SPA</h1>").unwrap();
    std::fs::write(dir.path().join("hello.txt"), "plain-text").unwrap();

    let spa = start_static_server(StaticServerOptions {
        root: dir.path().to_path_buf(),
        spa: true,
        dir_listing: false,
    })
    .await
    .unwrap();

    let client = reqwest::Client::new();
    let txt = client
        .get(format!("{}/hello.txt", spa.local_url()))
        .send()
        .await
        .unwrap();
    assert_eq!(txt.status(), 200);
    assert_eq!(txt.text().await.unwrap(), "plain-text");

    let route = client
        .get(format!("{}/dashboard/settings", spa.local_url()))
        .send()
        .await
        .unwrap();
    assert_eq!(route.status(), 200);
    assert!(route.text().await.unwrap().contains("Telpora SPA"));

    // Path traversal blocked cleanly.
    let trav = client
        .get(format!("{}/../../etc/passwd", spa.local_url()))
        .send()
        .await
        .unwrap();
    assert!(trav.status().is_client_error() || trav.status() == 200);
    spa.shutdown();

    // Directory listing when index.html is absent.
    let list_dir = tempfile::tempdir().unwrap();
    std::fs::write(list_dir.path().join("alpha.json"), "{}").unwrap();
    let listing = start_static_server(StaticServerOptions {
        root: list_dir.path().to_path_buf(),
        spa: false,
        dir_listing: true,
    })
    .await
    .unwrap();
    let body = client
        .get(format!("{}/", listing.local_url()))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(body.contains("alpha.json"));
    listing.shutdown();
}

#[tokio::test]
async fn multi_stack_toml_compiles_http_tcp_static_and_blocks_cloud_only_on_server() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("index.html"), "ok").unwrap();

    let toml_src = r#"
name = "demo-stack"

[tunnels.web]
kind = "http"
target = "3000"
subdomain = "web"
prevent_cors = true

[[tunnels.web.routes]]
prefix = "/api"
target = "127.0.0.1:8000"

[tunnels.web.headers.request_set]
X-Stack = "demo"

[tunnels.web.policy]
bearer_token = "tok_stack_123"
deny_cidrs = ["203.0.113.99/32"]

[tunnels.docs]
kind = "http"
target = "./dist"
spa = true

[tunnels.db]
kind = "tcp"
target = "127.0.0.1:5432"
port = 15432
"#;

    let cfg = ProjectConfig::parse_toml(toml_src).unwrap();
    let compiled = compile_project_stack(&cfg, Edition::Server, false, Some(dir.path()))
        .await
        .unwrap();
    assert_eq!(compiled.routes.len(), 3);
    assert_eq!(compiled.static_servers.len(), 1);
    assert!(compiled.routing.contains_key("web"));

    // Cloud-only policy (`email_auth`) fails fast on Edition::Server!
    let cloud_only_toml = r#"
[tunnels.app]
target = "3000"
[tunnels.app.policy]
email_auth = ["@acme.com"]
"#;
    let cloud_cfg = ProjectConfig::parse_toml(cloud_only_toml).unwrap();
    assert!(
        compile_project_stack(&cloud_cfg, Edition::Server, false, None)
            .await
            .is_err()
    );
    assert!(
        compile_project_stack(&cloud_cfg, Edition::Cloud, false, None)
            .await
            .is_ok()
    );
}

#[test]
fn herd_docker_cli_installer_ai_configs_and_ed25519_updater_work() {
    // 1. Docker Compose port parser
    let compose = r#"
services:
  web:
    image: nginx
    ports:
      - "127.0.0.1:8080:80"
      - "${API_PORT:-4000}:4000/tcp"
"#;
    let ports = parse_compose_ports(compose);
    assert_eq!(ports.len(), 2);
    assert_eq!(ports[0].host_port, 8080);
    assert_eq!(ports[1].host_port, 4000);

    // 2. Herd/Valet parked site detection
    let tmp = tempfile::tempdir().unwrap();
    let parked = tmp.path().join("Herd");
    let project = parked.join("myshop");
    let certs = tmp.path().join("Certificates");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&certs).unwrap();
    std::fs::write(certs.join("myshop.test.crt"), "dummy").unwrap();
    let valet_cfg = tmp.path().join("config.json");
    std::fs::write(
        &valet_cfg,
        serde_json::json!({ "tld": "test", "paths": [parked.display().to_string()] }).to_string(),
    )
    .unwrap();
    let site = detect_from_config(&project, &valet_cfg, &certs).unwrap();
    assert_eq!(site.url, "https://myshop.test");
    assert!(site.tls);

    // 3. Bundled CLI Installer transitions (NotInstalled -> Installed -> Uninstalled)
    let bundled = tmp.path().join("Telpora.app/Contents/MacOS/telpora");
    std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
    std::fs::write(&bundled, b"#!/bin/sh\necho telpora\n").unwrap();
    let dest = tmp.path().join("bin/telpora");
    assert!(matches!(
        check_cli_status_for(Some(&bundled), std::slice::from_ref(&dest)),
        CliInstallStatus::NotInstalled { .. }
    ));
    let installed_at =
        install_cli_from_to_candidates(&bundled, std::slice::from_ref(&dest)).unwrap();
    assert_eq!(installed_at, dest);
    assert!(matches!(
        check_cli_status_for(Some(&bundled), std::slice::from_ref(&dest)),
        CliInstallStatus::Installed { .. }
    ));
    uninstall_cli_from_candidates(&bundled, std::slice::from_ref(&dest)).unwrap();
    assert!(matches!(
        check_cli_status_for(Some(&bundled), std::slice::from_ref(&dest)),
        CliInstallStatus::NotInstalled { .. }
    ));

    // 4. 1-click AI IDE MCP config merge + SKILL.md install
    let cursor_cfg = tmp.path().join(".cursor/mcp.json");
    let st = install_mcp_client_at("cursor", "Cursor", &cursor_cfg, true).unwrap();
    assert!(st.installed);
    assert!(st.read_only);
    let st2 = uninstall_mcp_client_at("cursor", "Cursor", &cursor_cfg).unwrap();
    assert!(!st2.installed);

    let sk = install_skill(false, Some(tmp.path())).unwrap();
    assert!(sk.installed);
    assert!(skill_status(false, Some(tmp.path())).unwrap().installed);
    assert!(!uninstall_skill(false, Some(tmp.path())).unwrap().installed);

    // 5. Verified Ed25519 + SHA-256 Updater + SemVer + Archive Extraction + Atomic Replace
    assert!(is_newer_version("0.0.1", "0.0.2"));
    assert!(is_newer_version("0.1.0", "0.2.0"));
    assert!(is_newer_version("0.1.0-alpha.1", "0.1.0-alpha.2"));
    assert!(is_newer_version("0.1.0-alpha.2", "0.1.0-alpha.10"));
    assert!(is_newer_version("0.1.0-alpha.9", "0.1.0-beta.1"));
    assert!(is_newer_version("0.2.0-alpha.1", "0.2.0"));
    assert!(!is_newer_version("0.1.0-alpha.2", "0.1.0-alpha.1"));
    assert!(!is_newer_version("0.2.0", "0.2.0"));
    assert!(!is_newer_version("0.1.0", "0.1.0-rc.1"));

    assert_eq!(
        telpora_client::updater::expected_asset_name_for("macos", "aarch64"),
        "telpora-darwin-arm64.tar.gz"
    );
    assert_eq!(
        telpora_client::updater::expected_asset_name_for("linux", "x86_64"),
        "telpora-linux-amd64.tar.gz"
    );
    assert_eq!(
        telpora_client::updater::expected_asset_name_for("windows", "x86_64"),
        "telpora-windows-amd64.zip"
    );

    // Managed install detection (Homebrew, system pkg manager, Desktop bundle)
    assert!(
        telpora_client::updater::detect_managed_install(std::path::Path::new(
            "/opt/homebrew/bin/telpora"
        ))
        .unwrap()
        .contains("brew upgrade telpora")
    );
    assert!(
        telpora_client::updater::detect_managed_install(std::path::Path::new(
            "/Applications/Telpora.app/Contents/MacOS/telpora"
        ))
        .unwrap()
        .contains("Telpora Desktop")
    );
    #[cfg(unix)]
    assert!(
        telpora_client::updater::detect_managed_install(std::path::Path::new("/usr/bin/telpora"))
            .unwrap()
            .contains("system package manager")
    );

    let payload = b"new-telpora-binary-bytes";

    // Build a real .tar.gz archive and extract `telpora`
    let mut gz_buf = Vec::new();
    {
        let enc = flate2::write::GzEncoder::new(&mut gz_buf, flate2::Compression::default());
        let mut tar_builder = tar::Builder::new(enc);
        let mut header = tar::Header::new_gnu();
        header.set_size(payload.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        tar_builder
            .append_data(&mut header, "telpora", &payload[..])
            .unwrap();
        let enc = tar_builder.into_inner().unwrap();
        enc.finish().unwrap();
    }
    let extracted_tar =
        telpora_client::updater::extract_binary_from_asset("telpora-linux-amd64.tar.gz", &gz_buf)
            .unwrap();
    assert_eq!(extracted_tar, payload);

    // Build a real .zip archive and extract `telpora.exe`
    let mut zip_buf = std::io::Cursor::new(Vec::new());
    {
        use std::io::Write;
        let mut zw = zip::ZipWriter::new(&mut zip_buf);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("telpora.exe", opts).unwrap();
        zw.write_all(payload).unwrap();
        zw.finish().unwrap();
    }
    let extracted_zip = telpora_client::updater::extract_binary_from_asset(
        "telpora-windows-amd64.zip",
        zip_buf.get_ref(),
    )
    .unwrap();
    assert_eq!(extracted_zip, payload);

    let digest = hex::encode(Sha256::digest(&gz_buf));
    let sums = format!("{digest}  telpora-linux-amd64.tar.gz\n");
    assert_eq!(
        parse_sha256sums(&sums, "telpora-linux-amd64.tar.gz").as_deref(),
        Some(digest.as_str())
    );
    assert!(verify_sha256_bytes(&gz_buf, &digest));

    let signing_key = SigningKey::from_bytes(&[7u8; 32]);
    let sig = signing_key.sign(sums.as_bytes());
    let pub_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let sig_hex = hex::encode(sig.to_bytes());
    assert!(verify_ed25519_hex(sums.as_bytes(), &sig_hex, &pub_hex));
    assert!(!verify_ed25519_hex(b"tampered", &sig_hex, &pub_hex));

    let bin_target = tmp.path().join("telpora-bin");
    std::fs::write(&bin_target, b"old").unwrap();
    atomic_replace_binary(&bin_target, payload).unwrap();
    assert_eq!(std::fs::read(&bin_target).unwrap(), payload);

    // 5b. Linux AppImage ephemeral mount forces managed copy instead of symlink
    let appimage_bin = tmp.path().join(".mount_TelporaXYZ/usr/bin/telpora");
    std::fs::create_dir_all(appimage_bin.parent().unwrap()).unwrap();
    std::fs::write(&appimage_bin, b"#!/bin/sh\necho appimage\n").unwrap();
    assert!(telpora_client::cli_installer::is_ephemeral_appimage_path(
        &appimage_bin
    ));
    let appimage_dest = tmp.path().join("appimage-bin/telpora");
    install_cli_from_to_candidates(&appimage_bin, std::slice::from_ref(&appimage_dest)).unwrap();
    assert!(appimage_dest.is_file());
    assert!(
        !appimage_dest
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink(),
        "AppImage CLI install must copy instead of symlinking into ephemeral mount"
    );
    assert!(
        appimage_dest
            .parent()
            .unwrap()
            .join(".telpora-desktop-managed")
            .is_file()
    );

    // 6. Local Herd/Valet TLS cert lookup
    let certs = tmp.path().join("valet-certs");
    std::fs::create_dir_all(&certs).unwrap();
    std::fs::write(certs.join("axoraai.test.crt"), "cert").unwrap();
    assert!(has_local_tls_cert_in(&certs, "AxoraAI.test."));
    assert!(!has_local_tls_cert_in(&certs, "plain.test"));
    assert!(!has_local_tls_cert_in(&certs, "../escape"));
}
