//! Tunnel lifecycle, service discovery, and QR rendering Tauri commands.

use tauri::State;
use telpora_client::detect::services::DiscoveredService;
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
