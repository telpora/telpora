//! Cryptographically verified (SHA-256 + Ed25519) atomic self-updater for the `telpora` CLI binary.

use std::fs;
use std::path::Path;

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Default GitHub releases metadata endpoint (overridable via `TELPORA_UPDATE_URL`).
pub const DEFAULT_RELEASE_API_URL: &str =
    "https://api.github.com/repos/telpora/telpora/releases/latest";

/// Result of checking for a newer `telpora` release.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub asset_name: String,
    pub download_url: Option<String>,
    pub sha256sums_url: Option<String>,
    pub signature_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

/// Returns the expected release asset filename for the current OS and CPU architecture.
#[must_use]
pub fn expected_asset_name() -> String {
    let os = match std::env::consts::OS {
        "macos" => "apple-darwin",
        "linux" => "unknown-linux-gnu",
        "windows" => "pc-windows-msvc",
        other => other,
    };
    let arch = std::env::consts::ARCH;
    let ext = if cfg!(windows) { ".exe" } else { "" };
    format!("telpora-{arch}-{os}{ext}")
}

/// Parses a standard `SHA256SUMS` file (`<hex>  <filename>`) and extracts the expected digest.
#[must_use]
pub fn parse_sha256sums(contents: &str, asset_name: &str) -> Option<String> {
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let digest = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        if file == asset_name && digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(digest.to_ascii_lowercase());
        }
    }
    None
}

/// Verifies `bytes` against an expected 64-char hex SHA-256 digest.
#[must_use]
pub fn verify_sha256_bytes(bytes: &[u8], expected_hex: &str) -> bool {
    let actual = hex::encode(Sha256::digest(bytes));
    actual.eq_ignore_ascii_case(expected_hex.trim())
}

/// Verifies an Ed25519 signature over `message` given hex-encoded signature & 32-byte public key.
#[must_use]
pub fn verify_ed25519_hex(message: &[u8], signature_hex: &str, pubkey_hex: &str) -> bool {
    let Ok(sig_bytes) = hex::decode(signature_hex.trim()) else {
        return false;
    };
    let Ok(key_bytes) = hex::decode(pubkey_hex.trim()) else {
        return false;
    };
    let Ok(sig_arr): Result<[u8; 64], _> = sig_bytes.try_into() else {
        return false;
    };
    let Ok(key_arr): Result<[u8; 32], _> = key_bytes.try_into() else {
        return false;
    };
    let Ok(verifying_key) = VerifyingKey::from_bytes(&key_arr) else {
        return false;
    };
    let signature = Signature::from_bytes(&sig_arr);
    verifying_key.verify(message, &signature).is_ok()
}

/// Compares semantic versions (`v1.2.3` vs `1.2.4`), returning `true` when `candidate > current`.
#[must_use]
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let parse = |v: &str| -> Option<(u64, u64, u64, bool)> {
        let stripped = v.trim().trim_start_matches('v');
        let (core, pre) = match stripped.split_once('-') {
            Some((c, _)) => (c, true),
            None => (stripped, false),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next().unwrap_or("0").parse().ok()?;
        Some((major, minor, patch, pre))
    };

    match (parse(current), parse(candidate)) {
        (Some((c_maj, c_min, c_pat, c_pre)), Some((n_maj, n_min, n_pat, n_pre))) => {
            if (n_maj, n_min, n_pat) != (c_maj, c_min, c_pat) {
                (n_maj, n_min, n_pat) > (c_maj, c_min, c_pat)
            } else {
                // Stable release is newer than pre-release of the same major.minor.patch.
                c_pre && !n_pre
            }
        }
        _ => false,
    }
}

/// Atomically replaces `target_path` with `new_bytes` using temp file + sync + executable mode + rename.
pub fn atomic_replace_binary(target_path: &Path, new_bytes: &[u8]) -> std::io::Result<()> {
    let parent = target_path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "target binary path has no parent directory",
        )
    })?;
    let tmp_path = parent.join(format!(
        ".telpora-update-{}-{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));

    let write_result = (|| -> std::io::Result<()> {
        fs::write(&tmp_path, new_bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o755))?;
        }
        let file = fs::OpenOptions::new().read(true).open(&tmp_path)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, target_path)?;
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_result
}

