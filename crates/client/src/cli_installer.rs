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
        if candidate.is_file() {
            return Some(candidate.canonicalize().unwrap_or(candidate));
        }
    }

    // Check target-triple sidecar filenames (e.g. `telpora-aarch64-apple-darwin`).
    for dir in [exe_dir.to_path_buf(), exe_dir.join("binaries")] {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("telpora-")
                    && !name.contains("desktop")
                    && !name.contains("server")
                    && entry.path().is_file()
                {
                    let path = entry.path();
                    return Some(path.canonicalize().unwrap_or(path));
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

/// Deterministic status check accepting explicit bundled binary and candidate paths (for tests).
#[must_use]
pub fn check_cli_status_for(bundled: Option<&Path>, install_paths: &[PathBuf]) -> CliInstallStatus {
    let bundled_canon = bundled.map(|b| b.canonicalize().unwrap_or_else(|_| b.to_path_buf()));

    for path in install_paths {
        if !path.exists() && path.symlink_metadata().is_err() {
            continue;
        }

        if let Some(ref b) = bundled_canon {
            #[cfg(unix)]
            if let Ok(target) = fs::read_link(path) {
                let target_canon = target.canonicalize().unwrap_or_else(|_| target.clone());
                if &target_canon == b {
                    return CliInstallStatus::Installed {
                        link_path: path.display().to_string(),
                        target_path: b.display().to_string(),
                        in_path: is_dir_in_path(path.parent().unwrap_or(Path::new("/"))),
                    };
                }
                let target_str = target.display().to_string();
                if target_str.contains("Telpora") || target_str.contains("telpora") {
                    return CliInstallStatus::Outdated {
                        link_path: path.display().to_string(),
                        bundled_path: b.display().to_string(),
                    };
                }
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
                #[cfg(windows)]
                if let Some(parent) = dest.parent() {
                    let _ = ensure_windows_user_path(parent);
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
    let bundled_canon = bundled
        .canonicalize()
        .unwrap_or_else(|_| bundled.to_path_buf());

    for dest in candidates {
        if dest.symlink_metadata().is_err() {
            continue;
        }
        #[cfg(unix)]
        if let Ok(target) = fs::read_link(dest) {
            let target_canon = target.canonicalize().unwrap_or_else(|_| target.clone());
            let target_str = target.display().to_string();
            if target_canon == bundled_canon
                || target_str.contains("Telpora")
                || target_str.contains("telpora")
            {
                fs::remove_file(dest)
                    .map_err(|e| format!("Failed removing {}: {e}", dest.display()))?;
                return Ok(Some(dest.clone()));
            }
        }

        if is_managed_copy(dest) {
            fs::remove_file(dest)
                .map_err(|e| format!("Failed removing {}: {e}", dest.display()))?;
            if let Some(parent) = dest.parent() {
                let _ = fs::remove_file(parent.join(MANAGED_MARKER_FILE));
            }
            return Ok(Some(dest.clone()));
        }
    }

    Ok(None)
}

fn install_single_link(bundled: &Path, dest: &Path) -> Result<(), String> {
    if dest.symlink_metadata().is_ok() {
        #[cfg(unix)]
        let removable = fs::read_link(dest).is_ok() || is_managed_copy(dest);
        #[cfg(not(unix))]
        let removable = is_managed_copy(dest);

        if !removable {
            return Err(format!(
                "Refusing to overwrite standalone binary at {}",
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
            if let Some(parent) = dest.parent() {
                let _ = fs::write(
                    parent.join(MANAGED_MARKER_FILE),
                    b"managed-by-telpora-desktop\n",
                );
            }
            return Ok(());
        }
        std::os::unix::fs::symlink(bundled, dest).map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::copy(bundled, dest).map_err(|e| e.to_string())?;
        if let Some(parent) = dest.parent() {
            let _ = fs::write(
                parent.join(MANAGED_MARKER_FILE),
                b"managed-by-telpora-desktop\n",
            );
        }
        Ok(())
    }
}

fn is_managed_copy(path: &Path) -> bool {
    path.parent()
        .map(|p| p.join(MANAGED_MARKER_FILE).is_file())
        .unwrap_or(false)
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

fn is_dir_in_path(dir: &Path) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    let target = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    std::env::split_paths(&path_var).any(|p| p.canonicalize().unwrap_or(p) == target)
}

#[cfg(windows)]
fn ensure_windows_user_path(dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let dir_str = dir.display().to_string();
    let script = format!(
        "$p = [Environment]::GetEnvironmentVariable('Path', 'User'); \
         $parts = @(); \
         if (-not [string]::IsNullOrEmpty($p)) {{ \
           $parts = @($p -split ';' | Where-Object {{ -not [string]::IsNullOrWhiteSpace($_) }}); \
         }}; \
         if ($parts -notcontains '{dir}') {{ \
           $next = ($parts + '{dir}') -join ';'; \
           [Environment]::SetEnvironmentVariable('Path', $next, 'User'); \
         }}",
        dir = dir_str.replace('\'', "''")
    );
    let _ = std::process::Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    Ok(())
}
