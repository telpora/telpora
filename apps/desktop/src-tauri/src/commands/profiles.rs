//! Connections, OAuth 2.1 loopback authentication, workspace switching, and silent MCP provisioning.

use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use telpora_client::daemon::protocol::{ProfileRecord, ProfileSnapshot, WorkspacesResponse};
use telpora_client::discovery::DiscoveryClient;
use telpora_client::keychain::TokenSlot;
use telpora_client::oauth::{OAUTH_CLIENT_DESKTOP, default_cloud_url, run_oauth_loopback_login};
use telpora_client::profile::{Profile, normalize_server_url};
use telpora_protocol::Edition;

use crate::state::AppState;

fn derive_connection_name(server_url: &str, edition: Edition) -> String {
    if edition == Edition::Cloud {
        return "cloud".to_owned();
    }
    let host = server_url
        .split("://")
        .nth(1)
        .unwrap_or(server_url)
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    let sanitized: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = sanitized.trim_matches('-');
    if !trimmed.is_empty() {
        return trimmed.chars().take(48).collect();
    }
    "server".to_owned()
}

fn device_display_name() -> String {
    telpora_client::os_hostname()
        .unwrap_or_else(|| format!("Telpora Desktop ({})", std::env::consts::OS))
}

fn focus_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

#[tauri::command]
pub fn get_default_cloud_url() -> String {
    default_cloud_url()
}

#[tauri::command]
pub async fn cancel_browser_login(state: State<'_, AppState>) -> Result<bool, String> {
    state.cancel_oauth_flow().await;
    Ok(true)
}

#[tauri::command]
pub async fn login_with_browser(
    app: AppHandle,
    state: State<'_, AppState>,
    server_url: Option<String>,
    profile_name: Option<String>,
) -> Result<ProfileSnapshot, String> {
    let raw_url = server_url
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(default_cloud_url);
    let normalized_url = normalize_server_url(&raw_url).map_err(|e| e.to_string())?;

    let disco = DiscoveryClient::new().map_err(|e| e.to_string())?;
    let caps = disco
        .capabilities(&normalized_url)
        .await
        .map_err(|e| format!("Could not reach {normalized_url}: {e}"))?;
    let edition = caps.edition;

    let cancel = state.begin_oauth_flow().await;
    let device_label = device_display_name();
    let app_for_open = app.clone();

    let bundle = run_oauth_loopback_login(
        &normalized_url,
        OAUTH_CLIENT_DESKTOP,
        Some(&device_label),
        cancel,
        move |auth_url| {
            app_for_open
                .opener()
                .open_url(auth_url, None::<&str>)
                .map_err(|e| {
                    telpora_client::Error::DeviceFlow(format!("Failed opening browser: {e}"))
                })
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    let mut store = state.load_profile_store()?;
    let existing_same_url = store
        .list()
        .into_iter()
        .find(|p| p.server_url == normalized_url)
        .cloned();
    let name = profile_name
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| existing_same_url.as_ref().map(|p| p.name.clone()))
        .unwrap_or_else(|| derive_connection_name(&normalized_url, edition));

    let profile = Profile::new(
        &name,
        &normalized_url,
        edition,
        existing_same_url.as_ref().and_then(|p| p.workspace_id),
        existing_same_url
            .as_ref()
            .and_then(|p| p.default_region.clone())
            .or_else(|| {
                if edition == Edition::Cloud {
                    Some("auto".to_owned())
                } else {
                    None
                }
            }),
    )
    .map_err(|e| e.to_string())?;

    let kc = state.open_keychain()?;
    kc.store_bundle(&profile, &bundle)
        .map_err(|e| e.to_string())?;

    store.upsert(profile.clone()).map_err(|e| e.to_string())?;
    store.set_active(&profile.name).map_err(|e| e.to_string())?;
    store.save().map_err(|e| e.to_string())?;

    focus_main_window(&app);
    let _ = app.emit("profiles://updated", &profile.name);

    let daemon = state.daemon().await?;
    daemon.profiles_active().await
}

#[tauri::command]
pub async fn connect_with_token(
    app: AppHandle,
    state: State<'_, AppState>,
    server_url: Option<String>,
    token: String,
    profile_name: Option<String>,
) -> Result<ProfileSnapshot, String> {
    let trimmed_token = token.trim();
    if trimmed_token.is_empty() {
        return Err("API token cannot be empty.".to_owned());
    }
    let raw_url = server_url
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(default_cloud_url);
    let normalized_url = normalize_server_url(&raw_url).map_err(|e| e.to_string())?;

    let disco = DiscoveryClient::new().map_err(|e| e.to_string())?;
    let caps = disco
        .capabilities(&normalized_url)
        .await
        .map_err(|e| format!("Could not reach {normalized_url}: {e}"))?;
    let edition = caps.edition;

    let mut store = state.load_profile_store()?;
    let existing_same_url = store
        .list()
        .into_iter()
        .find(|p| p.server_url == normalized_url)
        .cloned();
    let name = profile_name
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| existing_same_url.as_ref().map(|p| p.name.clone()))
        .unwrap_or_else(|| derive_connection_name(&normalized_url, edition));

    let profile = Profile::new(
        &name,
        &normalized_url,
        edition,
        existing_same_url.as_ref().and_then(|p| p.workspace_id),
        existing_same_url
            .as_ref()
            .and_then(|p| p.default_region.clone())
            .or_else(|| {
                if edition == Edition::Cloud {
                    Some("auto".to_owned())
                } else {
                    None
                }
            }),
    )
    .map_err(|e| e.to_string())?;

    // Verify token before persisting so invalid tokens fail fast with a clear message.
    disco
        .whoami(&profile, trimmed_token)
        .await
        .map_err(|e| format!("Token rejected by server: {e}"))?;

    let kc = state.open_keychain()?;
    kc.store_token(&profile, TokenSlot::Interactive, trimmed_token)
        .map_err(|e| e.to_string())?;

    store.upsert(profile.clone()).map_err(|e| e.to_string())?;
    store.set_active(&profile.name).map_err(|e| e.to_string())?;
    store.save().map_err(|e| e.to_string())?;

    let _ = app.emit("profiles://updated", &profile.name);
    let daemon = state.daemon().await?;
    daemon.profiles_active().await
}

