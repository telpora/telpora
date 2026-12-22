//! Typed IPC HTTP + WebSocket wire contract between `telporad` and its thin clients
//! (CLI, Desktop Workbench + Tray, Local MCP Server).

use serde::{Deserialize, Serialize};
use telpora_protocol::{Capabilities, Edition, Whoami};
use uuid::Uuid;

use crate::api_client::WorkspaceSummary;
use crate::inspector::InspectorEvent;
use crate::inspector::breakpoints::BreakpointResolution;
use crate::stacks::PresetScope;
use crate::targets::{SavedTargetPolicy, TargetKind, TargetSecretUpdates};
use crate::tunnel::manager::{ManagedTunnelSnapshot, TunnelManagerEvent};

/// Authentication header verified in constant time on every `telporad` IPC request & WebSocket.
pub const HEADER_DAEMON_TOKEN: &str = "x-telpora-daemon-token";

/// Persisted runtime metadata (`telporad.json`, `0o600`) enabling CLI/Desktop/MCP discovery.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonMetadata {
    pub pid: u32,
    pub version: String,
    pub started_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socket_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_addr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspector_url: Option<String>,
    pub auth_token: String,
    /// Dedicated restricted daemon IPC token for Local MCP (`telpora mcp`).
    /// `telporad` derives `TunnelOrigin::Mcp` strictly from this token (never trusting request body `origin`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mcp_auth_token: String,
}

/// Live health snapshot returned by `GET /v1/health`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonHealthResponse {
    pub ok: bool,
    pub pid: u32,
    pub version: String,
    pub uptime_secs: u64,
    pub active_tunnels: usize,
    pub total_tunnels: usize,
    pub inspector_url: Option<String>,
    pub log_path: String,
    pub active_profile: Option<String>,
}

/// Unified zero-polling push event broadcast over `GET /v1/events` WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
pub enum DaemonEvent {
    Tunnel(TunnelManagerEvent),
    Inspector(InspectorEvent),
    ProfileChanged { active_profile: Option<String> },
    RulesChanged,
    StacksChanged,
    PresetsChanged,
    TargetsChanged,
    Shutdown,
}

/// Serializable profile record exchanged over daemon IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub name: String,
    pub server_url: String,
    pub edition: Edition,
    pub workspace_id: Option<String>,
    pub default_region: Option<String>,
    pub token_ref: String,
    pub active: bool,
    pub interactive_token_configured: bool,
    pub mcp_token_configured: bool,
}

/// Explicit connection authentication state powering the Desktop & Tray AuthGate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionAuthState {
    Authenticated,
    Offline,
    NeedsReauth,
    Unauthenticated,
}

/// Active profile combined with live server capabilities and optional authenticated identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileSnapshot {
    pub profile: ProfileRecord,
    pub auth_state: ConnectionAuthState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whoami: Option<Whoami>,
    #[serde(default)]
    pub workspaces: Vec<WorkspaceSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_workspace: Option<WorkspaceSummary>,
    #[serde(default)]
    pub mcp_configured: bool,
    pub reachable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Response payload from `GET /v1/config/cloud-url`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudUrlResponse {
    pub cloud_url: String,
}

/// Response payload from `GET /v1/connections/workspaces`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspacesResponse {
    pub workspaces: Vec<WorkspaceSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_workspace_id: Option<String>,
}

/// Request payload for `POST /v1/connections/workspace`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwitchWorkspaceRequest {
    #[serde(default)]
    pub profile: Option<String>,
    pub workspace_id: String,
}

/// Request payload for `POST /v1/auth/mcp/provision`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvisionMcpTokenRequest {
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub device_name: Option<String>,
}

/// Request payload to create or update a profile via daemon IPC.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveProfileRequest {
    pub name: String,
    pub server_url: String,
    pub edition: Edition,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub default_region: Option<String>,
}

/// Request payload to stop a tunnel by ID, name, subdomain, or URL fragment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StopByQueryRequest {
    pub query: String,
}

/// Response from `POST /v1/tunnels/stop-query`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StopByQueryResponse {
    pub stopped: bool,
    pub tunnel: Option<ManagedTunnelSnapshot>,
}

/// Request payload for `POST /v1/breakpoints/paused/{id}/resolve`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveBreakpointRequest {
    pub resolution: BreakpointResolution,
}

/// Payload for `GET/PUT /v1/breakpoints/status`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BreakpointsGlobalStatus {
    pub enabled: bool,
}

/// Request payload for `POST /v1/breakpoints/paused/resolve-all`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveAllBreakpointsRequest {
    pub action: String,
}

/// Response payload for `POST /v1/breakpoints/paused/resolve-all`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ResolveAllBreakpointsResponse {
    pub resolved_count: usize,
}

