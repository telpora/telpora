//! Cross-platform bundled `telpora` CLI sidecar detector and 1-click PATH installer.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MANAGED_MARKER_FILE: &str = ".telpora-desktop-managed";

/// Returns `true` when `path` resides inside an ephemeral Linux AppImage FUSE mount
/// (`/tmp/.mount_*`) or when the process is running from an AppImage (`APPIMAGE` env var).
#[must_use]
pub fn is_ephemeral_appimage_path(path: &Path) -> bool {
    if std::env::var_os("APPIMAGE").is_some() {
        return true;
    }
    path.to_string_lossy().contains("/.mount_")
}

/// Installation state of the bundled `telpora` CLI binary on the host machine.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CliInstallStatus {
    Installed {
        link_path: String,
        target_path: String,
        in_path: bool,
    },
    Outdated {
        link_path: String,
        bundled_path: String,
    },
    StandaloneDetected {
        existing_path: String,
    },
    NotInstalled {
        bundled_path: String,
    },
    BundledMissing,
}

/// Locates the bundled `telpora` CLI binary shipped alongside the Desktop executable
/// (or built inside the Cargo target directory during local development).
#[must_use]
pub fn detect_bundled_cli_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    detect_bundled_cli_near(exe_dir)
}

/// Canonicalizes `path` while stripping Windows' verbatim `\\?\` prefix so paths remain
/// compatible with external shells and UI display.
#[must_use]
fn clean_canonical(path: PathBuf) -> PathBuf {
    crate::clean_canonical(path)
}

fn is_executable_cli_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "d" | "pdb" | "rlib" | "rmeta" | "so" | "dylib" | "dll" | "a" | "lib" | "txt"
        ) {
            return false;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            return meta.permissions().mode() & 0o111 != 0;
        }
    }
    true
}

/// Locates the bundled `telpora` CLI binary relative to an executable directory.
#[must_use]
pub fn detect_bundled_cli_near(exe_dir: &Path) -> Option<PathBuf> {
    let bin_name = if cfg!(windows) {
        "telpora.exe"
    } else {
        "telpora"
    };
    let candidates = [
        exe_dir.join(bin_name),
        exe_dir.join("binaries").join(bin_name),
        exe_dir.join("../Resources/bin").join(bin_name),
        exe_dir.join("../Resources").join(bin_name),
    ];

    for candidate in candidates {
        if is_executable_cli_file(&candidate) {
            return Some(clean_canonical(candidate));
        }
    }

    // Check target-triple sidecar filenames (e.g. `telpora-aarch64-apple-darwin`).
    for dir in [exe_dir.to_path_buf(), exe_dir.join("binaries")] {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let path = entry.path();
                if name.starts_with("telpora-")
                    && !name.contains("desktop")
                    && !name.contains("server")
                    && is_executable_cli_file(&path)
                {
                    return Some(clean_canonical(path));
                }
            }
        }
    }

    None
}

/// Ordered candidate PATH locations for installing the `telpora` CLI symlink/binary.
#[must_use]
pub fn preferred_install_paths() -> Vec<PathBuf> {
    #[cfg(unix)]
    {
        let mut paths = Vec::new();
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            paths.push(PathBuf::from("/opt/homebrew/bin/telpora"));
        }
        paths.push(PathBuf::from("/usr/local/bin/telpora"));
        if let Some(home) = dirs::home_dir() {
            paths.push(home.join(".local/bin/telpora"));
        }
        paths
    }
    #[cfg(windows)]
    {
        let mut paths = Vec::new();
        if let Some(local_data) = dirs::data_local_dir() {
            paths.push(local_data.join("Telpora").join("bin").join("telpora.exe"));
        }
        paths
    }
}

/// Inspects current CLI install status using host defaults.
#[must_use]
pub fn check_cli_status() -> CliInstallStatus {
    check_cli_status_for(
        detect_bundled_cli_path().as_deref(),
        &preferred_install_paths(),
    )
}

#[cfg(unix)]
fn is_homebrew_path(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    lower.contains("/cellar/") || lower.contains("/homebrew/") || lower.contains("/.linuxbrew/")
}

#[cfg(unix)]
fn resolve_symlink_target(link_path: &Path, raw_target: &Path) -> PathBuf {
    let joined = if raw_target.is_relative() {
        link_path
            .parent()
            .unwrap_or_else(|| Path::new("/"))
            .join(raw_target)
    } else {
        raw_target.to_path_buf()
    };
    clean_canonical(joined)
}

#[cfg(unix)]
fn is_desktop_symlink_target(target_canon: &Path) -> bool {
    let lower = target_canon.to_string_lossy().to_ascii_lowercase();
    if lower.contains("telpora.app/") {
        return true;
    }
    target_canon
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("telpora-"))
}

