//! Native Menu Bar / System Tray icon, positioned floating popover (`tray.html`),
//! and right-click quick-actions menu.

use std::sync::Mutex;

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_positioner::{Position, WindowExt};
use telpora_client::cli_installer::install_bundled_cli;

use crate::state::AppState;

const TRAY_ID: &str = "telpora-tray";
const MENU_OPEN: &str = "tray_open";
const MENU_STATUS: &str = "tray_status";
const MENU_STOP_ALL: &str = "tray_stop_all";
const MENU_INSTALL_CLI: &str = "tray_install_cli";
const MENU_QUIT_UI: &str = "tray_quit_ui";
const MENU_STOP_QUIT: &str = "tray_stop_quit";

/// Managed holder for the dynamic "Active Tunnels: N" tray menu item.
pub struct TrayMenuState {
    pub status_item: Mutex<Option<MenuItem<Wry>>>,
}

impl Default for TrayMenuState {
    fn default() -> Self {
        Self {
            status_item: Mutex::new(None),
        }
    }
}

/// Initializes the Menu Bar Tray icon, popover positioning, and context menu.
pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open_item = MenuItem::with_id(app, MENU_OPEN, "Open Workbench", true, None::<&str>)?;
    let status_item =
        MenuItem::with_id(app, MENU_STATUS, "Active Tunnels: 0", false, None::<&str>)?;
    let stop_all = MenuItem::with_id(app, MENU_STOP_ALL, "Stop All Tunnels", true, None::<&str>)?;
    let install_cli = MenuItem::with_id(
        app,
        MENU_INSTALL_CLI,
        "Install CLI in PATH",
        true,
        None::<&str>,
    )?;
    let quit_ui = MenuItem::with_id(
        app,
        MENU_QUIT_UI,
        "Quit UI (Keep Tunnels Running)",
        true,
        None::<&str>,
    )?;
    let stop_quit = MenuItem::with_id(app, MENU_STOP_QUIT, "Stop All & Quit", true, None::<&str>)?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;

    let menu = Menu::with_items(
        app,
        &[
            &open_item,
            &status_item,
            &sep1,
            &stop_all,
            &install_cli,
            &sep2,
            &quit_ui,
            &stop_quit,
        ],
    )?;

    if let Some(tray_state) = app.try_state::<TrayMenuState>()
        && let Ok(mut guard) = tray_state.status_item.lock()
    {
        *guard = Some(status_item);
    }

    let icon = Image::from_bytes(include_bytes!("../icons/tray-icon.png"))?;

    let builder = TrayIconBuilder::with_id(TRAY_ID);
    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(icon);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(icon);

    builder
        .tooltip("Telpora — Local Tunneling & Inspector")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref().to_owned();
            let handle = app.clone();
            match id.as_str() {
                MENU_OPEN => show_main_window(&handle),
                MENU_STOP_ALL => {
                    tauri::async_runtime::spawn(async move {
                        if let Some(state) = handle.try_state::<AppState>()
                            && let Ok(Some(daemon)) = state.try_daemon().await
                        {
                            let _ = daemon.tunnels_stop_all().await;
                        }
                    });
                }
                MENU_INSTALL_CLI => {
                    let _ = install_bundled_cli();
                    show_main_window(&handle);
                }
                MENU_QUIT_UI => {
                    // External `telporad` keeps running untouched!
                    handle.exit(0);
                }
                MENU_STOP_QUIT => {
                    tauri::async_runtime::spawn(async move {
                        if let Some(state) = handle.try_state::<AppState>()
                            && let Ok(Some(daemon)) = state.try_daemon().await
                        {
                            let _ = daemon.tunnels_stop_all().await;
                        }
                        handle.exit(0);
                    });
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            tauri_plugin_positioner::on_tray_event(tray.app_handle(), &event);
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_tray_popover(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

/// Updates the Menu Bar tray label and tooltip whenever active tunnel count changes.
pub fn update_tray_tunnel_count(app: &AppHandle, active_count: usize) {
    if let Some(tray_state) = app.try_state::<TrayMenuState>()
        && let Ok(guard) = tray_state.status_item.lock()
        && let Some(ref item) = *guard
    {
        let _ = item.set_text(format!("Active Tunnels: {active_count}"));
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let tooltip = if active_count == 0 {
            "Telpora — Idle".to_owned()
        } else {
            format!("Telpora — {active_count} active tunnel(s)")
        };
        let _ = tray.set_tooltip(Some(&tooltip));
    }
}

/// Shows and focuses the main Workbench window.
pub fn show_main_window(app: &AppHandle) {
    if let Some(tray_win) = app.get_webview_window("tray") {
        let _ = tray_win.hide();
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = app.emit("tray://opened", true);
    }
}

/// Toggles the positioned Menu Bar Tray popover window (`tray.html`).
pub fn toggle_tray_popover(app: &AppHandle) {
    let Some(win) = app.get_webview_window("tray") else {
        show_main_window(app);
        return;
    };

    if win.is_visible().unwrap_or(false) {
        let _ = win.hide();
    } else {
        #[cfg(target_os = "macos")]
        let _ = win.move_window(Position::TrayBottomCenter);
        #[cfg(not(target_os = "macos"))]
        let _ = win.move_window(Position::TrayCenter);
        let _ = win.show();
        let _ = win.set_focus();
        let _ = app.emit("tray://opened", true);
    }
}
