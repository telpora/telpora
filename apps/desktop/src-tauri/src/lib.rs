//! Telpora Desktop Workbench & Menu Bar Tray Tauri v2 entry library (`D19`).
//!
//! Architecture:
//! - Pure `DaemonClient` frontend to the external `telpora daemon run` (`telporad`) process.
//! - Zero-polling `/v1/events` WebSocket -> Tauri event push bridge (`tunnels://updated`,
//!   `inspector://event`, `inspector://breakpoint-hit`, `profiles://updated`, `daemon://rules-changed`).
//! - Native macOS Vibrancy / Windows Mica-Acrylic + Menu Bar Tray Popover + Bundled CLI Sidecar.

pub mod commands;
pub mod notify;
pub mod state;
pub mod tray;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, Theme, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use telpora_client::cli_installer::detect_bundled_cli_path;
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::daemon_dir;
use telpora_client::daemon::protocol::DaemonEvent;
use telpora_client::inspector::InspectorEvent;
use telpora_client::tunnel::manager::TunnelManagerEvent;

use crate::state::AppState;
use crate::tray::{
    TrayMenuState, setup_tray, show_main_window, toggle_tray_popover, update_tray_tunnel_count,
};

static SUPPORTS_VIBRANCY: AtomicBool = AtomicBool::new(cfg!(target_os = "macos"));

/// Cross-platform UI and OS capability flags reported to the WebView.
#[derive(Debug, Clone, Serialize)]
pub struct PlatformInfo {
    pub os: &'static str,
    pub supports_vibrancy: bool,
    pub global_shortcut_supported: bool,
    pub has_tray_host: bool,
    pub is_wayland: bool,
}

