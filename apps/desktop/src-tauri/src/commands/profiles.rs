//! Profile management, isolated Keychain token slots, and RFC 8628 Device Flow commands.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use telpora_client::daemon::protocol::{ProfileRecord, ProfileSnapshot, SaveProfileRequest};
use telpora_client::discovery::{DeviceCodeResponse, DevicePollStatus, DiscoveryClient};
use telpora_client::keychain::{Keychain, TokenSlot};

use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenStatusView {
    pub profile: String,
    pub slot: String,
    pub configured: bool,
    pub masked: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevicePollView {
    pub status: String,
    pub token_stored: bool,
    pub scopes: Vec<String>,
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
pub async fn save_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    request: SaveProfileRequest,
) -> Result<ProfileRecord, String> {
    let daemon = state.daemon().await?;
    let saved = daemon.profiles_save(&request).await?;
    let _ = app.emit("profiles://updated", &saved.name);
    Ok(saved)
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
pub fn store_profile_token(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_name: String,
    slot: String,
    token: String,
) -> Result<TokenStatusView, String> {
    let parsed_slot = parse_slot(&slot)?;
    let store = state.load_profile_store()?;
    let profile = store
        .get(&profile_name)
        .ok_or_else(|| format!("profile '{profile_name}' not found"))?;
    let kc = state.open_keychain()?;
    kc.store_token(profile, parsed_slot, token.trim())
        .map_err(|e| e.to_string())?;
    let _ = app.emit("profiles://updated", &profile_name);
    Ok(TokenStatusView {
        profile: profile_name,
        slot,
        configured: true,
        masked: Some(Keychain::mask_token(token.trim())),
    })
}

#[tauri::command]
pub fn delete_profile_token(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_name: String,
    slot: String,
) -> Result<TokenStatusView, String> {
    let parsed_slot = parse_slot(&slot)?;
    let store = state.load_profile_store()?;
    let profile = store
        .get(&profile_name)
        .ok_or_else(|| format!("profile '{profile_name}' not found"))?;
    let kc = state.open_keychain()?;
    kc.delete_token(profile, parsed_slot)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("profiles://updated", &profile_name);
    Ok(TokenStatusView {
        profile: profile_name,
        slot,
        configured: false,
        masked: None,
    })
}

#[tauri::command]
pub fn get_profile_token_masked(
    state: State<'_, AppState>,
    profile_name: String,
    slot: String,
) -> Result<TokenStatusView, String> {
    let parsed_slot = parse_slot(&slot)?;
    let store = state.load_profile_store()?;
    let profile = store
        .get(&profile_name)
        .ok_or_else(|| format!("profile '{profile_name}' not found"))?;
    let kc = state.open_keychain()?;
    let tok = kc
        .resolve_token(profile, parsed_slot, &profile.server_url)
        .map_err(|e| e.to_string())?;
    Ok(TokenStatusView {
        profile: profile_name,
        slot,
        configured: tok.is_some(),
        masked: tok.as_deref().map(Keychain::mask_token),
    })
}

#[tauri::command]
pub async fn start_device_login(
    server_url: String,
    mcp_slot: bool,
) -> Result<DeviceCodeResponse, String> {
    let client = DiscoveryClient::new().map_err(|e| e.to_string())?;
    let scopes = if mcp_slot {
        Some(vec![
            "tunnel:http".to_owned(),
            "inspector:read".to_owned(),
            "inspector:replay".to_owned(),
            "tunnels:read".to_owned(),
        ])
    } else {
        None
    };
    client
        .start_device_flow(&server_url, Some("telpora-desktop"), scopes)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn poll_device_login(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_name: String,
    device_code: String,
    mcp_slot: bool,
) -> Result<DevicePollView, String> {
    let store = state.load_profile_store()?;
    let profile = store
        .get(&profile_name)
        .ok_or_else(|| format!("profile '{profile_name}' not found"))?
        .clone();
    let client = DiscoveryClient::new().map_err(|e| e.to_string())?;

    match client
        .poll_device_flow_once(&profile.server_url, &device_code)
        .await
        .map_err(|e| e.to_string())?
    {
        DevicePollStatus::Pending => Ok(DevicePollView {
            status: "pending".to_owned(),
            token_stored: false,
            scopes: Vec::new(),
        }),
        DevicePollStatus::SlowDown => Ok(DevicePollView {
            status: "slow_down".to_owned(),
            token_stored: false,
            scopes: Vec::new(),
        }),
        DevicePollStatus::Denied => Ok(DevicePollView {
            status: "denied".to_owned(),
            token_stored: false,
            scopes: Vec::new(),
        }),
        DevicePollStatus::Expired => Ok(DevicePollView {
            status: "expired".to_owned(),
            token_stored: false,
            scopes: Vec::new(),
        }),
        DevicePollStatus::Approved(approved) => {
            let slot = if mcp_slot {
                TokenSlot::Mcp
            } else {
                TokenSlot::Interactive
            };
            let kc = state.open_keychain()?;
            kc.store_token(&profile, slot, &approved.access_token)
                .map_err(|e| e.to_string())?;
            let _ = app.emit("profiles://updated", &profile_name);
            Ok(DevicePollView {
                status: "approved".to_owned(),
                token_stored: true,
                scopes: approved.scopes,
            })
        }
    }
}
