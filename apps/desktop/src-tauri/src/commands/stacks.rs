//! Multi-stack registry, 3-tier preset library, folder auto-detect, and `telpora.toml` studio
//! Tauri commands backed by `telporad` (`D20`).

use std::fs;
use std::path::PathBuf;

use tauri::State;
use telpora_client::daemon::protocol::{
    LinkStackFileRequest, SavePresetRequest, SaveStackRequest, StackEnvResponse,
};
use telpora_client::stacks::{
    DetectedStack, PresetScope, SavedStack, StackPresetRecord, TargetHealth,
};
use telpora_client::toml_lint::{TomlDiagnostic, TomlSchemaKind};
use telpora_client::tunnel::config::ProjectConfig;
use telpora_client::tunnel::manager::{ManagedTunnelSnapshot, StartStackRequest};

use crate::state::AppState;

#[tauri::command]
pub fn parse_stack_toml(raw_toml: String) -> Result<ProjectConfig, String> {
    ProjectConfig::parse_toml(&raw_toml).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn validate_toml(
    kind: TomlSchemaKind,
    raw_toml: String,
) -> Result<Vec<TomlDiagnostic>, String> {
    tokio::task::spawn_blocking(move || telpora_client::toml_lint::validate_toml(kind, &raw_toml))
        .await
        .map_err(|e| format!("TOML validation task failed: {e}"))
}

#[tauri::command]
pub fn format_stack_toml(config: ProjectConfig) -> Result<String, String> {
    toml::to_string_pretty(&config).map_err(|e| e.to_string())
}

fn validate_stack_toml_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Stack file path must not be empty.".to_owned());
    }
    let path = PathBuf::from(trimmed);
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Stack file path must not contain '..' traversal segments.".to_owned());
    }
    let is_toml = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("toml"));
    if !is_toml {
        return Err("Stack file path must have a .toml extension.".to_owned());
    }

    // Canonicalize existing file or parent directory to defeat symlink & mixed-separator bypasses (`POST-M28`).
    let resolved = if path.exists() {
        fs::canonicalize(&path).map_err(|e| format!("Invalid stack file path: {e}"))?
    } else if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && parent.exists()
    {
        let canon_parent =
            fs::canonicalize(parent).map_err(|e| format!("Invalid stack parent path: {e}"))?;
        let file_name = path
            .file_name()
            .ok_or_else(|| "Stack file path must include a filename.".to_owned())?;
        canon_parent.join(file_name)
    } else {
        path.clone()
    };

    // Block access to Telpora's own config directory (profiles.toml, credentials.toml, desktop.toml, mcp.toml).
    if let Ok(cfg_dir) = telpora_client::resolve_config_dir() {
        let canon_cfg = fs::canonicalize(&cfg_dir).unwrap_or(cfg_dir);
        if resolved.starts_with(&canon_cfg) {
            return Err("Refusing to access Telpora internal configuration files.".to_owned());
        }
    }

    let normalized = resolved
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    for blocked in [
        "/.ssh/",
        "/.gnupg/",
        "/.aws/",
        "credentials.toml",
        "/etc/",
        "/private/etc/",
    ] {
        if normalized.contains(blocked) {
            return Err("Refusing to access sensitive file path.".to_owned());
        }
    }
    Ok(resolved)
}

#[tauri::command]
pub fn load_stack_file(path: String) -> Result<String, String> {
    let safe_path = validate_stack_toml_path(&path)?;
    fs::read_to_string(&safe_path).map_err(|e| format!("Failed reading {path}: {e}"))
}

#[tauri::command]
pub fn save_stack_file(path: String, raw_toml: String) -> Result<(), String> {
    let safe_path = validate_stack_toml_path(&path)?;
    let _ = ProjectConfig::parse_toml(&raw_toml).map_err(|e| e.to_string())?;
    if let Some(parent) = safe_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&safe_path, raw_toml).map_err(|e| format!("Failed writing {path}: {e}"))
}

#[tauri::command]
pub async fn start_stack(
    state: State<'_, AppState>,
    request: StartStackRequest,
) -> Result<ManagedTunnelSnapshot, String> {
    let daemon = state.daemon().await?;
    daemon.tunnels_start_stack(&request).await
}

#[tauri::command]
pub async fn list_saved_stacks(state: State<'_, AppState>) -> Result<Vec<SavedStack>, String> {
    let daemon = state.daemon().await?;
    daemon.stacks_list().await
}

#[tauri::command]
pub async fn save_stack(
    state: State<'_, AppState>,
    request: SaveStackRequest,
) -> Result<SavedStack, String> {
    let daemon = state.daemon().await?;
    daemon.stacks_save(&request).await
}

#[tauri::command]
pub async fn link_stack_file(
    state: State<'_, AppState>,
    file_path: String,
    profile: Option<String>,
) -> Result<SavedStack, String> {
    let daemon = state.daemon().await?;
    daemon
        .stacks_link(&LinkStackFileRequest { file_path, profile })
        .await
}

#[tauri::command]
pub async fn detect_folder_stack(
    state: State<'_, AppState>,
    folder_path: String,
) -> Result<DetectedStack, String> {
    let daemon = state.daemon().await?;
    daemon.stacks_detect(&folder_path).await
}

#[tauri::command]
pub async fn delete_saved_stack(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.stacks_delete(&id).await
}

#[tauri::command]
pub async fn start_saved_stack(
    state: State<'_, AppState>,
    id: String,
) -> Result<ManagedTunnelSnapshot, String> {
    let daemon = state.daemon().await?;
    daemon.stacks_start(&id).await
}

#[tauri::command]
pub async fn stop_saved_stack(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.stacks_stop(&id).await
}

#[tauri::command]
pub async fn probe_stack_health(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<TargetHealth>, String> {
    let daemon = state.daemon().await?;
    daemon.stacks_health(&id).await
}

#[tauri::command]
pub async fn get_stack_env(
    state: State<'_, AppState>,
    id: String,
) -> Result<StackEnvResponse, String> {
    let daemon = state.daemon().await?;
    daemon.stacks_env(&id).await
}

#[tauri::command]
pub async fn list_presets(
    state: State<'_, AppState>,
    profile: Option<String>,
    refresh: Option<bool>,
) -> Result<Vec<StackPresetRecord>, String> {
    let daemon = state.daemon().await?;
    daemon
        .presets_list(profile.as_deref(), refresh.unwrap_or(false))
        .await
}

#[tauri::command]
pub async fn save_preset(
    state: State<'_, AppState>,
    request: SavePresetRequest,
) -> Result<StackPresetRecord, String> {
    let daemon = state.daemon().await?;
    daemon.presets_save(&request).await
}

#[tauri::command]
pub async fn delete_preset(
    state: State<'_, AppState>,
    id: String,
    scope: PresetScope,
    profile: Option<String>,
) -> Result<bool, String> {
    let daemon = state.daemon().await?;
    daemon.presets_delete(&id, scope, profile.as_deref()).await
}