/// Deterministic status check accepting explicit bundled binary and candidate paths (for tests).
#[must_use]
pub fn check_cli_status_for(bundled: Option<&Path>, install_paths: &[PathBuf]) -> CliInstallStatus {
    let bundled_canon = bundled.map(|b| clean_canonical(b.to_path_buf()));

    for path in install_paths {
        if !path.exists() && path.symlink_metadata().is_err() {
            continue;
        }

        if let Some(ref b) = bundled_canon {
            #[cfg(unix)]
            if let Ok(target) = fs::read_link(path) {
                let target_canon = resolve_symlink_target(path, &target);
                if &target_canon == b {
                    return CliInstallStatus::Installed {
                        link_path: path.display().to_string(),
                        target_path: b.display().to_string(),
                        in_path: is_dir_in_path(path.parent().unwrap_or(Path::new("/"))),
                    };
                }
                if !is_homebrew_path(&target_canon) && is_desktop_symlink_target(&target_canon) {
                    return CliInstallStatus::Outdated {
                        link_path: path.display().to_string(),
                        bundled_path: b.display().to_string(),
                    };
                }
                return CliInstallStatus::StandaloneDetected {
                    existing_path: path.display().to_string(),
                };
            }

            if is_managed_copy(path) {
                if files_have_same_sha256(path, b) {
                    return CliInstallStatus::Installed {
                        link_path: path.display().to_string(),
                        target_path: b.display().to_string(),
                        in_path: is_dir_in_path(path.parent().unwrap_or(Path::new("/"))),
                    };
                }
                return CliInstallStatus::Outdated {
                    link_path: path.display().to_string(),
                    bundled_path: b.display().to_string(),
                };
            }
        }

        return CliInstallStatus::StandaloneDetected {
            existing_path: path.display().to_string(),
        };
    }

    if let Some(ref b) = bundled_canon {
        // System package installs (.deb / .rpm) place `telpora` directly in `/usr/bin` on PATH.
        if !is_ephemeral_appimage_path(b)
            && b.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == "telpora" || n == "telpora.exe")
            && b.parent().is_some_and(is_dir_in_path)
        {
            return CliInstallStatus::Installed {
                link_path: b.display().to_string(),
                target_path: b.display().to_string(),
                in_path: true,
            };
        }
    }

    match bundled_canon {
        Some(b) => CliInstallStatus::NotInstalled {
            bundled_path: b.display().to_string(),
        },
        None => CliInstallStatus::BundledMissing,
    }
}

/// Installs (or updates) the bundled CLI binary into the first writable PATH location.
pub fn install_bundled_cli() -> Result<PathBuf, String> {
    let bundled = detect_bundled_cli_path().ok_or_else(|| {
        "Bundled `telpora` CLI binary was not found inside the desktop app package.".to_owned()
    })?;
    install_cli_from_to_candidates(&bundled, &preferred_install_paths())
}

/// Installs `bundled` to the first writable location in `candidates`.
pub fn install_cli_from_to_candidates(
    bundled: &Path,
    candidates: &[PathBuf],
) -> Result<PathBuf, String> {
    let mut last_err = "No writable install path available.".to_owned();

    for dest in candidates {
        if let Some(parent) = dest.parent()
            && !parent.exists()
            && let Err(err) = fs::create_dir_all(parent)
        {
            last_err = format!("Failed creating {}: {err}", parent.display());
            continue;
        }

        match install_single_link(bundled, dest) {
            Ok(()) => {
                let _ = install_tp_alias(dest);
                #[cfg(windows)]
                if let Some(parent) = dest.parent() {
                    ensure_windows_user_path(parent)?;
                }
                return Ok(dest.clone());
            }
            Err(err) => {
                last_err = format!("Could not install at {}: {err}", dest.display());
            }
        }
    }

    Err(last_err)
}

/// Removes a desktop-managed CLI symlink/copy from the host PATH locations.
pub fn uninstall_bundled_cli() -> Result<Option<PathBuf>, String> {
    let Some(bundled) = detect_bundled_cli_path() else {
        return Ok(None);
    };
    uninstall_cli_from_candidates(&bundled, &preferred_install_paths())
}

