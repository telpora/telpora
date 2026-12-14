//! Profile-aware Cloud & self-hosted resource management commands
//! (regions, subdomains, custom domains, TCP allocations, Cloud Webhook Inbox).

use serde_json::Value;
use tauri::State;
use telpora_client::api_client::ControlPlaneApi;
use telpora_client::daemon::refresh::TokenRefreshCoordinator;
use telpora_client::discovery::{DiscoveryClient, RegionInfo};
use telpora_client::keychain::TokenSlot;

use crate::state::AppState;

async fn build_api(
    state: &AppState,
    profile_name: Option<&str>,
) -> Result<ControlPlaneApi, String> {
    let store = state.load_profile_store()?;
    let profile = match profile_name {
        Some(name) if !name.trim().is_empty() => store
            .get(name)
            .ok_or_else(|| format!("profile '{name}' not found"))?
            .clone(),
        _ => store
            .active()
            .ok_or_else(|| "no active profile configured".to_owned())?
            .clone(),
    };
    let kc = state.open_keychain()?;
    let coordinator = TokenRefreshCoordinator::new();
    let token = coordinator
        .resolve_fresh_token(&profile, &kc, TokenSlot::Interactive)
        .await
        .map_err(|e| format!("no active session for '{}': {e}", profile.name))?;
    Ok(ControlPlaneApi::new(&profile.server_url, token).with_workspace(profile.workspace_id))
}

#[tauri::command]
pub async fn list_regions(
    state: State<'_, AppState>,
    profile_name: Option<String>,
) -> Result<Vec<RegionInfo>, String> {
    let store = state.load_profile_store()?;
    let profile = match profile_name.as_deref() {
        Some(name) if !name.trim().is_empty() => store
            .get(name)
            .ok_or_else(|| format!("profile '{name}' not found"))?
            .clone(),
        _ => store
            .active()
            .ok_or_else(|| "no active profile configured".to_owned())?
            .clone(),
    };
    let kc = state.open_keychain()?;
    let coordinator = TokenRefreshCoordinator::new();
    let tok = coordinator
        .resolve_fresh_token(&profile, &kc, TokenSlot::Interactive)
        .await
        .ok();
    let client = DiscoveryClient::new().map_err(|e| e.to_string())?;
    client
        .regions(&profile.server_url, tok.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_subdomains(
    state: State<'_, AppState>,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .list_subdomains()
        .await
}

#[tauri::command]
pub async fn reserve_subdomain(
    state: State<'_, AppState>,
    name: String,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .reserve_subdomain(&name)
        .await
}

#[tauri::command]
pub async fn delete_subdomain(
    state: State<'_, AppState>,
    id: String,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .delete_subdomain(&id)
        .await
}

#[tauri::command]
pub async fn list_domains(
    state: State<'_, AppState>,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .list_domains()
        .await
}

#[tauri::command]
pub async fn add_domain(
    state: State<'_, AppState>,
    host: String,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .add_domain(&host)
        .await
}

#[tauri::command]
pub async fn verify_domain(
    state: State<'_, AppState>,
    id: String,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .verify_domain(&id)
        .await
}

#[tauri::command]
pub async fn delete_domain(
    state: State<'_, AppState>,
    id: String,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .delete_domain(&id)
        .await
}

#[tauri::command]
pub async fn list_tcp_ports(
    state: State<'_, AppState>,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .list_tcp_ports()
        .await
}

#[tauri::command]
pub async fn reserve_tcp_port(
    state: State<'_, AppState>,
    port: Option<u16>,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .reserve_tcp_port(port)
        .await
}

#[tauri::command]
pub async fn delete_tcp_port(
    state: State<'_, AppState>,
    id: String,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .delete_tcp_port(&id)
        .await
}

#[tauri::command]
pub async fn list_inbox(
    state: State<'_, AppState>,
    limit: Option<usize>,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .list_inbox(limit)
        .await
}

#[tauri::command]
pub async fn replay_inbox(
    state: State<'_, AppState>,
    delivery_id: String,
    profile_name: Option<String>,
) -> Result<Value, String> {
    build_api(&state, profile_name.as_deref())
        .await?
        .replay_inbox(&delivery_id)
        .await
}