#[tauri::command]
pub async fn list_workspaces(state: State<'_, AppState>) -> Result<WorkspacesResponse, String> {
    let daemon = state.daemon().await?;
    daemon.list_workspaces().await
}

#[tauri::command]
pub async fn switch_workspace(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_name: Option<String>,
    workspace_id: String,
) -> Result<ProfileSnapshot, String> {
    let daemon = state.daemon().await?;
    daemon
        .switch_workspace(profile_name.clone(), workspace_id)
        .await?;
    let _ = app.emit("profiles://updated", profile_name.unwrap_or_default());
    daemon.profiles_active().await
}

#[tauri::command]
pub async fn provision_mcp_token(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_name: Option<String>,
) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    let ok = daemon
        .provision_mcp_token(profile_name.clone(), Some(device_display_name()))
        .await?;
    let _ = app.emit("profiles://updated", profile_name.unwrap_or_default());
    Ok(ok)
}

fn parse_slot(slot: &str) -> Result<TokenSlot, String> {
    match slot.trim().to_ascii_lowercase().as_str() {
        "interactive" | "user" | "server" => Ok(TokenSlot::Interactive),
        "mcp" => Ok(TokenSlot::Mcp),
        other => Err(format!(
            "invalid token slot '{other}' (expected interactive or mcp)"
        )),
    }
}

#[tauri::command]
pub async fn list_profiles(state: State<'_, AppState>) -> Result<Vec<ProfileRecord>, String> {
    let daemon = state.daemon().await?;
    daemon.profiles_list().await
}

#[tauri::command]
pub async fn get_active_profile(state: State<'_, AppState>) -> Result<ProfileSnapshot, String> {
    let daemon = state.daemon().await?;
    daemon.profiles_active().await
}

#[tauri::command]
pub async fn select_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<ProfileSnapshot, String> {
    let daemon = state.daemon().await?;
    let snap = daemon.profiles_select(&name).await?;
    let _ = app.emit("profiles://updated", &name);
    Ok(snap)
}

#[tauri::command]
pub async fn logout_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    let ok = daemon.profiles_logout(&name).await?;
    let _ = app.emit("profiles://updated", &name);
    Ok(ok)
}

#[tauri::command]
pub async fn delete_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    let deleted = daemon.profiles_delete(&name).await?;
    let _ = app.emit("profiles://updated", &name);
    Ok(deleted)
}

#[tauri::command]
pub fn delete_profile_token(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_name: String,
    slot: String,
) -> Result<bool, String> {
    let parsed_slot = parse_slot(&slot)?;
    let store = state.load_profile_store()?;
    let profile = store
        .get(&profile_name)
        .ok_or_else(|| format!("profile '{profile_name}' not found"))?;
    let kc = state.open_keychain()?;
    kc.delete_token(profile, parsed_slot)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("profiles://updated", &profile_name);
    Ok(true)
}
