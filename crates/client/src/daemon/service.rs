//! Cross-platform OS background service installer for `telpora daemon run`
//! (macOS `launchd` LaunchAgent, Linux `systemd --user`, Windows Task Scheduler).

use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::cli_installer::detect_bundled_cli_path;
#[cfg(target_os = "linux")]
use crate::cli_installer::{install_bundled_cli, is_ephemeral_appimage_path};
#[cfg(target_os = "windows")]
use crate::daemon::daemon_dir;
use crate::daemon::{ensure_private_dir, log_file_path};

/// Current OS background service installation status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub platform: String,
    pub installed: bool,
    pub unit_path: String,
}

fn resolve_telpora_binary() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(stem) = exe.file_stem().and_then(|s| s.to_str())
        && stem.eq_ignore_ascii_case("telpora")
    {
        return exe;
    }

    if let Some(bundled) = detect_bundled_cli_path()
        && bundled.exists()
    {
        return bundled;
    }

    PathBuf::from("telpora")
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
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let output = Command::new("schtasks")
            .args(["/Query", "/TN", "TelporaDaemon"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let installed = output.map(|o| o.status.success()).unwrap_or(false);
        Ok(ServiceStatus {
            platform: "windows-task-scheduler".to_owned(),
            installed,
            unit_path: "Task Scheduler: TelporaDaemon".to_owned(),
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
    let bin = resolve_telpora_binary();
    let log_path = log_file_path()?;
    if let Some(parent) = log_path.parent() {
        let _ = ensure_private_dir(parent);
    }

    #[cfg(target_os = "macos")]
    {
        let plist_path = launchd_plist_path()?;
        if let Some(parent) = plist_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating LaunchAgents dir: {e}"))?;
        }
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
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>{log}</string>
    <key>StandardErrorPath</key>
    <string>{log}</string>
</dict>
</plist>
"#,
            bin = xml_escape(&bin.display().to_string()),
            log = xml_escape(&log_path.display().to_string()),
        );
        std::fs::write(&plist_path, plist)
            .map_err(|e| format!("Failed writing {}: {e}", plist_path.display()))?;

        let target = format!("gui/{}", current_uid());
        let _ = Command::new("launchctl")
            .args(["bootout", &target, &plist_path.display().to_string()])
            .output();
        let out = Command::new("launchctl")
            .args(["bootstrap", &target, &plist_path.display().to_string()])
            .output()
            .map_err(|e| format!("Failed invoking launchctl: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("launchctl bootstrap failed: {}", stderr.trim()));
        }
        service_status()
    }

    #[cfg(target_os = "linux")]
    {
        // Never persist an ephemeral AppImage FUSE mount (`/tmp/.mount_*`) into systemd ExecStart.
        let effective_bin = if is_ephemeral_appimage_path(&bin) {
            if let Ok(installed) = install_bundled_cli() {
                installed
            } else {
                let fallback = crate::daemon::daemon_dir()?.join("bin").join("telpora");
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
        let unit = format!(
            "[Unit]\nDescription=Telpora Unified Local Tunnel & Inspector Daemon\nAfter=network-online.target\n\n[Service]\nType=simple\nExecStart=\"{bin}\" daemon run\nRestart=on-failure\nRestartSec=2\n\n[Install]\nWantedBy=default.target\n",
            bin = effective_bin.display(),
        );
        std::fs::write(&unit_path, unit)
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
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        // Wrap console binary in a hidden WScript launcher so Windows logon never opens a CMD window.
        let vbs_path = windows_launcher_vbs_path()?;
        if let Some(parent) = vbs_path.parent() {
            ensure_private_dir(parent)?;
        }
        let escaped_bin = bin.display().to_string().replace('"', "\"\"");
        let vbs = format!(
            "Set shell = CreateObject(\"WScript.Shell\")\r\nshell.Run \"\"\"{escaped_bin}\"\" daemon run\", 0, False\r\n"
        );
        std::fs::write(&vbs_path, vbs)
            .map_err(|e| format!("Failed writing {}: {e}", vbs_path.display()))?;

        let cmd = format!("wscript.exe //B //Nologo \"{}\"", vbs_path.display());
        let out = Command::new("schtasks")
            .args([
                "/Create",
                "/F",
                "/SC",
                "ONLOGON",
                "/TN",
                "TelporaDaemon",
                "/TR",
                &cmd,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed invoking schtasks: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("schtasks /Create failed: {}", stderr.trim()));
        }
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
        service_status()
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("schtasks")
            .args(["/Delete", "/F", "/TN", "TelporaDaemon"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if let Ok(vbs_path) = windows_launcher_vbs_path()
            && vbs_path.exists()
        {
            let _ = std::fs::remove_file(&vbs_path);
        }
        service_status()
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Err("OS background service uninstallation is not supported on this platform.".to_owned())
    }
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
fn windows_launcher_vbs_path() -> Result<PathBuf, String> {
    Ok(daemon_dir()?.join("launch-daemon.vbs"))
}
