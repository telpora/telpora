//! Cross-platform OS background service installer for `telpora daemon run`
//! (macOS `launchd` LaunchAgent, Linux `systemd --user`, Windows HKCU `Run` key).

use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::cli_installer::detect_bundled_cli_path;
#[cfg(target_os = "linux")]
use crate::cli_installer::{install_bundled_cli, is_ephemeral_appimage_path};
use crate::daemon::client::DaemonClient;
use crate::daemon::{daemon_dir, ensure_private_dir, log_file_path};

/// Current OS background service installation status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub platform: String,
    pub installed: bool,
    pub unit_path: String,
}

fn find_cli_in_path() -> Option<PathBuf> {
    let bin_name = if cfg!(windows) {
        "telpora.exe"
    } else {
        "telpora"
    };
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin_name);
        if cand.is_file() {
            return Some(crate::clean_canonical(cand));
        }
    }
    None
}

fn resolve_telpora_binary() -> Result<PathBuf, String> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(stem) = exe.file_stem().and_then(|s| s.to_str())
        && stem.eq_ignore_ascii_case("telpora")
    {
        return Ok(crate::clean_canonical(exe));
    }

    if let Some(bundled) = detect_bundled_cli_path()
        && bundled.exists()
    {
        return Ok(crate::clean_canonical(bundled));
    }

    if let Some(in_path) = find_cli_in_path() {
        return Ok(in_path);
    }

    Err(
        "Unable to locate the `telpora` CLI binary. Install the CLI to PATH first before installing the background service."
            .to_owned(),
    )
}

fn stop_detached_daemon_best_effort() {
    let Ok(dir) = daemon_dir() else {
        return;
    };
    let _ = std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            if let Ok(Some(client)) = DaemonClient::try_connect_in(&dir).await {
                let _ = client.shutdown().await;
                let lock_path = dir.join("telporad.lock");
                for _ in 0..30 {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    let lock_free = std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&lock_path)
                        .ok()
                        .is_none_or(|f| f.try_lock().is_ok());
                    if lock_free
                        && DaemonClient::try_connect_in(&dir)
                            .await
                            .ok()
                            .flatten()
                            .is_none()
                    {
                        break;
                    }
                }
            }
        });
    })
    .join();
}

#[cfg(target_os = "windows")]
fn ensure_daemon_running_best_effort(bin: PathBuf) -> Result<(), String> {
    let dir = daemon_dir()?;
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        rt.block_on(async move {
            DaemonClient::ensure_running_in(&dir, Some(&bin)).await?;
            Ok(())
        })
    })
    .join()
    .map_err(|_| "Daemon startup helper thread panicked".to_owned())?
}

#[cfg(target_os = "macos")]
fn launchd_plist_path() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or_else(|| "Unable to determine home directory.".to_owned())?;
    Ok(home
        .join("Library")
        .join("LaunchAgents")
        .join("com.telpora.daemon.plist"))
}

#[cfg(target_os = "linux")]
fn systemd_unit_path() -> Result<PathBuf, String> {
    let config_dir =
        dirs::config_dir().ok_or_else(|| "Unable to determine config directory.".to_owned())?;
    Ok(config_dir
        .join("systemd")
        .join("user")
        .join("telporad.service"))
}

#[cfg(target_os = "windows")]
const WIN_RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const WIN_RUN_VALUE_NAME: &str = "TelporaDaemon";

#[cfg(target_os = "windows")]
fn has_windows_run_entry() -> bool {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey(WIN_RUN_KEY_PATH) else {
        return false;
    };
    key.get_value::<String, _>(WIN_RUN_VALUE_NAME)
        .is_ok_and(|v| !v.trim().is_empty())
}

