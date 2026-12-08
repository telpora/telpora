//! Native Menu Bar / System Tray icon, positioned floating popover (`tray.html`),
//! and right-click quick-actions menu.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Rect, Wry};
#[cfg(target_os = "macos")]
use tauri::{LogicalPosition, LogicalSize, Monitor, WebviewWindow};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_positioner::{Position, WindowExt};
use telpora_client::cli_installer::install_bundled_cli;

use crate::state::AppState;

const TRAY_ID: &str = "telpora-tray";
const MENU_OPEN: &str = "tray_open";
#[cfg(target_os = "linux")]
const MENU_POPOVER: &str = "tray_popover";
const MENU_STATUS: &str = "tray_status";
const MENU_STOP_ALL: &str = "tray_stop_all";
const MENU_INSTALL_CLI: &str = "tray_install_cli";
const MENU_QUIT_UI: &str = "tray_quit_ui";
const MENU_STOP_QUIT: &str = "tray_stop_quit";

/// Managed holder for dynamic tray menu state, latest tray rect, and blur/click debounce.
#[derive(Default)]
pub struct TrayMenuState {
    pub status_item: Mutex<Option<MenuItem<Wry>>>,
    pub last_rect: Mutex<Option<Rect>>,
    pub last_shown_at: Mutex<Option<Instant>>,
    pub last_blur_hidden_at: Mutex<Option<Instant>>,
}

/// Initializes the Menu Bar Tray icon, popover positioning, and context menu.
pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open_item = MenuItem::with_id(app, MENU_OPEN, "Open Workbench", true, None::<&str>)?;
    #[cfg(target_os = "linux")]
    let popover_item =
        MenuItem::with_id(app, MENU_POPOVER, "Quick Tray Popover", true, None::<&str>)?;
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

    #[cfg(target_os = "linux")]
    let menu = Menu::with_items(
        app,
        &[
            &open_item,
            &popover_item,
            &status_item,
            &sep1,
            &stop_all,
            &install_cli,
            &sep2,
            &quit_ui,
            &stop_quit,
        ],
    )?;
    #[cfg(not(target_os = "linux"))]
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

    #[cfg(target_os = "macos")]
    let icon = Image::from_bytes(include_bytes!("../icons/tray-icon.png"))?;
    #[cfg(not(target_os = "macos"))]
    let icon = Image::from_bytes(include_bytes!("../icons/tray-icon-color.png"))?;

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
                #[cfg(target_os = "linux")]
                MENU_POPOVER => toggle_tray_popover(&handle),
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
                    let handle_task = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        let res = tauri::async_runtime::spawn_blocking(install_bundled_cli).await;
                        match res {
                            Ok(Ok(_path)) => {
                                show_main_window(&handle_task);
                                let _ = handle_task.emit("cli://installed", true);
                            }
                            Ok(Err(err)) => {
                                let _ = handle_task
                                    .notification()
                                    .builder()
                                    .title("Telpora CLI Install Failed")
                                    .body(&err)
                                    .show();
                                show_main_window(&handle_task);
                            }
                            Err(err) => {
                                let _ = handle_task
                                    .notification()
                                    .builder()
                                    .title("Telpora CLI Install Failed")
                                    .body(err.to_string())
                                    .show();
                            }
                        }
                    });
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
            match &event {
                TrayIconEvent::Click { rect, .. }
                | TrayIconEvent::Enter { rect, .. }
                | TrayIconEvent::Move { rect, .. } => {
                    if let Some(tray_state) = tray.app_handle().try_state::<TrayMenuState>()
                        && let Ok(mut guard) = tray_state.last_rect.lock()
                    {
                        *guard = Some(*rect);
                    }
                }
                _ => {}
            }
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                toggle_tray_popover_inner(tray.app_handle(), Some(rect), true);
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
    let cached_rect = app
        .try_state::<TrayMenuState>()
        .and_then(|s| s.last_rect.lock().ok().and_then(|g| *g));
    toggle_tray_popover_inner(app, cached_rect, false);
}

fn toggle_tray_popover_inner(app: &AppHandle, click_rect: Option<Rect>, from_tray_click: bool) {
    let Some(win) = app.get_webview_window("tray") else {
        show_main_window(app);
        return;
    };

    if win.is_visible().unwrap_or(false) {
        let _ = win.hide();
        return;
    }

    // Prevent blur-on-mousedown -> re-open-on-mouseup flicker loop when clicking the tray icon
    // to dismiss the currently open popover.
    if from_tray_click
        && let Some(tray_state) = app.try_state::<TrayMenuState>()
        && let Ok(mut guard) = tray_state.last_blur_hidden_at.lock()
        && let Some(hidden_at) = guard.take()
        && hidden_at.elapsed() < Duration::from_millis(260)
    {
        return;
    }

    #[cfg(target_os = "macos")]
    position_tray_popover_macos(&win, click_rect);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = click_rect;
        if win.move_window_constrained(Position::TrayCenter).is_err() {
            let _ = win.center();
        }
    }

    if let Some(tray_state) = app.try_state::<TrayMenuState>()
        && let Ok(mut guard) = tray_state.last_shown_at.lock()
    {
        *guard = Some(Instant::now());
    }
    let _ = win.show();
    let _ = win.set_focus();
    let _ = app.emit("tray://opened", true);
}

