//! Native OS notification helper and click-to-focus routing for Telpora Desktop.

use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::{Action, ActionType, NotificationExt};

use crate::state::{AppState, DesktopPrefs};
use crate::tray::show_main_window;

pub const KIND_5XX: &str = "5xx";
pub const KIND_BREAKPOINT: &str = "breakpoint";
pub const KIND_DISCONNECT: &str = "disconnect";
pub const KIND_CLI_ERROR: &str = "cli_error";

/// Returns the platform-appropriate default notification sound identifier.
#[must_use]
fn default_sound_name() -> Option<&'static str> {
    #[cfg(target_os = "macos")]
    {
        Some("NSUserNotificationDefaultSoundName")
    }
    #[cfg(target_os = "windows")]
    {
        Some("Default")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

/// Evaluates whether a background OS notification should be displayed.
#[must_use]
pub fn should_send_notification(prefs: &DesktopPrefs, kind: &str, is_main_focused: bool) -> bool {
    if !prefs.notifications_enabled || is_main_focused {
        return false;
    }
    match kind {
        KIND_5XX => prefs.notify_5xx,
        KIND_BREAKPOINT => prefs.notify_breakpoints,
        KIND_DISCONNECT => prefs.notify_disconnects,
        _ => true,
    }
}

/// Returns the registered `ActionType` identifier for a given notification kind.
#[must_use]
fn action_type_for_kind(kind: &str) -> Option<&'static str> {
    match kind {
        KIND_BREAKPOINT => Some(KIND_BREAKPOINT),
        KIND_5XX => Some(KIND_5XX),
        KIND_DISCONNECT => Some(KIND_DISCONNECT),
        _ => None,
    }
}

/// Formats a concise, branded title and body for OS notifications.
#[must_use]
pub fn format_notification(kind: &str, title: &str, body: &str) -> (String, String) {
    let trimmed_title = title.trim();
    let trimmed_body = body.trim();
    let display_title = match kind {
        KIND_BREAKPOINT if !trimmed_title.starts_with("Breakpoint") => {
            format!("Breakpoint · {trimmed_title}")
        }
        KIND_DISCONNECT if !trimmed_title.starts_with("Disconnected") => {
            format!("Disconnected · {trimmed_title}")
        }
        KIND_CLI_ERROR => trimmed_title.to_owned(),
        _ => trimmed_title.to_owned(),
    };
    (display_title, trimmed_body.to_owned())
}

/// Registers desktop notification action types and the click-to-focus handler.
pub fn setup_notifications(app: &AppHandle) {
    let notifier = app.notification();

    let _ = notifier.register_action_types(vec![
        ActionType::builder(KIND_BREAKPOINT)
            .actions(vec![Action::builder("open", "Inspect Request").build()])
            .build(),
        ActionType::builder(KIND_5XX)
            .actions(vec![Action::builder("open", "View Entry").build()])
            .build(),
        ActionType::builder(KIND_DISCONNECT)
            .actions(vec![Action::builder("open", "Open Tunnels").build()])
            .build(),
    ]);

    let handle = app.clone();
    let _ = notifier.on_action(move |event| {
        show_main_window(&handle);

        let extra = event.notification().map(|n| n.extra());
        let kind = extra
            .and_then(|map| map.get("kind"))
            .and_then(|v| v.as_str());
        let target_id = extra
            .and_then(|map| map.get("target_id"))
            .and_then(|v| v.as_str());

        if let Some(kind) = kind {
            let _ = handle.emit(
                "app://notification-clicked",
                json!({
                    "kind": kind,
                    "target_id": target_id,
                }),
            );
        }
    });
}

/// Sends a background OS notification if allowed by user preferences and focus state.
pub fn send(app: &AppHandle, kind: &str, title: &str, body: &str, target_id: Option<&str>) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let prefs = state.prefs();
    let is_main_focused = app
        .get_webview_window("main")
        .is_some_and(|w| w.is_focused().unwrap_or(false));

    if !should_send_notification(&prefs, kind, is_main_focused) {
        return;
    }

    dispatch(app, kind, title, body, target_id);
}

/// Sends an OS notification for a direct user-triggered action (bypassing focus/toggle suppression).
pub fn send_urgent(app: &AppHandle, kind: &str, title: &str, body: &str) {
    dispatch(app, kind, title, body, None);
}

fn dispatch(app: &AppHandle, kind: &str, title: &str, body: &str, target_id: Option<&str>) {
    let (display_title, display_body) = format_notification(kind, title, body);
    let mut builder = app
        .notification()
        .builder()
        .title(display_title)
        .body(display_body)
        .extra("kind", kind);

    if let Some(id) = target_id {
        builder = builder.extra("target_id", id);
    }
    if let Some(action_type) = action_type_for_kind(kind) {
        builder = builder.action_type_id(action_type);
    }
    if let Some(sound) = default_sound_name() {
        builder = builder.sound(sound);
    }

    let _ = builder.show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppresses_when_disabled_or_focused() {
        let mut prefs = DesktopPrefs::default();
        assert!(should_send_notification(&prefs, KIND_5XX, false));
        assert!(!should_send_notification(&prefs, KIND_5XX, true));

        prefs.notifications_enabled = false;
        assert!(!should_send_notification(&prefs, KIND_5XX, false));
    }

    #[test]
    fn respects_per_kind_toggles() {
        let prefs = DesktopPrefs {
            notify_5xx: false,
            notify_breakpoints: true,
            notify_disconnects: false,
            ..Default::default()
        };

        assert!(!should_send_notification(&prefs, KIND_5XX, false));
        assert!(should_send_notification(&prefs, KIND_BREAKPOINT, false));
        assert!(!should_send_notification(&prefs, KIND_DISCONNECT, false));
    }

    #[test]
    fn formats_titles_concisely_without_duplicating_prefix() {
        let (title, body) = format_notification(KIND_BREAKPOINT, "GET /webhook", "Rule hit");
        assert_eq!(title, "Breakpoint · GET /webhook");
        assert_eq!(body, "Rule hit");

        let (title, _) =
            format_notification(KIND_BREAKPOINT, "Breakpoint · GET /webhook", "Rule hit");
        assert_eq!(title, "Breakpoint · GET /webhook");

        let (title, _) = format_notification(KIND_DISCONNECT, "api", "network reset");
        assert_eq!(title, "Disconnected · api");
    }
}