#[cfg(target_os = "windows")]
fn has_legacy_schtask() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new("schtasks")
        .args(["/Query", "/TN", WIN_RUN_VALUE_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(target_os = "windows")]
fn cleanup_legacy_windows_service() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = Command::new("schtasks")
        .args(["/Delete", "/F", "/TN", WIN_RUN_VALUE_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    if let Ok(vbs_path) = windows_launcher_vbs_path()
        && vbs_path.exists()
    {
        let _ = std::fs::remove_file(&vbs_path);
    }
}

/// Checks whether the OS background service for `telporad` is currently installed.
pub fn service_status() -> Result<ServiceStatus, String> {
    #[cfg(target_os = "macos")]
    {
        let path = launchd_plist_path()?;
        Ok(ServiceStatus {
            platform: "macos-launchd".to_owned(),
            installed: path.exists(),
            unit_path: path.display().to_string(),
        })
    }

    #[cfg(target_os = "linux")]
    {
        let path = systemd_unit_path()?;
        Ok(ServiceStatus {
            platform: "linux-systemd-user".to_owned(),
            installed: path.exists(),
            unit_path: path.display().to_string(),
        })
    }

    #[cfg(target_os = "windows")]
    {
        let installed = has_windows_run_entry() || has_legacy_schtask();
        Ok(ServiceStatus {
            platform: "windows-user-run".to_owned(),
            installed,
            unit_path: format!(r"HKCU\{WIN_RUN_KEY_PATH}\{WIN_RUN_VALUE_NAME}"),
        })
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Ok(ServiceStatus {
            platform: std::env::consts::OS.to_owned(),
            installed: false,
            unit_path: String::new(),
        })
    }
}

/// Installs and starts the OS background service for `telpora daemon run`.
pub fn install_service() -> Result<ServiceStatus, String> {
    let bin = resolve_telpora_binary()?;
    let log_path = log_file_path()?;
    if let Some(parent) = log_path.parent() {
        let _ = ensure_private_dir(parent);
    }

    #[cfg(target_os = "macos")]
    {
        stop_detached_daemon_best_effort();

        let plist_path = launchd_plist_path()?;
        if let Some(parent) = plist_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating LaunchAgents dir: {e}"))?;
        }
        let stderr_log = log_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("/tmp"))
            .join("launchd-stderr.log");
        let path_env = std::env::var("PATH")
            .ok()
            .filter(|p| !p.trim().is_empty())
            .map(|p| {
                format!(
                    "\n    <key>EnvironmentVariables</key>\n    <dict>\n        <key>PATH</key>\n        <string>{}</string>\n    </dict>",
                    xml_escape(&p)
                )
            })
            .unwrap_or_default();
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.telpora.daemon</string>
    <key>ProgramArguments</key>
    <array>
        <string>{bin}</string>
        <string>daemon</string>
        <string>run</string>
    </array>{path_env}
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <dict>
        <key>SuccessfulExit</key>
        <false/>
    </dict>
    <key>StandardOutPath</key>
    <string>/dev/null</string>
    <key>StandardErrorPath</key>
    <string>{stderr_log}</string>
</dict>
</plist>
"#,
            bin = xml_escape(&bin.display().to_string()),
            path_env = path_env,
            stderr_log = xml_escape(&stderr_log.display().to_string()),
        );
        crate::write_config_file_atomic(&plist_path, plist.as_bytes())
            .map_err(|e| format!("Failed writing {}: {e}", plist_path.display()))?;

        let target = format!("gui/{}", current_uid());
        let _ = Command::new("launchctl")
            .args(["bootout", &target, &plist_path.display().to_string()])
            .output();

        // `launchctl bootout` completes asynchronously; retry bootstrap briefly on transient error 5.
        let mut last_err = String::new();
        for attempt in 0..5 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            let out = Command::new("launchctl")
                .args(["bootstrap", &target, &plist_path.display().to_string()])
                .output()
                .map_err(|e| format!("Failed invoking launchctl: {e}"))?;
            if out.status.success() {
                return service_status();
            }
            last_err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        }
        Err(format!("launchctl bootstrap failed: {last_err}"))
    }

    #[cfg(target_os = "linux")]
    {
        stop_detached_daemon_best_effort();

        // Never persist an ephemeral AppImage FUSE mount (`/tmp/.mount_*`) into systemd ExecStart.
        let effective_bin = if is_ephemeral_appimage_path(&bin) {
            if let Ok(installed) = install_bundled_cli() {
                installed
            } else {
                let fallback = daemon_dir()?.join("bin").join("telpora");
                if let Some(parent) = fallback.parent() {
                    ensure_private_dir(parent)?;
                }
                std::fs::copy(&bin, &fallback).map_err(|e| {
                    format!("Failed copying AppImage CLI to {}: {e}", fallback.display())
                })?;
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&fallback, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| format!("Failed chmod on {}: {e}", fallback.display()))?;
                fallback
            }
        } else {
            bin
        };

        let unit_path = systemd_unit_path()?;
        if let Some(parent) = unit_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating systemd user dir: {e}"))?;
        }
        let escaped_bin = systemd_escape_arg(&effective_bin.display().to_string());
        let env_line = std::env::var("PATH")
            .ok()
            .filter(|p| !p.trim().is_empty())
            .map(|p| format!("Environment=\"PATH={}\"\n", systemd_escape_env(&p)))
            .unwrap_or_default();
        let unit = format!(
            "[Unit]\nDescription=Telpora Unified Local Tunnel & Inspector Daemon\nAfter=network-online.target\n\n[Service]\nType=simple\n{env_line}ExecStart=\"{escaped_bin}\" daemon run\nRestart=on-failure\nRestartSec=2\n\n[Install]\nWantedBy=default.target\n"
        );
        crate::write_config_file_atomic(&unit_path, unit.as_bytes())
            .map_err(|e| format!("Failed writing {}: {e}", unit_path.display()))?;

        let _ = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .output();
        let out = Command::new("systemctl")
            .args(["--user", "enable", "--now", "telporad.service"])
            .output()
            .map_err(|e| format!("Failed invoking systemctl: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("systemctl enable --now failed: {}", stderr.trim()));
        }
        service_status()
    }

    #[cfg(target_os = "windows")]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;

        cleanup_legacy_windows_service();

        // Prefer launching via the GUI-subsystem `Telpora.exe --spawn-daemon` helper when
        // Desktop is installed alongside or in `%LOCALAPPDATA%\Telpora\Telpora.exe` so Windows
        // logon never flashes a console window and never requires admin or deprecated VBScript.
        let desktop_exe = find_desktop_exe_near(&bin);
        let run_command = if let Some(desktop) = desktop_exe {
            format!("\"{}\" --spawn-daemon", desktop.display())
        } else {
            let ps_bin = bin.display().to_string().replace('\'', "''");
            format!(
                "powershell.exe -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -Command \"Start-Process -WindowStyle Hidden -FilePath '{ps_bin}' -ArgumentList 'daemon','run'\""
            )
        };

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu
            .create_subkey(WIN_RUN_KEY_PATH)
            .map_err(|e| format!("Failed opening HKCU Run key: {e}"))?;
        key.set_value(WIN_RUN_VALUE_NAME, &run_command)
            .map_err(|e| format!("Failed registering {WIN_RUN_VALUE_NAME}: {e}"))?;

        ensure_daemon_running_best_effort(bin)?;
        service_status()
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Err("OS background service installation is not supported on this platform.".to_owned())
    }
}

