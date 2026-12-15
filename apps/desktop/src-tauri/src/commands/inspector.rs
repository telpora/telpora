//! Native Inspector, Replay, Export, Diff, Breakpoints, and Local Mock Tauri commands.

use tauri::State;
use telpora_client::daemon::protocol::{BreakpointsGlobalStatus, ExportResponse};
use telpora_client::inspector::breakpoints::{
    BreakpointResolution, BreakpointRule, PausedRequest, RuleMatchPreview,
};
use telpora_client::inspector::diff::EntryDiffResult;
use telpora_client::inspector::mocks::MockRule;
use telpora_client::inspector::{
    CapturedExchange, EntryFilter, ReplayModifiedPayload, TrafficStats,
};
use uuid::Uuid;

use crate::state::AppState;

#[tauri::command]
pub async fn list_inspector_entries(
    state: State<'_, AppState>,
    filter: Option<EntryFilter>,
) -> Result<Vec<CapturedExchange>, String> {
    let daemon = state.daemon().await?;
    daemon.inspector_list(&filter.unwrap_or_default()).await
}

#[tauri::command]
pub async fn get_inspector_entry(
    state: State<'_, AppState>,
    id: String,
) -> Result<CapturedExchange, String> {
    let uuid = Uuid::parse_str(&id).map_err(|e| format!("invalid entry UUID: {e}"))?;
    let daemon = state.daemon().await?;
    daemon.inspector_get(uuid).await
}

#[tauri::command]
pub async fn clear_inspector_entries(
    state: State<'_, AppState>,
    tunnel: Option<String>,
) -> Result<(), String> {
    let daemon = state.daemon().await?;
    daemon.inspector_clear(tunnel.as_deref()).await
}

#[tauri::command]
pub async fn replay_inspector_entry(
    state: State<'_, AppState>,
    id: String,
    target: Option<String>,
) -> Result<CapturedExchange, String> {
    let uuid = Uuid::parse_str(&id).map_err(|e| format!("invalid entry UUID: {e}"))?;
    let daemon = state.daemon().await?;
    daemon.inspector_replay(uuid, target.as_deref()).await
}

#[tauri::command]
pub async fn replay_inspector_modified(
    state: State<'_, AppState>,
    payload: ReplayModifiedPayload,
) -> Result<CapturedExchange, String> {
    let daemon = state.daemon().await?;
    daemon.inspector_replay_modified(&payload).await
}

#[tauri::command]
pub async fn export_inspector_entry(
    state: State<'_, AppState>,
    id: String,
    format: String,
) -> Result<ExportResponse, String> {
    let uuid = Uuid::parse_str(&id).map_err(|e| format!("invalid entry UUID: {e}"))?;
    let daemon = state.daemon().await?;
    daemon.inspector_export(uuid, &format).await
}

#[tauri::command]
pub async fn diff_inspector_entries(
    state: State<'_, AppState>,
    left_id: String,
    right_id: String,
) -> Result<EntryDiffResult, String> {
    let left = Uuid::parse_str(&left_id).map_err(|e| format!("invalid left UUID: {e}"))?;
    let right = Uuid::parse_str(&right_id).map_err(|e| format!("invalid right UUID: {e}"))?;
    let daemon = state.daemon().await?;
    daemon.inspector_diff(left, right).await
}

#[tauri::command]
pub async fn get_inspector_stats(state: State<'_, AppState>) -> Result<TrafficStats, String> {
    let daemon = state.daemon().await?;
    daemon.inspector_stats().await
}

#[tauri::command]
pub async fn get_paused_captures(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let daemon = state.daemon().await?;
    daemon.inspector_paused_captures().await
}

#[tauri::command]
pub async fn set_capture_paused(
    state: State<'_, AppState>,
    scope_key: String,
    paused: bool,
) -> Result<Vec<String>, String> {
    let daemon = state.daemon().await?;
    daemon
        .inspector_set_capture_paused(&scope_key, paused)
        .await
}

#[tauri::command]
pub async fn list_breakpoint_rules(
    state: State<'_, AppState>,
) -> Result<Vec<BreakpointRule>, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_list().await
}

#[tauri::command]
pub async fn upsert_breakpoint_rule(
    state: State<'_, AppState>,
    rule: BreakpointRule,
) -> Result<BreakpointRule, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_upsert(&rule).await
}

#[tauri::command]
pub async fn delete_breakpoint_rule(
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_delete(&id).await
}

#[tauri::command]
pub async fn list_paused_requests(
    state: State<'_, AppState>,
) -> Result<Vec<PausedRequest>, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_paused().await
}

#[tauri::command]
pub async fn resolve_paused_request(
    state: State<'_, AppState>,
    pause_id: String,
    resolution: BreakpointResolution,
) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_resolve(&pause_id, resolution).await
}

#[tauri::command]
pub async fn get_breakpoints_global_status(
    state: State<'_, AppState>,
) -> Result<BreakpointsGlobalStatus, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_global_status().await
}

#[tauri::command]
pub async fn set_breakpoints_global_status(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<BreakpointsGlobalStatus, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_set_global(enabled).await
}

#[tauri::command]
pub async fn preview_breakpoint_rule(
    state: State<'_, AppState>,
    rule: BreakpointRule,
) -> Result<RuleMatchPreview, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_preview(&rule).await
}

#[tauri::command]
pub async fn reset_breakpoint_hits(
    state: State<'_, AppState>,
    id: String,
) -> Result<BreakpointRule, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_reset_hits(&id).await
}

#[tauri::command]
pub async fn resolve_all_paused_requests(
    state: State<'_, AppState>,
    abort: bool,
) -> Result<usize, String> {
    let daemon = state.daemon().await?;
    daemon.breakpoints_resolve_all(abort).await
}

#[tauri::command]
pub async fn list_mock_rules(state: State<'_, AppState>) -> Result<Vec<MockRule>, String> {
    let daemon = state.daemon().await?;
    daemon.mocks_list().await
}

#[tauri::command]
pub async fn upsert_mock_rule(
    state: State<'_, AppState>,
    rule: MockRule,
) -> Result<MockRule, String> {
    let daemon = state.daemon().await?;
    daemon.mocks_upsert(&rule).await
}

#[tauri::command]
pub async fn delete_mock_rule(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.mocks_delete(&id).await
}
