//! `telpora daemon`, `ls`, `stop`, `inspect`, and `logs` command handlers.

use std::fs;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use clap::Subcommand;
use serde_json::json;
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::server::{
    DEFAULT_INSPECTOR_PORT, DaemonServerHandle, DaemonStartOptions,
};
use telpora_client::daemon::service::{install_service, uninstall_service};

use crate::embed::inspector_spa_router;
use crate::ui;

#[derive(Debug, Subcommand)]
pub enum DaemonAction {
    /// Run the `telporad` background daemon in the foreground (used by OS services & auto-spawn).
    Run {
        /// Port for the embedded Local Web Inspector UI & API.
        #[arg(long, default_value_t = DEFAULT_INSPECTOR_PORT)]
        inspector_port: u16,
        /// Disable the Local Web Inspector HTTP server.
        #[arg(long)]
        no_inspector: bool,
    },
    /// Ensure `telporad` is running in the background.
    Start,
    /// Gracefully stop the running `telporad` daemon (and all managed tunnels).
    Stop,
    /// Restart the background `telporad` daemon.
    Restart,
    /// Install & start `telporad` as a user OS background service (launchd / systemd / schtasks).
    Install,
    /// Stop & remove the user OS background service for `telporad`.
    Uninstall,
}

pub async fn run_daemon_action(
    action: DaemonAction,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    match action {
        DaemonAction::Run {
            inspector_port,
            no_inspector,
        } => {
            let effective_daemon_dir = std::env::var("TELPORA_DAEMON_DIR")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| config_dir.to_path_buf());
            let options = DaemonStartOptions {
                daemon_dir: Some(effective_daemon_dir),
                profiles_path: Some(config_dir.join("profiles.toml")),
                credentials_path: Some(config_dir.join("credentials.toml")),
                allowlist_path: Some(config_dir.join("mcp-allowlist.toml")),
                custom_decoders_dir: Some(config_dir.join("decoders")),
                enable_inspector: !no_inspector,
                inspector_port,
                inspector_spa_router: Some(inspector_spa_router()),
            };
            let handle = DaemonServerHandle::start(options).await?;
            handle.wait_until_shutdown().await;
            Ok(())
        }
        DaemonAction::Start => {
            let spinner = ui::Spinner::start("Starting telporad...", json_out);
            let client = DaemonClient::ensure_running_in(config_dir, None).await?;
            let health = client.health().await?;
            spinner.finish_and_clear();
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&health).map_err(|e| e.to_string())?
                );
            } else {
                let insp = health
                    .inspector_url
                    .as_deref()
                    .map(ui::link)
                    .unwrap_or_else(|| "disabled".to_owned());
                ui::success(&format!(
                    "telporad running (pid {}, inspector: {insp})",
                    health.pid
                ));
            }
            Ok(())
        }
        DaemonAction::Stop => {
            if let Some(client) = DaemonClient::try_connect_in(config_dir).await? {
                let _ = client.shutdown().await;
                if json_out {
                    println!("{}", json!({ "stopped": true }));
                } else {
                    ui::success("telporad stopped.");
                }
            } else if json_out {
                println!("{}", json!({ "stopped": false, "reason": "not running" }));
            } else {
                ui::info("telporad is not running.");
            }
            Ok(())
        }
        DaemonAction::Restart => {
            let spinner = ui::Spinner::start("Restarting telporad...", json_out);
            if let Some(client) = DaemonClient::try_connect_in(config_dir).await? {
                let _ = client.shutdown().await;
                let lock_path = config_dir.join("telporad.lock");
                for _ in 0..30 {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let lock_free = fs::OpenOptions::new()
                        .read(true)
                        .open(&lock_path)
                        .ok()
                        .is_none_or(|f| f.try_lock().is_ok());
                    if lock_free && DaemonClient::try_connect_in(config_dir).await?.is_none() {
                        break;
                    }
                }
            }
            let client = DaemonClient::ensure_running_in(config_dir, None).await?;
            let health = client.health().await?;
            spinner.finish_and_clear();
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&health).map_err(|e| e.to_string())?
                );
            } else {
                let insp = health
                    .inspector_url
                    .as_deref()
                    .map(ui::link)
                    .unwrap_or_else(|| "disabled".to_owned());
                ui::success(&format!(
                    "telporad restarted (pid {}, inspector: {insp})",
                    health.pid
                ));
            }
            Ok(())
        }
        DaemonAction::Install => {
            let status = install_service()?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).map_err(|e| e.to_string())?
                );
            } else {
                ui::success(&format!(
                    "Installed OS background service ({}) at {}",
                    status.platform, status.unit_path
                ));
            }
            Ok(())
        }
        DaemonAction::Uninstall => {
            let status = uninstall_service()?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).map_err(|e| e.to_string())?
                );
            } else {
                ui::success(&format!(
                    "Removed OS background service ({}).",
                    status.platform
                ));
            }
            Ok(())
        }
    }
}