#[must_use]
pub fn is_linux_wayland() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE")
                .is_ok_and(|v| v.trim().eq_ignore_ascii_case("wayland"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[must_use]
pub fn has_system_tray_host() -> bool {
    #[cfg(target_os = "linux")]
    {
        static HAS_TRAY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *HAS_TRAY.get_or_init(|| {
            for svc in [
                "org.kde.StatusNotifierWatcher",
                "org.ayatana.StatusNotifierWatcher",
            ] {
                if let Ok(out) = std::process::Command::new("gdbus")
                    .args([
                        "call",
                        "--session",
                        "--dest",
                        "org.freedesktop.DBus",
                        "--object-path",
                        "/org/freedesktop/DBus",
                        "--method",
                        "org.freedesktop.DBus.NameHasOwner",
                        svc,
                    ])
                    .output()
                    && out.status.success()
                    && String::from_utf8_lossy(&out.stdout).contains("true")
                {
                    return true;
                }
            }
            false
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

#[must_use]
pub fn current_platform_info() -> PlatformInfo {
    let wayland = is_linux_wayland();
    PlatformInfo {
        os: std::env::consts::OS,
        supports_vibrancy: SUPPORTS_VIBRANCY.load(Ordering::Relaxed),
        global_shortcut_supported: !wayland,
        has_tray_host: has_system_tray_host(),
        is_wayland: wayland,
    }
}

/// Spawns external `telporad` invisibly and exits (used by Windows logon HKCU Run `--spawn-daemon`).
pub fn spawn_daemon_headless() {
    let Ok(dir) = daemon_dir() else {
        return;
    };
    let bundled = detect_bundled_cli_path();
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let _ = rt.block_on(DaemonClient::ensure_running_in(&dir, bundled.as_deref()));
}

/// Runs the Tauri v2 Desktop application.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = AppState::new();
    app_state.set_bundled_cli_path(detect_bundled_cli_path());

    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        show_main_window(app);
    }));

    builder
        .manage(app_state)
        .manage(TrayMenuState::default())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_tray_popover(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            setup_tray(app.handle())?;
            notify::setup_notifications(app.handle());
            let initial_theme = app
                .try_state::<AppState>()
                .map(|s| s.prefs().theme)
                .unwrap_or_else(|| "system".to_owned());
            apply_window_theme_and_effects(app.handle(), &initial_theme);
            setup_window_behaviors(app.handle());
            register_global_shortcut(app.handle());
            spawn_daemon_event_bridge(app.handle().clone());

            // Main window starts hidden (`visible: false`) so `--minimized` autostart never flashes.
            // On Linux desktops with no tray watcher (vanilla GNOME), never stay invisible at startup.
            let start_minimized =
                std::env::args().any(|a| a == "--minimized") && has_system_tray_host();
            if !start_minimized {
                show_main_window(app.handle());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Tunnels
            commands::tunnels::list_tunnels,
            commands::tunnels::start_http_tunnel,
            commands::tunnels::start_tcp_tunnel,
            commands::tunnels::start_static_folder_tunnel,
            commands::tunnels::stop_tunnel,
            commands::tunnels::stop_all_tunnels,
            commands::tunnels::discover_local_services,
            commands::tunnels::render_tunnel_qr,
            commands::tunnels::list_dismissed_proxy_warnings,
            commands::tunnels::dismiss_proxy_warning,
            commands::tunnels::reset_dismissed_proxy_warnings,
            commands::tunnels::list_saved_targets,
            commands::tunnels::save_target,
            commands::tunnels::delete_saved_target,
            commands::tunnels::start_saved_target,
            // Inspector, Breakpoints, Mocks
            commands::inspector::list_inspector_entries,
            commands::inspector::get_inspector_entry,
            commands::inspector::clear_inspector_entries,
            commands::inspector::replay_inspector_entry,
            commands::inspector::replay_inspector_modified,
            commands::inspector::export_inspector_entry,
            commands::inspector::diff_inspector_entries,
            commands::inspector::get_inspector_stats,
            commands::inspector::get_paused_captures,
            commands::inspector::set_capture_paused,
            commands::inspector::list_breakpoint_rules,
            commands::inspector::upsert_breakpoint_rule,
            commands::inspector::delete_breakpoint_rule,
            commands::inspector::list_paused_requests,
            commands::inspector::resolve_paused_request,
            commands::inspector::get_breakpoints_global_status,
            commands::inspector::set_breakpoints_global_status,
            commands::inspector::preview_breakpoint_rule,
            commands::inspector::reset_breakpoint_hits,
            commands::inspector::resolve_all_paused_requests,
            commands::inspector::list_mock_rules,
            commands::inspector::upsert_mock_rule,
            commands::inspector::delete_mock_rule,
            // Stacks & Presets (D20)
            commands::stacks::parse_stack_toml,
            commands::stacks::validate_toml,
            commands::stacks::format_stack_toml,
            commands::stacks::load_stack_file,
            commands::stacks::save_stack_file,
            commands::stacks::start_stack,
            commands::stacks::list_saved_stacks,
            commands::stacks::save_stack,
            commands::stacks::link_stack_file,
            commands::stacks::detect_folder_stack,
            commands::stacks::delete_saved_stack,
            commands::stacks::start_saved_stack,
            commands::stacks::stop_saved_stack,
            commands::stacks::probe_stack_health,
            commands::stacks::get_stack_env,
            commands::stacks::list_presets,
            commands::stacks::save_preset,
            commands::stacks::delete_preset,
            // Profiles & Auth (D22 OAuth 2.1 + Workspaces)
            commands::profiles::get_default_cloud_url,
            commands::profiles::login_with_browser,
            commands::profiles::cancel_browser_login,
            commands::profiles::connect_with_token,
            commands::profiles::list_workspaces,
            commands::profiles::switch_workspace,
            commands::profiles::provision_mcp_token,
            commands::profiles::list_profiles,
            commands::profiles::get_active_profile,
            commands::profiles::select_profile,
            commands::profiles::logout_profile,
            commands::profiles::delete_profile,
            commands::profiles::delete_profile_token,
            // Cloud & Server Resources
            commands::cloud::list_regions,
            commands::cloud::list_subdomains,
            commands::cloud::reserve_subdomain,
            commands::cloud::delete_subdomain,
            commands::cloud::list_domains,
            commands::cloud::add_domain,
            commands::cloud::verify_domain,
            commands::cloud::delete_domain,
            commands::cloud::list_tcp_ports,
            commands::cloud::reserve_tcp_port,
            commands::cloud::delete_tcp_port,
            commands::cloud::list_inbox,
            commands::cloud::replay_inbox,
            // BYOK AI Copilot
            commands::ai::get_ai_copilot_config,
            commands::ai::save_ai_copilot_config,
            commands::ai::test_ai_copilot_connection,
            commands::ai::ai_explain_entry,
            commands::ai::ai_generate_mock,
            commands::ai::ai_generate_decoder,
            commands::ai::ai_generate_stack,
            // MCP & AI Clients
            commands::mcp::get_mcp_policy,
            commands::mcp::confirm_mcp_port,
            commands::mcp::revoke_mcp_port,
            commands::mcp::detect_ai_clients,
            commands::mcp::install_ai_client_mcp,
            commands::mcp::uninstall_ai_client_mcp,
            commands::mcp::get_agent_skill_status,
            commands::mcp::install_agent_skill,
            // System, Daemon, CLI Installer, Decoders
            commands::system::get_daemon_health,
            commands::system::ensure_daemon_running,
            commands::system::stop_daemon,
            commands::system::restart_daemon,
            commands::system::get_daemon_service_status,
            commands::system::install_daemon_service,
            commands::system::uninstall_daemon_service,
            commands::system::open_logs_folder,
            commands::system::build_diagnostics_bundle,
            commands::system::get_cli_install_status,
            commands::system::install_cli_to_path,
            commands::system::uninstall_cli_from_path,
            commands::system::list_decoders,
            commands::system::save_custom_decoder,
            commands::system::delete_custom_decoder,
            commands::system::test_custom_decoder,
            commands::system::reload_decoders,
            commands::system::get_desktop_prefs,
            commands::system::save_desktop_prefs,
            commands::system::get_platform_info,
            commands::system::set_window_theme,
            commands::system::get_autostart_enabled,
            commands::system::set_autostart_enabled,
            commands::system::check_cli_update,
            commands::system::open_main_window,
            commands::system::hide_tray_window,
            commands::system::quit_ui_keep_tunnels,
            commands::system::stop_all_and_quit,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Telpora Desktop");
}

/// Normalizes a theme preference string to `"system" | "light" | "dark"`.
#[must_use]
pub fn normalize_theme_pref(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "light" => "light",
        "dark" => "dark",
        _ => "system",
    }
}

/// Applies the selected theme (`system` | `light` | `dark`) and native window surfaces
/// across both `"main"` and `"tray"` windows, returning the resolved `"light" | "dark"` string.
pub fn apply_window_theme_and_effects(app: &AppHandle, theme_pref: &str) -> &'static str {
    apply_theme_impl(app, theme_pref, true, None)
}

fn apply_theme_impl(
    app: &AppHandle,
    theme_pref: &str,
    apply_native_theme: bool,
    resolved_override: Option<Theme>,
) -> &'static str {
    let pref = normalize_theme_pref(theme_pref);
    let tauri_theme = match pref {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    };

    if apply_native_theme {
        if let Some(main_win) = app.get_webview_window("main") {
            let _ = main_win.set_theme(tauri_theme);
        }
        if let Some(tray_win) = app.get_webview_window("tray") {
            let _ = tray_win.set_theme(tauri_theme);
        }
    }

    let is_dark = match pref {
        "dark" => true,
        "light" => false,
        _ => resolved_override
            .or_else(|| app.get_webview_window("main").and_then(|w| w.theme().ok()))
            .map(|t| t == Theme::Dark)
            .unwrap_or(true),
    };

    #[cfg(target_os = "macos")]
    {
        use window_vibrancy::{NSVisualEffectMaterial, apply_vibrancy};
        SUPPORTS_VIBRANCY.store(true, Ordering::Relaxed);
        if let Some(main_win) = app.get_webview_window("main") {
            let _ = apply_vibrancy(&main_win, NSVisualEffectMaterial::Sidebar, None, None);
        }
        if let Some(tray_win) = app.get_webview_window("tray") {
            let _ = apply_vibrancy(&tray_win, NSVisualEffectMaterial::Popover, None, Some(16.0));
        }
    }

    #[cfg(target_os = "windows")]
    {
        use tauri::window::Color;
        use window_vibrancy::{apply_acrylic, apply_mica};

        if let Some(main_win) = app.get_webview_window("main") {
            let mica_ok = apply_mica(&main_win, Some(is_dark)).is_ok();
            SUPPORTS_VIBRANCY.store(mica_ok, Ordering::Relaxed);
            if !mica_ok {
                let bg = if is_dark {
                    Color(16, 16, 16, 255)
                } else {
                    Color(249, 249, 249, 255)
                };
                let _ = main_win.set_background_color(Some(bg));
            } else {
                let _ = main_win.set_background_color(None);
            }
        }
        if let Some(tray_win) = app.get_webview_window("tray") {
            let tint = if is_dark {
                Some((18, 18, 18, 235))
            } else {
                Some((248, 248, 246, 238))
            };
            if apply_acrylic(&tray_win, tint).is_err() {
                let bg = if is_dark {
                    Color(24, 24, 24, 255)
                } else {
                    Color(249, 249, 249, 255)
                };
                let _ = tray_win.set_background_color(Some(bg));
            }
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        SUPPORTS_VIBRANCY.store(false, Ordering::Relaxed);
        let _ = app;
    }

    let resolved = if is_dark { "dark" } else { "light" };
    let _ = app.emit(
        "theme://changed",
        json!({
            "preference": pref,
            "resolved": resolved,
            "supportsVibrancy": SUPPORTS_VIBRANCY.load(Ordering::Relaxed),
        }),
    );
    resolved
}

fn setup_window_behaviors(app: &AppHandle) {
    // Auto-hide the Menu Bar Tray popover when it loses focus (with brief show grace period
    // for GTK AppIndicator menu teardown & tray click debounce), and allow across macOS Spaces.
    if let Some(tray_win) = app.get_webview_window("tray") {
        #[cfg(target_os = "macos")]
        let _ = tray_win.set_visible_on_all_workspaces(true);

        let win_clone = tray_win.clone();
        let app_handle = app.clone();
        tray_win.on_window_event(move |event| {
            if let WindowEvent::Focused(false) = event {
                let recently_shown = app_handle
                    .try_state::<TrayMenuState>()
                    .and_then(|s| s.last_shown_at.lock().ok().and_then(|g| *g))
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(260));
                if !recently_shown {
                    if let Some(s) = app_handle.try_state::<TrayMenuState>()
                        && let Ok(mut g) = s.last_blur_hidden_at.lock()
                    {
                        *g = Some(Instant::now());
                    }
                    let _ = win_clone.hide();
                }
            }
        });
    }

    // Closing the main window hides to tray when a tray host exists (or quits UI gracefully
    // on vanilla GNOME without AppIndicator so the app never becomes unreachable).
    // Also react to live OS Light/Dark transitions when theme preference is "system".
    if let Some(main_win) = app.get_webview_window("main") {
        let win_clone = main_win.clone();
        let app_handle = app.clone();
        main_win.on_window_event(move |event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                if has_system_tray_host() {
                    api.prevent_close();
                    let _ = win_clone.hide();
                } else {
                    api.prevent_close();
                    app_handle.exit(0);
                }
            }
            WindowEvent::ThemeChanged(new_theme) => {
                use std::sync::atomic::AtomicU8;
                static LAST_SYSTEM_DARK: AtomicU8 = AtomicU8::new(255);

                let pref = app_handle
                    .try_state::<AppState>()
                    .map(|s| s.prefs().theme)
                    .unwrap_or_else(|| "system".to_owned());
                if normalize_theme_pref(&pref) == "system" {
                    let next_val = u8::from(*new_theme == Theme::Dark);
                    if LAST_SYSTEM_DARK.swap(next_val, Ordering::Relaxed) != next_val {
                        // Refresh platform surfaces & notify WebViews without calling `set_theme`,
                        // otherwise GTK re-emits `ThemeChanged` in an infinite synchronous loop.
                        apply_theme_impl(&app_handle, "system", false, Some(*new_theme));
                    }
                }
            }
            _ => {}
        });
    }
}