/// Queries the release endpoint to check if a newer version is available.
pub async fn check_for_update(current_version: &str) -> Result<UpdateCheckResult, String> {
    let endpoint = std::env::var("TELPORA_UPDATE_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_API_URL.to_owned());

    let client = reqwest::Client::builder()
        .user_agent(format!("telpora/{current_version}"))
        .build()
        .map_err(|e| format!("failed building update HTTP client: {e}"))?;

    let resp = client
        .get(&endpoint)
        .send()
        .await
        .map_err(|e| format!("failed querying release metadata: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "release check failed with HTTP {}",
            resp.status().as_u16()
        ));
    }

    let release: GithubRelease = resp
        .json()
        .await
        .map_err(|e| format!("invalid release JSON: {e}"))?;
    let latest = release.tag_name.trim_start_matches('v').to_owned();
    let asset_name = expected_asset_name();

    let download_url = release
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .map(|a| a.browser_download_url.clone());
    let sha256sums_url = release
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS")
        .map(|a| a.browser_download_url.clone());
    let signature_url = release
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS.sig")
        .map(|a| a.browser_download_url.clone());

    Ok(UpdateCheckResult {
        current_version: current_version.to_owned(),
        update_available: is_newer_version(current_version, &latest),
        latest_version: latest,
        asset_name,
        download_url,
        sha256sums_url,
        signature_url,
    })
}

/// Downloads, verifies SHA-256 (and optional Ed25519 signature when `pubkey_hex` is supplied),
/// and atomically replaces the current executable.
pub async fn apply_update(
    check: &UpdateCheckResult,
    pubkey_hex: Option<&str>,
) -> Result<String, String> {
    if !check.update_available {
        return Ok(format!(
            "Already on the latest version ({})",
            check.current_version
        ));
    }
    let download_url = check
        .download_url
        .as_deref()
        .ok_or_else(|| format!("no release asset found for {}", check.asset_name))?;
    let sums_url = check
        .sha256sums_url
        .as_deref()
        .ok_or_else(|| "release is missing SHA256SUMS verification file".to_owned())?;

    let client = reqwest::Client::builder()
        .user_agent(format!("telpora/{}", check.current_version))
        .build()
        .map_err(|e| e.to_string())?;

    let sums_text = client
        .get(sums_url)
        .send()
        .await
        .map_err(|e| format!("failed downloading SHA256SUMS: {e}"))?
        .error_for_status()
        .map_err(|e| format!("SHA256SUMS HTTP error: {e}"))?
        .text()
        .await
        .map_err(|e| e.to_string())?;

    if let Some(pubkey) = pubkey_hex.filter(|s| !s.trim().is_empty()) {
        let sig_url = check
            .signature_url
            .as_deref()
            .ok_or_else(|| "release is missing SHA256SUMS.sig Ed25519 signature".to_owned())?;
        let sig_hex = client
            .get(sig_url)
            .send()
            .await
            .map_err(|e| format!("failed downloading SHA256SUMS.sig: {e}"))?
            .error_for_status()
            .map_err(|e| format!("SHA256SUMS.sig HTTP error: {e}"))?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        if !verify_ed25519_hex(sums_text.as_bytes(), &sig_hex, pubkey) {
            return Err("Ed25519 signature verification failed for SHA256SUMS".to_owned());
        }
    }

    let expected_sha = parse_sha256sums(&sums_text, &check.asset_name).ok_or_else(|| {
        format!(
            "SHA256SUMS did not contain a digest for {}",
            check.asset_name
        )
    })?;

    let binary_bytes = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| format!("failed downloading release binary: {e}"))?
        .error_for_status()
        .map_err(|e| format!("release binary HTTP error: {e}"))?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;

    if !verify_sha256_bytes(&binary_bytes, &expected_sha) {
        return Err("SHA-256 verification failed for downloaded binary".to_owned());
    }

    let exe = std::env::current_exe().map_err(|e| format!("cannot locate current exe: {e}"))?;
    atomic_replace_binary(&exe, &binary_bytes)
        .map_err(|e| format!("failed replacing binary {}: {e}", exe.display()))?;

    Ok(format!(
        "Updated telpora {} -> {}",
        check.current_version, check.latest_version
    ))
}