pub async fn run_ls(config_dir: &Path, json_out: bool) -> Result<(), String> {
    let tunnels = match DaemonClient::try_connect_in(config_dir).await? {
        Some(client) => client.tunnels_list().await?,
        None => Vec::new(),
    };

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&tunnels).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    if tunnels.is_empty() {
        ui::info("No active tunnels.");
        return Ok(());
    }

    let mut table = ui::Table::new(&["ID", "Profile", "Kind", "Status", "Target", "Public URL(s)"]);
    for t in tunnels {
        let origin_tag = if format!("{:?}", t.origin).eq_ignore_ascii_case("mcp") {
            " [MCP]"
        } else {
            ""
        };
        let urls = if t.public_urls.is_empty() {
            "-".to_owned()
        } else {
            t.public_urls
                .iter()
                .map(|u| ui::link(u))
                .collect::<Vec<_>>()
                .join(", ")
        };
        table.add_row(vec![
            t.id,
            t.profile,
            t.kind,
            ui::status_badge(&t.status),
            t.local_target,
            format!("{urls}{origin_tag}"),
        ]);
    }
    table.print();
    Ok(())
}

pub async fn run_stop(
    config_dir: &Path,
    target: Option<String>,
    all: bool,
    json_out: bool,
) -> Result<(), String> {
    let Some(client) = DaemonClient::try_connect_in(config_dir).await? else {
        if json_out {
            println!(
                "{}",
                json!({ "stopped": false, "reason": "daemon not running" })
            );
        } else {
            ui::info("No running daemon or active tunnels.");
        }
        return Ok(());
    };

    if all || target.is_none() {
        client.tunnels_stop_all().await?;
        if json_out {
            println!("{}", json!({ "stopped_all": true }));
        } else {
            ui::success("Stopped all active tunnels.");
        }
        return Ok(());
    }

    let query = target.unwrap_or_default();
    let res = client.tunnels_stop_query(&query).await?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?
        );
    } else if res.stopped {
        if let Some(t) = res.tunnel {
            ui::success(&format!("Stopped tunnel '{}' ({}).", t.name, t.id));
        } else {
            ui::success(&format!("Stopped tunnel matching '{query}'."));
        }
    } else {
        return Err(format!("no active tunnel matched '{query}'"));
    }
    Ok(())
}

pub async fn run_inspect(
    config_dir: &Path,
    print_only: bool,
    json_out: bool,
) -> Result<(), String> {
    let client = DaemonClient::ensure_running_in(config_dir, None).await?;
    let health = client.health().await?;
    let url = health
        .inspector_url
        .ok_or_else(|| "Local Web Inspector is disabled on the running daemon".to_owned())?;

    if json_out {
        println!("{}", json!({ "inspector_url": url }));
        return Ok(());
    }

    println!("{url}");
    if !print_only {
        open_in_browser(&url);
    }
    Ok(())
}

pub async fn run_logs(config_dir: &Path, follow: bool, lines: usize) -> Result<(), String> {
    let effective_daemon_dir = std::env::var("TELPORA_DAEMON_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| config_dir.to_path_buf());
    let log_path = effective_daemon_dir.join("logs").join("telporad.log");
    if !log_path.exists() {
        return Err(format!(
            "No daemon log found at {}. Start the daemon first with `telpora daemon start`.",
            log_path.display()
        ));
    }

    let content = fs::read_to_string(&log_path).map_err(|e| e.to_string())?;
    let all: Vec<&str> = content.lines().collect();
    let start = all.len().saturating_sub(lines);
    for line in &all[start..] {
        println!("{line}");
    }

    if !follow {
        return Ok(());
    }

    let mut pos = fs::metadata(&log_path).map(|m| m.len()).unwrap_or(0);
    loop {
        tokio::select! {
            () = telpora_client::shutdown_signal() => break,
            () = tokio::time::sleep(Duration::from_millis(250)) => {
                if let Ok(mut file) = fs::File::open(&log_path) {
                    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
                    if len < pos {
                        pos = 0; // log rotated
                    }
                    if len > pos && file.seek(SeekFrom::Start(pos)).is_ok() {
                        let mut reader = BufReader::new(file);
                        let mut line = String::new();
                        while let Ok(n) = reader.read_line(&mut line) {
                            if n == 0 {
                                break;
                            }
                            print!("{line}");
                            pos += n as u64;
                            line.clear();
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn open_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}
