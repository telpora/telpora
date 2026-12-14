//! Daemon lifecycle, OS service, bundled CLI PATH installer, custom decoders,
//! Desktop preferences, autostart, updates, and window control commands.

use std::fs;
use std::time::Duration;

use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use tauri_plugin_opener::OpenerExt;
use telpora_client::cli_installer::{
    CliInstallStatus, check_cli_status, install_bundled_cli, uninstall_bundled_cli,
};
use telpora_client::daemon::log_file_path;
use telpora_client::daemon::protocol::{
    DaemonHealthResponse, DecoderSaveRequest, DecoderTestRequest,
};
use telpora_client::daemon::service::{
    ServiceStatus, install_service, service_status, uninstall_service,
};
use telpora_client::decoder::DecoderSummary;
use telpora_client::updater::{UpdateCheckResult, check_for_update};

use crate::state::{AppState, DesktopPrefs};
use crate::tray::show_main_window;
use crate::{
    PlatformInfo, apply_window_theme_and_effects, current_platform_info, is_linux_wayland,
    normalize_theme_pref,
};

#[tauri::command]
pub async fn get_daemon_health(
    state: State<'_, AppState>,
) -> Result<Option<DaemonHealthResponse>, String> {
    match state.try_daemon().await? {
        Some(client) => Ok(client.health().await.ok()),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn ensure_daemon_running(
    state: State<'_, AppState>,
) -> Result<DaemonHealthResponse, String> {
    state.mark_daemon_stopped(false);
    let client = state.daemon().await?;
    client.health().await
}

#[tauri::command]
pub async fn stop_daemon(state: State<'_, AppState>) -> Result<bool, String> {
    state.mark_daemon_stopped(true);
    if let Some(client) = state.try_daemon().await? {
        let _ = client.shutdown().await;
        state.clear_cached_daemon().await;
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
pub async fn restart_daemon(state: State<'_, AppState>) -> Result<DaemonHealthResponse, String> {
    state.mark_daemon_stopped(false);
    if let Some(client) = state.try_daemon().await? {
        let _ = client.shutdown().await;
        state.clear_cached_daemon().await;
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
    let fresh = state.daemon().await?;
    fresh.health().await
}

#[tauri::command]
pub async fn get_daemon_service_status() -> Result<ServiceStatus, String> {
    tokio::task::spawn_blocking(service_status)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn install_daemon_service() -> Result<ServiceStatus, String> {
    tokio::task::spawn_blocking(install_service)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn uninstall_daemon_service() -> Result<ServiceStatus, String> {
    tokio::task::spawn_blocking(uninstall_service)
        .await
        .map_err(|e| e.to_string())?
}

fn read_daemon_log_tail(tail_lines: usize) -> Result<String, String> {
    let path = log_file_path()?;
    if !path.exists() {
        return Ok(String::new());
    }
    let content = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(tail_lines);
    Ok(lines[start..].join("\n"))
}

#[tauri::command]
pub fn open_logs_folder(app: AppHandle) -> Result<String, String> {
    let log_path = log_file_path()?;
    let dir = log_path
        .parent()
        .ok_or_else(|| "Unable to resolve logs directory".to_owned())?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let dir_str = dir.display().to_string();
    app.opener()
        .open_path(&dir_str, None::<&str>)
        .map_err(|e| format!("Failed opening logs folder: {e}"))?;
    Ok(dir_str)
}

#[tauri::command]
pub async fn build_diagnostics_bundle(state: State<'_, AppState>) -> Result<String, String> {
    let health = match state.try_daemon().await? {
        Some(client) => client.health().await.ok(),
        None => None,
    };
    let tail = read_daemon_log_tail(60).unwrap_or_default();
    let mut out = String::new();
    out.push_str(&format!(
        "Telpora Desktop v{}\nOS: {} ({})\n",
        telpora_client::BUILD_VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    if let Some(h) = health {
        out.push_str(&format!(
            "Daemon: v{} (uptime {}s, active tunnels {}/{})\nLog path: {}\n",
            h.version, h.uptime_secs, h.active_tunnels, h.total_tunnels, h.log_path
        ));
    } else {
        out.push_str("Daemon: not running\n");
    }
    if !tail.trim().is_empty() {
        out.push_str("\n--- Recent Daemon Logs ---\n");
        out.push_str(&tail);
        out.push('\n');
    }
    Ok(out)
}

#[tauri::command]
pub async fn get_cli_install_status() -> CliInstallStatus {
    tokio::task::spawn_blocking(check_cli_status)
        .await
        .unwrap_or(CliInstallStatus::BundledMissing)
}

#[tauri::command]
pub async fn install_cli_to_path() -> Result<CliInstallStatus, String> {
    tokio::task::spawn_blocking(|| {
        install_bundled_cli()?;
        Ok(check_cli_status())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn uninstall_cli_from_path() -> Result<CliInstallStatus, String> {
    tokio::task::spawn_blocking(|| {
        uninstall_bundled_cli()?;
        Ok(check_cli_status())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_decoders(state: State<'_, AppState>) -> Result<Vec<DecoderSummary>, String> {
    let daemon = state.daemon().await?;
    daemon.decoders_list().await
}

#[tauri::command]
pub async fn save_custom_decoder(
    state: State<'_, AppState>,
    request: DecoderSaveRequest,
) -> Result<Vec<DecoderSummary>, String> {
    let daemon = state.daemon().await?;
    daemon.decoders_save(&request).await
}

#[tauri::command]
pub async fn delete_custom_decoder(
    state: State<'_, AppState>,
    name: String,
) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.decoders_delete(&name).await
}

#[tauri::command]
pub async fn test_custom_decoder(
    state: State<'_, AppState>,
    request: DecoderTestRequest,
) -> Result<serde_json::Value, String> {
    let daemon = state.daemon().await?;
    daemon.decoders_test(&request).await
}

#[tauri::command]
pub async fn reload_decoders(state: State<'_, AppState>) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.decoders_reload().await
}

#[tauri::command]
pub fn get_desktop_prefs(state: State<'_, AppState>) -> DesktopPrefs {
    state.prefs()
}

#[tauri::command]
pub fn get_platform_info() -> PlatformInfo {
    current_platform_info()
}

#[tauri::command]
pub fn set_window_theme(
    app: AppHandle,
    state: State<'_, AppState>,
    theme: String,
) -> Result<String, String> {
    let pref = normalize_theme_pref(&theme).to_owned();
    let mut prefs = state.prefs();
    if prefs.theme != pref {
        prefs.theme = pref.clone();
        state.save_prefs(prefs)?;
    }
    let resolved = apply_window_theme_and_effects(&app, &pref);
    Ok(resolved.to_owned())
}

#[tauri::command]
pub fn save_desktop_prefs(
    app: AppHandle,
    state: State<'_, AppState>,
    mut prefs: DesktopPrefs,
) -> Result<DesktopPrefs, String> {
    let prev = state.prefs();
    let prev_shortcut = prev.global_shortcut;
    let next_shortcut = prefs.global_shortcut.trim().to_owned();
    prefs.theme = normalize_theme_pref(&prefs.theme).to_owned();
    crate::state::set_crash_reporting_enabled(prefs.crash_reporting);

    if prev_shortcut.trim() != next_shortcut && !is_linux_wayland() {
        let gs = app.global_shortcut();
        let _ = gs.unregister_all();
        if !next_shortcut.is_empty()
            && let Err(err) = gs.register(next_shortcut.as_str())
        {
            if !prev_shortcut.trim().is_empty() {
                let _ = gs.register(prev_shortcut.trim());
            }
            return Err(format!("invalid global shortcut '{next_shortcut}': {err}"));
        }
    }

    let saved = state.save_prefs(prefs)?;
    if saved.theme != prev.theme {
        apply_window_theme_and_effects(&app, &saved.theme);
    }
    Ok(saved)
}

#[tauri::command]
pub fn get_autostart_enabled(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_autostart_enabled(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let mgr = app.autolaunch();
    if enabled {
        mgr.enable().map_err(|e| e.to_string())?;
    } else {
        mgr.disable().map_err(|e| e.to_string())?;
    }
    mgr.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_cli_update(app: AppHandle) -> Result<UpdateCheckResult, String> {
    let app_version = app.package_info().version.to_string();
    check_for_update(&app_version).await
}

#[tauri::command]
pub fn open_main_window(app: AppHandle) {
    show_main_window(&app);
}

#[tauri::command]
pub fn hide_tray_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("tray") {
        let _ = win.hide();
    }
}

#[tauri::command]
pub fn quit_ui_keep_tunnels(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub async fn stop_all_and_quit(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(Some(client)) = state.try_daemon().await {
        let _ = client.tunnels_stop_all().await;
    }
    app.exit(0);
    Ok(())
}
