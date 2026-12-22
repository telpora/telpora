//! Tunnel lifecycle, service discovery, and QR rendering Tauri commands.

use tauri::State;
use telpora_client::daemon::protocol::{SaveTargetRequest, StartSavedTargetRequest};
use telpora_client::detect::services::DiscoveredService;
use telpora_client::targets::{SavedTarget, TargetKind};
use telpora_client::tunnel::manager::{
    ManagedTunnelSnapshot, StartHttpTunnelRequest, StartStaticFolderRequest, StartTcpTunnelRequest,
    render_qr_svg,
};

use crate::state::AppState;

#[tauri::command]
pub async fn list_tunnels(
    state: State<'_, AppState>,
) -> Result<Vec<ManagedTunnelSnapshot>, String> {
    let daemon = state.daemon().await?;
    daemon.tunnels_list().await
}

#[tauri::command]
pub async fn start_http_tunnel(
    state: State<'_, AppState>,
    request: StartHttpTunnelRequest,
) -> Result<ManagedTunnelSnapshot, String> {
    let daemon = state.daemon().await?;
    daemon.tunnels_start_http(&request).await
}

#[tauri::command]
pub async fn start_tcp_tunnel(
    state: State<'_, AppState>,
    request: StartTcpTunnelRequest,
) -> Result<ManagedTunnelSnapshot, String> {
    let daemon = state.daemon().await?;
    daemon.tunnels_start_tcp(&request).await
}

#[tauri::command]
pub async fn start_static_folder_tunnel(
    state: State<'_, AppState>,
    request: StartStaticFolderRequest,
) -> Result<ManagedTunnelSnapshot, String> {
    let daemon = state.daemon().await?;
    daemon.tunnels_start_static(&request).await
}

#[tauri::command]
pub async fn stop_tunnel(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.tunnels_stop(&id).await
}

#[tauri::command]
pub async fn stop_all_tunnels(state: State<'_, AppState>) -> Result<(), String> {
    let daemon = state.daemon().await?;
    daemon.tunnels_stop_all().await
}

#[tauri::command]
pub async fn discover_local_services(
    state: State<'_, AppState>,
) -> Result<Vec<DiscoveredService>, String> {
    let daemon = state.daemon().await?;
    daemon.services_discover().await
}

#[tauri::command]
pub fn render_tunnel_qr(url: String) -> Result<String, String> {
    render_qr_svg(&url)
}

#[tauri::command]
pub async fn list_dismissed_proxy_warnings(
    state: State<'_, AppState>,
) -> Result<Vec<String>, String> {
    let daemon = state.daemon().await?;
    daemon.list_dismissed_warnings().await
}

#[tauri::command]
pub async fn dismiss_proxy_warning(
    state: State<'_, AppState>,
    key: String,
) -> Result<(), String> {
    let daemon = state.daemon().await?;
    daemon.dismiss_warning(&key).await
}

#[tauri::command]
pub async fn reset_dismissed_proxy_warnings(
    state: State<'_, AppState>,
    key: Option<String>,
) -> Result<(), String> {
    let daemon = state.daemon().await?;
    daemon.reset_dismissed_warnings(key.as_deref()).await
}

#[tauri::command]
pub async fn list_saved_targets(
    state: State<'_, AppState>,
    kind: Option<TargetKind>,
) -> Result<Vec<SavedTarget>, String> {
    let daemon = state.daemon().await?;
    daemon.targets_list(kind).await
}

#[tauri::command]
pub async fn save_target(
    state: State<'_, AppState>,
    request: SaveTargetRequest,
) -> Result<SavedTarget, String> {
    let daemon = state.daemon().await?;
    daemon.targets_save(&request).await
}

#[tauri::command]
pub async fn delete_saved_target(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.targets_delete(&id).await
}

#[tauri::command]
pub async fn start_saved_target(
    state: State<'_, AppState>,
    id: String,
) -> Result<ManagedTunnelSnapshot, String> {
    let daemon = state.daemon().await?;
    daemon
        .targets_start(&id, &StartSavedTargetRequest::default())
        .await
}