/// Removes a desktop-managed CLI link/copy from explicit candidate paths.
pub fn uninstall_cli_from_candidates(
    bundled: &Path,
    candidates: &[PathBuf],
) -> Result<Option<PathBuf>, String> {
    #[cfg(unix)]
    let bundled_canon = clean_canonical(bundled.to_path_buf());
    #[cfg(not(unix))]
    let _ = bundled;

    for dest in candidates {
        if dest.symlink_metadata().is_err() {
            continue;
        }
        #[cfg(unix)]
        if let Ok(target) = fs::read_link(dest) {
            let target_canon = resolve_symlink_target(dest, &target);
            if !is_homebrew_path(&target_canon)
                && (target_canon == bundled_canon || is_desktop_symlink_target(&target_canon))
            {
                fs::remove_file(dest)
                    .map_err(|e| format!("Failed removing {}: {e}", dest.display()))?;
                let _ = uninstall_tp_alias(dest);
                return Ok(Some(dest.clone()));
            }
        }

        if is_managed_copy(dest) {
            fs::remove_file(dest)
                .map_err(|e| format!("Failed removing {}: {e}", dest.display()))?;
            let _ = uninstall_tp_alias(dest);
            if let Some(parent) = dest.parent() {
                let _ = fs::remove_file(parent.join(MANAGED_MARKER_FILE));
            }
            return Ok(Some(dest.clone()));
        }
    }

    Ok(None)
}

fn write_managed_marker(dest: &Path, binary_path: &Path) {
    if let Some(parent) = dest.parent()
        && let Ok(bytes) = fs::read(binary_path)
    {
        let digest = hex::encode(Sha256::digest(&bytes));
        let _ = fs::write(
            parent.join(MANAGED_MARKER_FILE),
            format!("sha256:{digest}\n"),
        );
    }
}

fn install_single_link(bundled: &Path, dest: &Path) -> Result<(), String> {
    if dest.symlink_metadata().is_ok() {
        #[cfg(unix)]
        let removable = if let Ok(target) = fs::read_link(dest) {
            let target_canon = resolve_symlink_target(dest, &target);
            let bundled_canon = clean_canonical(bundled.to_path_buf());
            !is_homebrew_path(&target_canon)
                && (target_canon == bundled_canon || is_desktop_symlink_target(&target_canon))
        } else {
            is_managed_copy(dest)
        };
        #[cfg(not(unix))]
        let removable = is_managed_copy(dest);

        if !removable {
            return Err(format!(
                "Refusing to overwrite standalone or package-managed binary at {}",
                dest.display()
            ));
        }
        fs::remove_file(dest).map_err(|e| format!("Failed removing old CLI link: {e}"))?;
    }

    #[cfg(unix)]
    {
        if is_ephemeral_appimage_path(bundled) {
            // AppImage FUSE mounts disappear on exit; copy binary & drop managed marker instead.
            fs::copy(bundled, dest).map_err(|e| e.to_string())?;
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dest, fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
            write_managed_marker(dest, dest);
            return Ok(());
        }
        std::os::unix::fs::symlink(bundled, dest).map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::copy(bundled, dest).map_err(|e| e.to_string())?;
        write_managed_marker(dest, dest);
        Ok(())
    }
}

#[cfg(not(unix))]
const WINDOWS_TP_WRAPPER: &str = "@echo off\r\n\"%~dp0telpora.exe\" %*\r\n";

fn install_tp_alias(dest: &Path) -> Result<(), String> {
    let Some(parent) = dest.parent() else {
        return Ok(());
    };
    let Some(dest_name) = dest.file_name() else {
        return Ok(());
    };

    #[cfg(unix)]
    {
        let alias = parent.join("tp");
        match fs::symlink_metadata(&alias) {
            Ok(_) => {
                if let Ok(target) = fs::read_link(&alias)
                    && (target == Path::new(dest_name) || target == dest)
                {
                    let _ = fs::remove_file(&alias);
                    std::os::unix::fs::symlink(dest_name, &alias).map_err(|e| e.to_string())?;
                }
                // Existing non-Telpora `tp` (file or unrelated symlink) is preserved untouched.
                Ok(())
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                std::os::unix::fs::symlink(dest_name, &alias).map_err(|e| e.to_string())
            }
            Err(err) => Err(err.to_string()),
        }
    }

    #[cfg(not(unix))]
    {
        let _ = dest_name;
        if parent.join("tp.exe").exists() {
            return Ok(());
        }
        let alias = parent.join("tp.cmd");
        if alias.exists() {
            return Ok(());
        }
        fs::write(&alias, WINDOWS_TP_WRAPPER).map_err(|e| e.to_string())
    }
}

