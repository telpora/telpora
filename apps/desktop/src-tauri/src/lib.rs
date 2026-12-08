//! Telpora Desktop Workbench & Menu Bar Tray Tauri v2 entry library (`D19`).
//!
//! Architecture:
//! - Pure `DaemonClient` frontend to the external `telpora daemon run` (`telporad`) process.
//! - Zero-polling `/v1/events` WebSocket -> Tauri event push bridge (`tunnels://updated`,
//!   `inspector://event`, `inspector://breakpoint-hit`, `profiles://updated`, `daemon://rules-changed`).
//! - Native macOS Vibrancy / Windows Mica-Acrylic + Menu Bar Tray Popover + Bundled CLI Sidecar.

pub mod commands;
pub mod state;
pub mod tray;

use std::time::Duration;

use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use telpora_client::cli_installer::detect_bundled_cli_path;
use telpora_client::daemon::protocol::DaemonEvent;
use telpora_client::inspector::InspectorEvent;
use telpora_client::tunnel::manager::TunnelManagerEvent;

use crate::state::AppState;
use crate::tray::{
    TrayMenuState, setup_tray, show_main_window, toggle_tray_popover, update_tray_tunnel_count,
};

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
            apply_native_window_effects(app.handle());
            setup_window_behaviors(app.handle());
            register_global_shortcut(app.handle());
            spawn_daemon_event_bridge(app.handle().clone());

            // Main window starts hidden (`visible: false`) so `--minimized` autostart never flashes.
            let start_minimized = std::env::args().any(|a| a == "--minimized");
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
            commands::inspector::list_mock_rules,
            commands::inspector::upsert_mock_rule,
            commands::inspector::delete_mock_rule,
            // Stacks & Presets (D20)
            commands::stacks::parse_stack_toml,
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

fn apply_native_window_effects(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        use window_vibrancy::{NSVisualEffectMaterial, apply_vibrancy};
        if let Some(main_win) = app.get_webview_window("main") {
            let _ = apply_vibrancy(&main_win, NSVisualEffectMaterial::Sidebar, None, None);
        }
        if let Some(tray_win) = app.get_webview_window("tray") {
            let _ = apply_vibrancy(&tray_win, NSVisualEffectMaterial::Popover, None, Some(16.0));
        }
    }

    #[cfg(target_os = "windows")]
    {
        use window_vibrancy::{apply_acrylic, apply_mica};
        if let Some(main_win) = app.get_webview_window("main") {
            let _ = apply_mica(&main_win, None);
        }
        if let Some(tray_win) = app.get_webview_window("tray") {
            let _ = apply_acrylic(&tray_win, Some((18, 18, 18, 235)));
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = app;
    }
}

fn setup_window_behaviors(app: &AppHandle) {
    // Auto-hide the Menu Bar Tray popover when it loses focus, and allow it across macOS Spaces.
    if let Some(tray_win) = app.get_webview_window("tray") {
        #[cfg(target_os = "macos")]
        let _ = tray_win.set_visible_on_all_workspaces(true);

        let win_clone = tray_win.clone();
        tray_win.on_window_event(move |event| {
            if let WindowEvent::Focused(false) = event {
                let _ = win_clone.hide();
            }
        });
    }

    // Closing the main window hides it to the Menu Bar Tray (tunnels keep running in telporad!).
    if let Some(main_win) = app.get_webview_window("main") {
        let win_clone = main_win.clone();
        main_win.on_window_event(move |event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = win_clone.hide();
            }
        });
    }
}

fn register_global_shortcut(app: &AppHandle) {
    let shortcut = app
        .try_state::<AppState>()
        .map(|s| s.prefs().global_shortcut)
        .unwrap_or_else(|| "CommandOrControl+Shift+T".to_owned());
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
                        let _ = app.emit(
                            "app://notification",
                            json!({
                                "kind": "disconnect",
                                "title": format!("Tunnel '{name}' disconnected"),
                                "body": reason,
                                "target_id": id,
                            }),
                        );
                        maybe_send_os_notification(
                            &app,
                            "disconnect",
                            &format!("Tunnel '{name}' disconnected"),
                            &reason,
                        );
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
                    DaemonEvent::Inspector(ref insp_evt) => {
                        let _ = app.emit("inspector://event", insp_evt);
                        match insp_evt {
                            InspectorEvent::BreakpointHit { paused } => {
                                let _ = app.emit("inspector://breakpoint-hit", paused);
                                let title =
                                    format!("Breakpoint paused: {} {}", paused.method, paused.path);
                                let body = format!(
                                    "Rule '{}' paused request on {}",
                                    paused.rule_name, paused.scope_key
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
                                maybe_send_os_notification(&app, "breakpoint", &title, &body);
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
                                maybe_send_os_notification(&app, "5xx", &title, &body);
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

fn maybe_send_os_notification(app: &AppHandle, kind: &str, title: &str, body: &str) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let prefs = state.prefs();
    if !prefs.notifications_enabled {
        return;
    }
    let allowed = match kind {
        "5xx" => prefs.notify_5xx,
        "breakpoint" => prefs.notify_breakpoints,
        "disconnect" => prefs.notify_disconnects,
        _ => true,
    };
    if !allowed {
        return;
    }

    // Suppress redundant OS toast if the main Workbench is currently focused.
    if let Some(main_win) = app.get_webview_window("main")
        && main_win.is_focused().unwrap_or(false)
    {
        return;
    }

    let _ = app.notification().builder().title(title).body(body).show();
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
        assert_eq!(prefs.global_shortcut, "CommandOrControl+Shift+T");
    }
}