fn register_global_shortcut(app: &AppHandle) {
    if is_linux_wayland() {
        return;
    }
    let shortcut = app
        .try_state::<AppState>()
        .map(|s| s.prefs().global_shortcut)
        .unwrap_or_else(|| "Alt+Shift+T".to_owned());
    if !shortcut.trim().is_empty() {
        let _ = app.global_shortcut().register(shortcut.as_str());
    }
}

/// Long-lived zero-polling `/v1/events` WebSocket bridge pushing live `telporad` updates
/// directly to both the Main Workbench and Menu Bar Tray WebViews + smart OS notifications.
fn spawn_daemon_event_bridge(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut backoff = Duration::from_millis(500);
        loop {
            let Some(state) = app.try_state::<AppState>() else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };

            if state.is_daemon_stopped() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }

            let Ok(daemon) = state.daemon().await else {
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(5));
                continue;
            };

            backoff = Duration::from_millis(500);

            if let Ok(tunnels) = daemon.tunnels_list().await {
                update_tray_tunnel_count(&app, tunnels.len());
                let _ = app.emit("tunnels://updated", &tunnels);
            }

            let Ok(mut rx) = daemon.subscribe_events().await else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };

            while let Some(evt) = rx.recv().await {
                match evt {
                    DaemonEvent::Tunnel(TunnelManagerEvent::Updated { tunnels }) => {
                        update_tray_tunnel_count(&app, tunnels.len());
                        let _ = app.emit("tunnels://updated", &tunnels);
                    }
                    DaemonEvent::Tunnel(TunnelManagerEvent::Disconnected { id, name, reason }) => {
                        if reason != "stopped" {
                            let _ = app.emit(
                                "app://notification",
                                json!({
                                    "kind": "disconnect",
                                    "title": format!("Tunnel '{name}' disconnected"),
                                    "body": reason,
                                    "target_id": id,
                                }),
                            );
                            notify::send(
                                &app,
                                notify::KIND_DISCONNECT,
                                &format!("Tunnel '{name}'"),
                                &reason,
                                Some(&id),
                            );
                        }
                    }
                    DaemonEvent::Tunnel(TunnelManagerEvent::Error { id, name, message }) => {
                        let _ = app.emit(
                            "app://notification",
                            json!({
                                "kind": "error",
                                "title": format!("Tunnel '{name}' error"),
                                "body": message,
                                "target_id": id,
                            }),
                        );
                    }
                    DaemonEvent::Tunnel(TunnelManagerEvent::ProxyWarning(warning)) => {
                        let _ = app.emit("proxy://warning", &warning);
                    }
                    DaemonEvent::Inspector(ref insp_evt) => {
                        let _ = app.emit("inspector://event", insp_evt);
                        match insp_evt {
                            InspectorEvent::BreakpointHit { paused } => {
                                let _ = app.emit("inspector://breakpoint-hit", paused);
                                let phase_label = match paused.phase {
                                    telpora_client::inspector::breakpoints::BreakpointPhase::Response => {
                                        if let Some(code) = paused.response_status {
                                            format!("Response {code} paused")
                                        } else {
                                            "Response paused".to_owned()
                                        }
                                    }
                                    telpora_client::inspector::breakpoints::BreakpointPhase::WebSocket => {
                                        "WebSocket frame paused".to_owned()
                                    }
                                    _ => "Request paused".to_owned(),
                                };
                                let title =
                                    format!("{phase_label}: {} {}", paused.method, paused.path);
                                let target_label = paused
                                    .tunnel_name
                                    .as_deref()
                                    .or(paused.host.as_deref())
                                    .unwrap_or("active tunnel");
                                let body = format!(
                                    "Rule '{}' paused traffic on {}",
                                    paused.rule_name, target_label
                                );
                                let _ = app.emit(
                                    "app://notification",
                                    json!({
                                        "kind": "breakpoint",
                                        "title": title,
                                        "body": body,
                                        "target_id": paused.id,
                                    }),
                                );
                                notify::send(
                                    &app,
                                    notify::KIND_BREAKPOINT,
                                    &title,
                                    &body,
                                    Some(&paused.id),
                                );
                            }
                            InspectorEvent::EntryRecorded { entry } if entry.status >= 500 => {
                                let title = format!(
                                    "HTTP {} on {} {}",
                                    entry.status, entry.method, entry.path
                                );
                                let body = format!(
                                    "Local upstream returned {} ({}ms)",
                                    entry.status, entry.duration_ms
                                );
                                let _ = app.emit(
                                    "app://notification",
                                    json!({
                                        "kind": "5xx",
                                        "title": title,
                                        "body": body,
                                        "target_id": entry.id,
                                    }),
                                );
                                let entry_id = entry.id.to_string();
                                notify::send(
                                    &app,
                                    notify::KIND_5XX,
                                    &title,
                                    &body,
                                    Some(&entry_id),
                                );
                            }
                            _ => {}
                        }
                    }
                    DaemonEvent::ProfileChanged { active_profile } => {
                        let _ = app.emit("profiles://updated", active_profile);
                    }
                    DaemonEvent::RulesChanged => {
                        let _ = app.emit("daemon://rules-changed", true);
                    }
                    DaemonEvent::StacksChanged => {
                        let _ = app.emit("stacks://updated", true);
                    }
                    DaemonEvent::PresetsChanged => {
                        let _ = app.emit("presets://updated", true);
                    }
                    DaemonEvent::TargetsChanged => {
                        let _ = app.emit("targets://updated", true);
                    }
                    DaemonEvent::Shutdown => {
                        state.clear_cached_daemon().await;
                        update_tray_tunnel_count(&app, 0);
                        break;
                    }
                }
            }

            tokio::time::sleep(Duration::from_millis(600)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::state::DesktopPrefs;

    #[test]
    fn desktop_prefs_default_is_sane() {
        let prefs = DesktopPrefs::default();
        assert!(prefs.notifications_enabled);
        assert!(prefs.notify_5xx);
        assert!(prefs.notify_breakpoints);
        assert_eq!(prefs.global_shortcut, "Alt+Shift+T");
    }
}
