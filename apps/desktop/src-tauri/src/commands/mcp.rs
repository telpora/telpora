//! Local MCP guardrail policy & 1-click AI IDE config / Agent Skill installer commands.

use tauri::State;
use telpora_client::daemon::protocol::{ConfirmMcpPortRequest, McpPolicySnapshot};
use telpora_client::mcp::client_configs::{
    AgentSkillStatus, McpClientStatus, detect_mcp_clients, install_mcp_client, install_skill,
    skill_status, uninstall_mcp_client,
};

use crate::state::AppState;

#[tauri::command]
pub async fn get_mcp_policy(state: State<'_, AppState>) -> Result<McpPolicySnapshot, String> {
    let daemon = state.daemon().await?;
    daemon.mcp_policy_get().await
}

#[tauri::command]
pub async fn confirm_mcp_port(
    state: State<'_, AppState>,
    request: ConfirmMcpPortRequest,
) -> Result<McpPolicySnapshot, String> {
    let daemon = state.daemon().await?;
    daemon.mcp_policy_confirm(&request).await
}

#[tauri::command]
pub async fn revoke_mcp_port(
    state: State<'_, AppState>,
    port: u16,
) -> Result<McpPolicySnapshot, String> {
    let daemon = state.daemon().await?;
    daemon.mcp_policy_revoke(port).await
}

#[tauri::command]
pub fn detect_ai_clients() -> Vec<McpClientStatus> {
    detect_mcp_clients()
}

#[tauri::command]
pub fn install_ai_client_mcp(
    client_id: String,
    read_only: bool,
) -> Result<McpClientStatus, String> {
    install_mcp_client(&client_id, read_only)
}

#[tauri::command]
pub fn uninstall_ai_client_mcp(client_id: String) -> Result<McpClientStatus, String> {
    uninstall_mcp_client(&client_id)
}

#[tauri::command]
pub fn get_agent_skill_status(global: bool) -> Result<AgentSkillStatus, String> {
    skill_status(global, None)
}

#[tauri::command]
pub fn install_agent_skill(global: bool) -> Result<AgentSkillStatus, String> {
    install_skill(global, None)
}
