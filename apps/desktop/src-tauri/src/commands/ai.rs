//! BYOK Local AI Copilot Tauri commands (strictly Keychain-backed & secret-redacted).

use tauri::State;
use telpora_client::ai_copilot::{
    AiCopilotConfig, AiCopilotConfigUpdate, explain_traffic_entry, generate_decoder_toml,
    generate_mock_rule, generate_stack_toml, load_config, save_config, test_connection,
};
use telpora_client::inspector::mocks::MockRule;
use uuid::Uuid;

use crate::state::AppState;

#[tauri::command]
pub fn get_ai_copilot_config() -> AiCopilotConfig {
    load_config()
}

#[tauri::command]
pub fn save_ai_copilot_config(update: AiCopilotConfigUpdate) -> Result<AiCopilotConfig, String> {
    save_config(update)
}

#[tauri::command]
pub async fn test_ai_copilot_connection() -> Result<String, String> {
    test_connection().await
}

#[tauri::command]
pub async fn ai_explain_entry(
    state: State<'_, AppState>,
    entry_id: String,
) -> Result<String, String> {
    let uuid = Uuid::parse_str(&entry_id).map_err(|e| format!("invalid entry UUID: {e}"))?;
    let daemon = state.daemon().await?;
    let entry = daemon.inspector_get(uuid).await?;
    explain_traffic_entry(&entry).await
}

#[tauri::command]
pub async fn ai_generate_mock(
    prompt: String,
    scope_key: Option<String>,
) -> Result<MockRule, String> {
    generate_mock_rule(&prompt, scope_key).await
}

#[tauri::command]
pub async fn ai_generate_decoder(
    state: State<'_, AppState>,
    entry_id: String,
) -> Result<String, String> {
    let uuid = Uuid::parse_str(&entry_id).map_err(|e| format!("invalid entry UUID: {e}"))?;
    let daemon = state.daemon().await?;
    let entry = daemon.inspector_get(uuid).await?;
    generate_decoder_toml(&entry).await
}

#[tauri::command]
pub async fn ai_generate_stack(
    state: State<'_, AppState>,
    prompt: String,
) -> Result<String, String> {
    let daemon = state.daemon().await?;
    let services = daemon.services_discover().await.unwrap_or_default();
    generate_stack_toml(&services, &prompt).await
}