fn uninstall_tp_alias(dest: &Path) -> Result<(), String> {
    let Some(parent) = dest.parent() else {
        return Ok(());
    };
    let Some(dest_name) = dest.file_name() else {
        return Ok(());
    };

    #[cfg(unix)]
    {
        let alias = parent.join("tp");
        if let Ok(target) = fs::read_link(&alias)
            && (target == Path::new(dest_name) || target == dest)
        {
            fs::remove_file(&alias).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    #[cfg(not(unix))]
    {
        let _ = dest_name;
        let alias = parent.join("tp.cmd");
        if let Ok(raw) = fs::read_to_string(&alias)
            && raw == WINDOWS_TP_WRAPPER
        {
            fs::remove_file(&alias).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn is_managed_copy(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let marker = parent.join(MANAGED_MARKER_FILE);
    let Ok(raw) = fs::read_to_string(&marker) else {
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
}

fn files_have_same_sha256(a: &Path, b: &Path) -> bool {
    let Ok(bytes_a) = fs::read(a) else {
        return false;
    };
    let Ok(bytes_b) = fs::read(b) else {
        return false;
    };
    Sha256::digest(&bytes_a) == Sha256::digest(&bytes_b)
}

#[cfg(windows)]
fn expand_win_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let var_name = &after[..end];
            if let Ok(val) = std::env::var(var_name) {
                out.push_str(&val);
            } else {
                out.push('%');
                out.push_str(var_name);
                out.push('%');
            }
            rest = &after[end + 1..];
        } else {
            out.push('%');
            out.push_str(after);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn is_dir_in_path(dir: &Path) -> bool {
    let target = crate::normalize_path_for_cmp(dir);
    if let Some(path_var) = std::env::var_os("PATH")
        && std::env::split_paths(&path_var).any(|p| {
            #[cfg(windows)]
            let expanded = PathBuf::from(expand_win_env_vars(&p.to_string_lossy()));
            #[cfg(not(windows))]
            let expanded = p;
            crate::normalize_path_for_cmp(&expanded) == target
        })
    {
        return true;
    }

    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        if let Ok(env_key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Environment")
            && let Ok(user_path) = env_key.get_value::<String, _>("Path")
        {
            for entry in user_path.split(';').filter(|s| !s.trim().is_empty()) {
                let expanded = PathBuf::from(expand_win_env_vars(entry.trim()));
                if crate::normalize_path_for_cmp(&expanded) == target {
                    return true;
                }
            }
        }
    }

    false
}

#[cfg(windows)]
fn encode_utf16_reg_sz(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity((s.len() + 1) * 2);
    for unit in s.encode_utf16().chain(std::iter::once(0)) {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

#[cfg(windows)]
fn ensure_windows_user_path(dir: &Path) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, RegType};
    use winreg::{RegKey, RegValue};

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (env_key, _) = hkcu
        .create_subkey_with_flags("Environment", KEY_READ | KEY_WRITE)
        .map_err(|e| format!("Failed opening HKCU\\Environment: {e}"))?;

    let (existing, reg_type) = match env_key.get_raw_value("Path") {
        Ok(val) => {
            let decoded: String = env_key.get_value("Path").map_err(|e| {
                format!(
                    "Refusing to modify HKCU\\Environment\\Path because the existing value could not be decoded safely: {e}"
                )
            })?;
            (decoded, val.vtype)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            (String::new(), RegType::REG_EXPAND_SZ)
        }
        Err(err) => {
            return Err(format!("Failed reading HKCU\\Environment\\Path: {err}"));
        }
    };

    let target_norm = crate::normalize_path_for_cmp(dir);
    let mut parts: Vec<String> = existing
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();

    let already_present = parts.iter().any(|p| {
        let exp = PathBuf::from(expand_win_env_vars(p));
        crate::normalize_path_for_cmp(&exp) == target_norm
    });

    let dir_clean = crate::clean_path_str(&dir.to_string_lossy());
    if !already_present {
        parts.push(dir_clean.clone());
        let next = parts.join(";");
        let target_type = match reg_type {
            RegType::REG_SZ | RegType::REG_EXPAND_SZ => reg_type,
            _ => RegType::REG_EXPAND_SZ,
        };
        let raw_val = RegValue {
            bytes: encode_utf16_reg_sz(&next).into(),
            vtype: target_type,
        };
        env_key
            .set_raw_value("Path", &raw_val)
            .map_err(|e| format!("Failed updating HKCU\\Environment\\Path: {e}"))?;
    }

    // Update current process PATH too so `check_cli_status` immediately reports `in_path: true`.
    let current = std::env::var_os("PATH").unwrap_or_default();
    if let Ok(joined) = std::env::join_paths(
        std::env::split_paths(&current).chain(std::iter::once(dir.to_path_buf())),
    ) {
        // Note: setting process PATH in single-threaded CLI/Tauri install flow.
        unsafe {
            std::env::set_var("PATH", joined);
        }
    }

    Ok(())
}