/// Uninstalls and stops the OS background service for `telporad`.
pub fn uninstall_service() -> Result<ServiceStatus, String> {
    #[cfg(target_os = "macos")]
    {
        let plist_path = launchd_plist_path()?;
        let target = format!("gui/{}", current_uid());
        let _ = Command::new("launchctl")
            .args(["bootout", &target, &plist_path.display().to_string()])
            .output();
        if plist_path.exists() {
            std::fs::remove_file(&plist_path)
                .map_err(|e| format!("Failed removing {}: {e}", plist_path.display()))?;
        }
        stop_detached_daemon_best_effort();
        service_status()
    }

    #[cfg(target_os = "linux")]
    {
        let unit_path = systemd_unit_path()?;
        let _ = Command::new("systemctl")
            .args(["--user", "disable", "--now", "telporad.service"])
            .output();
        if unit_path.exists() {
            std::fs::remove_file(&unit_path)
                .map_err(|e| format!("Failed removing {}: {e}", unit_path.display()))?;
        }
        let _ = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .output();
        stop_detached_daemon_best_effort();
        service_status()
    }

    #[cfg(target_os = "windows")]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) = hkcu.open_subkey_with_flags(
            WIN_RUN_KEY_PATH,
            winreg::enums::KEY_SET_VALUE | winreg::enums::KEY_QUERY_VALUE,
        ) {
            let _ = key.delete_value(WIN_RUN_VALUE_NAME);
        }
        cleanup_legacy_windows_service();
        stop_detached_daemon_best_effort();
        service_status()
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Err("OS background service uninstallation is not supported on this platform.".to_owned())
    }
}

#[cfg(target_os = "linux")]
fn systemd_escape_arg(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
}

#[cfg(target_os = "linux")]
fn systemd_escape_env(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('\n', "")
}

#[cfg(target_os = "macos")]
fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(target_os = "macos")]
fn current_uid() -> String {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "501".to_owned())
}

#[cfg(target_os = "windows")]
fn find_desktop_exe_near(cli_bin: &std::path::Path) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && exe
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("Telpora.exe"))
    {
        return Some(crate::clean_canonical(exe));
    }
    if let Some(parent) = cli_bin.parent() {
        let sibling = parent.join("Telpora.exe");
        if sibling.is_file() {
            return Some(crate::clean_canonical(sibling));
        }
        if let Some(grandparent) = parent.parent() {
            let up = grandparent.join("Telpora.exe");
            if up.is_file() {
                return Some(crate::clean_canonical(up));
            }
        }
    }
    if let Some(local_app) = dirs::data_local_dir() {
        let nsis = local_app.join("Telpora").join("Telpora.exe");
        if nsis.is_file() {
            return Some(crate::clean_canonical(nsis));
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn windows_launcher_vbs_path() -> Result<PathBuf, String> {
    Ok(daemon_dir()?.join("launch-daemon.vbs"))
}