/// Response from `GET /v1/inspector/entries/{id}/export`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportResponse {
    pub content_type: String,
    pub body: String,
}

/// Request payload for `POST /v1/inspector/diff`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffRequest {
    pub left_id: Uuid,
    pub right_id: Uuid,
}

/// Request payload for `POST /v1/warnings/dismiss` (`D32`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DismissWarningRequest {
    pub key: String,
}

/// Response payload for `GET /v1/warnings/dismissed` (`D32`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DismissedWarningsResponse {
    pub keys: Vec<String>,
}

/// Request payload for `POST /v1/inspector/capture`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureToggleRequest {
    pub scope_key: String,
    pub paused: bool,
}

/// Response from `GET /v1/inspector/capture`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PausedCapturesResponse {
    pub paused_scopes: Vec<String>,
}

/// Request payload for saving a custom TOML webhook/AI decoder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecoderSaveRequest {
    pub name: String,
    pub raw_toml: String,
}

/// Request payload for testing a decoder TOML string against a sample payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecoderTestRequest {
    pub raw_toml: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: String,
}

/// Single verified MCP port override record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpPortOverrideView {
    pub port: u16,
    pub reason: String,
    pub confirmed_at_unix: i64,
}

/// Complete MCP guardrail status returned by `GET /v1/mcp/policy`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPolicySnapshot {
    pub localhost_only: bool,
    pub default_ttl_minutes: u32,
    pub hard_blocked_ports: Vec<u16>,
    pub overrides: Vec<McpPortOverrideView>,
}

/// Request payload for out-of-band human confirmation of a blocked MCP port.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfirmMcpPortRequest {
    pub port: u16,
    pub reason: String,
    pub confirmation_phrase: String,
}

/// Generic boolean acknowledgement payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OkResponse {
    pub ok: bool,
}

/// Request payload to create or update a saved stack (`POST /v1/stacks`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveStackRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub toml: String,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub preset_slug: Option<String>,
    /// When `true` and `file_path` is set, writes `toml` back to disk as well.
    #[serde(default)]
    pub write_to_disk: bool,
}

/// Request payload to link an existing `telpora.toml` file from disk (`POST /v1/stacks/link`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkStackFileRequest {
    pub file_path: String,
    #[serde(default)]
    pub profile: Option<String>,
}

/// Request payload to auto-detect a project folder into a starter stack (`POST /v1/stacks/detect`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectFolderStackRequest {
    pub folder_path: String,
}

/// Request payload to create or update a Local or Workspace preset (`POST /v1/presets`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavePresetRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub scope: PresetScope,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_preset_category")]
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub toml: String,
    #[serde(default)]
    pub profile: Option<String>,
}

fn default_preset_category() -> String {
    "fullstack".to_owned()
}

/// Query parameters for deleting a preset (`DELETE /v1/presets/{id}`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeletePresetQuery {
    #[serde(default)]
    pub scope: Option<PresetScope>,
    #[serde(default)]
    pub profile: Option<String>,
}

/// Query parameters for listing presets (`GET /v1/presets`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListPresetsQuery {
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub refresh: bool,
}

/// Response payload for `GET /v1/stacks/{id}/env`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StackEnvResponse {
    pub env: String,
    pub running: bool,
}

/// Query parameters for listing saved targets (`GET /v1/targets`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListTargetsQuery {
    #[serde(default)]
    pub kind: Option<TargetKind>,
}

/// Request payload to create or update a persistent [`SavedTarget`] (`POST /v1/targets`).
/// Scope `(profile, workspace_id)` is always derived server-side from the active profile store.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveTargetRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub kind: TargetKind,
    pub target: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub subdomain: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub remote_port: Option<u16>,
    #[serde(default)]
    pub host_header: Option<String>,
    #[serde(default)]
    pub routes: Vec<String>,
    #[serde(default)]
    pub request_headers: Vec<String>,
    #[serde(default)]
    pub response_headers: Vec<String>,
    #[serde(default)]
    pub prevent_cors: bool,
    #[serde(default)]
    pub no_vite: bool,
    #[serde(default)]
    pub no_inbox_replay: bool,
    #[serde(default)]
    pub spa: bool,
    #[serde(default)]
    pub dir_listing: bool,
    #[serde(default)]
    pub policy: SavedTargetPolicy,
    #[serde(default)]
    pub secret_updates: TargetSecretUpdates,
}

/// Request payload for starting a persisted [`SavedTarget`] (`POST /v1/targets/{id}/start`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StartSavedTargetRequest {
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub edge_url: Option<String>,
}
