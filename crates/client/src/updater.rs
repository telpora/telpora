//! Cryptographically verified (SHA-256 + Ed25519) atomic self-updater for the `telpora` CLI binary.

use std::cmp::Ordering;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Default edge-cached release metadata endpoint (overridable via `TELPORA_UPDATE_URL`).
pub const DEFAULT_RELEASE_API_URL: &str = "https://get.telpora.com/release.json";

const MANAGED_MARKER_FILE: &str = ".telpora-desktop-managed";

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
struct ReleasePayload {
    tag_name: String,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

/// Returns the expected release archive filename for the current OS and CPU architecture.
#[must_use]
pub fn expected_asset_name() -> String {
    expected_asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Deterministic release archive filename lookup matching `selfhosted/.github/workflows/release.yml`.
#[must_use]
pub fn expected_asset_name_for(os: &str, arch: &str) -> String {
    let norm_os = match os {
        "macos" => "darwin",
        "linux" => "linux",
        "windows" => "windows",
        other => other,
    };
    let norm_arch = match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    let ext = if norm_os == "windows" {
        "zip"
    } else {
        "tar.gz"
    };
    format!("telpora-{norm_os}-{norm_arch}.{ext}")
}

/// Detects whether `exe` is managed by Homebrew, a system package manager, or Telpora Desktop,
/// returning an actionable upgrade hint instead of attempting an unsafe in-place overwrite.
#[must_use]
pub fn detect_managed_install(exe: &Path) -> Option<String> {
    let mut candidates: Vec<PathBuf> = vec![exe.to_path_buf()];
    if let Ok(canon) = exe.canonicalize()
        && canon != exe
    {
        candidates.push(canon);
    }

    for path in &candidates {
        let s = path.to_string_lossy();
        let lower = s.to_ascii_lowercase();

        if s.starts_with("/opt/homebrew/")
            || s.starts_with("/usr/local/Cellar/")
            || s.starts_with("/home/linuxbrew/.linuxbrew/")
            || lower.contains("/homebrew/cellar/")
        {
            return Some(
                "telpora is managed by Homebrew. Upgrade with: brew upgrade telpora".to_owned(),
            );
        }

        let marker_matches = path.parent().is_some_and(|p| {
            let marker = p.join(MANAGED_MARKER_FILE);
            let Ok(raw) = fs::read_to_string(marker) else {
                return false;
            };
            let trimmed = raw.trim();
            if let Some(expected_hex) = trimmed.strip_prefix("sha256:") {
                let Ok(bytes) = fs::read(path) else {
                    return false;
                };
                let actual = hex::encode(Sha256::digest(&bytes));
                return actual.eq_ignore_ascii_case(expected_hex.trim());
            }
            trimmed == "managed-by-telpora-desktop"
        });

        #[cfg(windows)]
        let sibling_desktop = path
            .parent()
            .is_some_and(|p| p.join("Telpora.exe").is_file());
        #[cfg(not(windows))]
        let sibling_desktop = false;

        if lower.contains("telpora.app/") || marker_matches || sibling_desktop {
            return Some(
                "telpora CLI is managed by Telpora Desktop. Update Telpora Desktop via Settings -> General -> Updates."
                    .to_owned(),
            );
        }

        #[cfg(windows)]
        if lower.contains(r"\program files\") || lower.contains(r"\program files (x86)\") {
            return Some(
                "telpora is installed in Program Files. Update via an elevated terminal or reinstall Telpora Desktop."
                    .to_owned(),
            );
        }

        #[cfg(unix)]
        if s.starts_with("/usr/bin/") || s.starts_with("/bin/") {
            return Some(
                "telpora is managed by your system package manager. Upgrade it using apt, dnf, or pacman."
                    .to_owned(),
            );
        }
    }

    None
}

/// Parses a standard `SHA256SUMS.txt` / `SHA256SUMS` file (`<hex>  <filename>`) and extracts the expected digest.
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreIdentifier {
    Numeric(u64),
    Alpha(String),
}

impl Ord for PreIdentifier {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            // SemVer 2.0 §11.4.3: numeric identifiers always have lower precedence than non-numeric.
            (Self::Numeric(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdentifier {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreIdentifier>,
}

impl SemVer {
    fn parse(raw: &str) -> Option<Self> {
        let stripped = raw.trim().trim_start_matches('v');
        // Strip SemVer build metadata (`+...`) which does not affect precedence.
        let without_build = stripped.split('+').next().unwrap_or(stripped);
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next().unwrap_or("0").parse().ok()?;
        let pre = match pre_str {
            Some(p) if !p.is_empty() => p
                .split('.')
                .map(|ident| match ident.parse::<u64>() {
                    Ok(n) => PreIdentifier::Numeric(n),
                    Err(_) => PreIdentifier::Alpha(ident.to_owned()),
                })
                .collect(),
            _ => Vec::new(),
        };
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // Stable release has higher precedence than pre-release of same core version.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Compares SemVer 2.0 versions (`v0.0.1`, `0.1.0-alpha.1` vs `0.1.0-alpha.10`),
/// returning `true` when `candidate > current`.
#[must_use]
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (SemVer::parse(current), SemVer::parse(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Extracts the `telpora` / `telpora.exe` binary from a verified `.tar.gz` or `.zip` archive,
/// or returns `bytes` verbatim if `asset_name` is a raw executable payload.
pub fn extract_binary_from_asset(asset_name: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let is_gzip = bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b;
    let is_zip = bytes.len() >= 4 && &bytes[..4] == b"PK\x03\x04";

    if asset_name.ends_with(".tar.gz") || asset_name.ends_with(".tgz") || is_gzip {
        let gz = GzDecoder::new(Cursor::new(bytes));
        let mut archive = tar::Archive::new(gz);
        let entries = archive
            .entries()
            .map_err(|e| format!("failed reading tar.gz archive: {e}"))?;
        for entry_res in entries {
            let mut entry =
                entry_res.map_err(|e| format!("failed reading tar.gz archive entry: {e}"))?;
            let file_name = entry
                .path()
                .map_err(|e| format!("invalid path in tar.gz archive: {e}"))?
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_owned();
            if file_name == "telpora" || file_name == "telpora.exe" {
                let mut out = Vec::new();
                entry
                    .read_to_end(&mut out)
                    .map_err(|e| format!("failed extracting {file_name} from tar.gz: {e}"))?;
                return Ok(out);
            }
        }
        return Err(format!(
            "archive '{asset_name}' did not contain a 'telpora' binary"
        ));
    }

    if asset_name.ends_with(".zip") || is_zip {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| format!("failed opening zip archive: {e}"))?;
        for idx in 0..archive.len() {
            let mut entry = archive
                .by_index(idx)
                .map_err(|e| format!("failed reading zip archive entry: {e}"))?;
            let name = entry
                .name()
                .map_err(|e| format!("invalid zip archive entry name: {e}"))?
                .into_owned();
            let base = Path::new(&name)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if base.eq_ignore_ascii_case("telpora.exe") || base.eq_ignore_ascii_case("telpora") {
                let mut out = Vec::new();
                entry
                    .read_to_end(&mut out)
                    .map_err(|e| format!("failed extracting {base} from zip: {e}"))?;
                return Ok(out);
            }
        }
        return Err(format!(
            "archive '{asset_name}' did not contain a 'telpora.exe' binary"
        ));
    }

    Ok(bytes.to_vec())
}

/// Atomically replaces `target_path` with `new_bytes` using temp file + sync + executable mode + rename.
///
/// On Windows, renames the currently running `.exe` to `.exe.old` first because Windows locks
/// active executables against direct overwrite.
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
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&tmp_path)?;
        file.sync_all()?;
        drop(file);

        #[cfg(windows)]
        {
            if let Some(parent) = target_path.parent()
                && let Ok(entries) = fs::read_dir(parent)
            {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("telpora.") && name.ends_with(".old") {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
            let backup_name = format!(
                "telpora.{}.{}.old",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            );
            let backup_path = target_path.with_file_name(backup_name);
            let moved_old = if target_path.exists() {
                crate::rename_with_retry(target_path, &backup_path)?;
                true
            } else {
                false
            };
            if let Err(err) = crate::rename_with_retry(&tmp_path, target_path) {
                if moved_old {
                    let _ = crate::rename_with_retry(&backup_path, target_path);
                }
                return Err(err);
            }
            let _ = fs::remove_file(&backup_path);
        }

        #[cfg(not(windows))]
        {
            crate::rename_with_retry(&tmp_path, target_path)?;
        }

        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_result
}

/// Queries the release endpoint to check if a newer version is available.
pub async fn check_for_update(current_version: &str) -> Result<UpdateCheckResult, String> {
    let mut endpoint = std::env::var("TELPORA_UPDATE_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_API_URL.to_owned());

    if current_version.contains('-')
        && endpoint == DEFAULT_RELEASE_API_URL
        && !endpoint.contains('?')
    {
        endpoint.push_str("?pre=1");
    }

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

    let release: ReleasePayload = resp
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
        .find(|a| a.name == "SHA256SUMS.txt" || a.name == "SHA256SUMS")
        .map(|a| a.browser_download_url.clone());
    let signature_url = release
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS.txt.sig" || a.name == "SHA256SUMS.sig")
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
/// extracts the CLI binary from its release archive, and atomically replaces the current executable.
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

    let exe = std::env::current_exe().map_err(|e| format!("cannot locate current exe: {e}"))?;
    if let Some(hint) = detect_managed_install(&exe) {
        return Err(hint);
    }

    let download_url = check
        .download_url
        .as_deref()
        .ok_or_else(|| format!("no release asset found for {}", check.asset_name))?;
    let sums_url = check
        .sha256sums_url
        .as_deref()
        .ok_or_else(|| "release is missing SHA256SUMS.txt verification file".to_owned())?;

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

    let effective_pubkey = pubkey_hex
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| option_env!("TELPORA_UPDATE_PUBKEY").filter(|s| !s.trim().is_empty()));

    if let Some(pubkey) = effective_pubkey {
        let sig_url = check
            .signature_url
            .as_deref()
            .ok_or_else(|| "release is missing SHA256SUMS signature file".to_owned())?;
        let sig_hex = client
            .get(sig_url)
            .send()
            .await
            .map_err(|e| format!("failed downloading SHA256SUMS signature: {e}"))?
            .error_for_status()
            .map_err(|e| format!("SHA256SUMS signature HTTP error: {e}"))?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        if !verify_ed25519_hex(sums_text.as_bytes(), &sig_hex, pubkey) {
            return Err("Ed25519 signature verification failed for SHA256SUMS".to_owned());
        }
    } else if std::env::var("TELPORA_ALLOW_UNSIGNED_UPDATE")
        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        // Explicitly opted into SHA-256-only update verification.
    } else {
        return Err(
            "refusing unsigned self-update: no Ed25519 release public key configured (set TELPORA_UPDATE_PUBKEY or TELPORA_ALLOW_UNSIGNED_UPDATE=1)"
                .to_owned(),
        );
    }

    let expected_sha = parse_sha256sums(&sums_text, &check.asset_name).ok_or_else(|| {
        format!(
            "SHA256SUMS did not contain a digest for {}",
            check.asset_name
        )
    })?;

    let asset_bytes = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| format!("failed downloading release archive: {e}"))?
        .error_for_status()
        .map_err(|e| format!("release archive HTTP error: {e}"))?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;

    if !verify_sha256_bytes(&asset_bytes, &expected_sha) {
        return Err("SHA-256 verification failed for downloaded archive".to_owned());
    }

    let binary_bytes = extract_binary_from_asset(&check.asset_name, &asset_bytes)?;

    let target_exe = crate::clean_canonical(exe);
    atomic_replace_binary(&target_exe, &binary_bytes)
        .map_err(|e| format!("failed replacing binary {}: {e}", target_exe.display()))?;

    Ok(format!(
        "Updated telpora {} -> {}",
        check.current_version, check.latest_version
    ))
}