/// Computes the tray popover position purely in macOS global logical coordinates so mixed-DPI
/// external displays never mis-scale offsets or let the popover spill across monitor edges.
#[cfg(target_os = "macos")]
fn position_tray_popover_macos(win: &WebviewWindow, click_rect: Option<Rect>) {
    let monitors = win.available_monitors().unwrap_or_default();
    let primary = win.primary_monitor().ok().flatten();
    let primary_scale = primary.as_ref().map(|m| m.scale_factor()).unwrap_or(1.0);

    // `cursor_position()` returns AppKit logical coords scaled by `primary_monitor.scale_factor()`.
    let cursor_logical = win
        .cursor_position()
        .ok()
        .map(|p| p.to_logical::<f64>(primary_scale));

    let target_monitor: Option<Monitor> = cursor_logical
        .and_then(|c| pick_monitor_for_logical_point(&monitors, c))
        .or(primary);

    let Some(monitor) = target_monitor else {
        let _ = win.move_window_constrained(Position::TrayBottomCenter);
        return;
    };

    let target_scale = monitor.scale_factor();
    let m_pos = monitor.position().to_logical::<f64>(target_scale);
    let m_size = monitor.size().to_logical::<f64>(target_scale);

    let win_scale = win.scale_factor().unwrap_or(1.0);
    let win_size = win
        .outer_size()
        .map(|s| s.to_logical::<f64>(win_scale))
        .unwrap_or_else(|_| LogicalSize::new(384.0, 564.0));

    let margin = 8.0_f64;

    let (raw_x, raw_y) = match click_rect {
        Some(rect) => {
            let icon_pos = rect.position.to_logical::<f64>(target_scale);
            let icon_size = rect.size.to_logical::<f64>(target_scale);
            // Guard against stale hover rects from another monitor when invoked via global shortcut.
            let same_monitor_horiz =
                icon_pos.x >= m_pos.x - 16.0 && icon_pos.x <= m_pos.x + m_size.width + 16.0;
            if same_monitor_horiz {
                (
                    icon_pos.x + (icon_size.width / 2.0) - (win_size.width / 2.0),
                    icon_pos.y + icon_size.height + 4.0,
                )
            } else {
                (
                    m_pos.x + m_size.width - win_size.width - 12.0,
                    m_pos.y + 36.0,
                )
            }
        }
        None => (
            m_pos.x + m_size.width - win_size.width - 12.0,
            m_pos.y + 36.0,
        ),
    };

    let min_x = m_pos.x + margin;
    let max_x = (m_pos.x + m_size.width - win_size.width - margin).max(min_x);
    let clamped_x = raw_x.clamp(min_x, max_x);

    let min_y = m_pos.y + margin;
    let max_y = (m_pos.y + m_size.height - win_size.height - margin).max(min_y);
    let clamped_y = raw_y.clamp(min_y, max_y);

    let _ = win.set_position(LogicalPosition::new(clamped_x, clamped_y));
}

#[cfg(target_os = "macos")]
fn pick_monitor_for_logical_point(
    monitors: &[Monitor],
    point: LogicalPosition<f64>,
) -> Option<Monitor> {
    if let Some(exact) = monitors.iter().find(|m| {
        let scale = m.scale_factor();
        let pos = m.position().to_logical::<f64>(scale);
        let size = m.size().to_logical::<f64>(scale);
        point.x >= pos.x
            && point.x < pos.x + size.width
            && point.y >= pos.y
            && point.y < pos.y + size.height
    }) {
        return Some(exact.clone());
    }

    monitors
        .iter()
        .min_by(|a, b| {
            let dist = |m: &Monitor| {
                let scale = m.scale_factor();
                let pos = m.position().to_logical::<f64>(scale);
                let size = m.size().to_logical::<f64>(scale);
                let cx = point.x.clamp(pos.x, pos.x + size.width);
                let cy = point.y.clamp(pos.y, pos.y + size.height);
                (point.x - cx).powi(2) + (point.y - cy).powi(2)
            };
            dist(a)
                .partial_cmp(&dist(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .cloned()
}
