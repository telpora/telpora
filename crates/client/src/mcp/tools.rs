//! 20 live daemon-backed Local MCP tools with official `ToolAnnotations`, `--read-only`
//! enforcement, `origin = TunnelOrigin::Mcp` D14 security guardrails, and strict always-redacted
//! AI outputs (zero `--include-secrets` bypass).

use serde_json::{Value, json};
use uuid::Uuid;

use crate::api_client::ControlPlaneApi;
use crate::daemon::client::DaemonClient;
use crate::inspector::breakpoints::{BreakpointResolution, BreakpointRule};
use crate::inspector::mocks::MockRule;
use crate::inspector::{EntryFilter, ReplayModifiedPayload};
use crate::keychain::{Keychain, TokenSlot};
use crate::mcp::ToolAnnotations;
use crate::profile::ProfileStore;
use crate::tunnel::config::TunnelPolicyConfig;
use crate::tunnel::manager::{
    StartHttpTunnelRequest, StartStaticFolderRequest, StartTcpTunnelRequest, TunnelOrigin,
};

const MUTATING_TOOLS: &[&str] = &[
    "tunnel_start_http",
    "tunnel_start_tcp",
    "tunnel_start_static",
    "tunnel_stop",
    "traffic_replay",
    "traffic_replay_modified",
    "traffic_clear",
    "capture_toggle",
    "breakpoint_upsert",
    "breakpoint_resolve",
    "mock_upsert",
    "mock_delete",
    "inbox_replay",
];

/// Returns `true` if `name` mutates tunnels, traffic, or rules (blocked in `--read-only` mode).
#[must_use]
pub fn is_mutating_tool(name: &str) -> bool {
    MUTATING_TOOLS.contains(&name)
}

fn tool_def(
    name: &str,
    description: &str,
    input_schema: Value,
    annotations: ToolAnnotations,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
        "annotations": annotations,
    })
}

/// Returns the MCP `tools/list` payload (omitting mutating tools when `read_only` is `true`).
#[must_use]
pub fn list_tools(read_only: bool) -> Value {
    let ro = ToolAnnotations {
        read_only_hint: true,
        destructive_hint: false,
        open_world_hint: false,
    };
    let net_create = ToolAnnotations {
        read_only_hint: false,
        destructive_hint: false,
        open_world_hint: true,
    };
    let local_mutate = ToolAnnotations {
        read_only_hint: false,
        destructive_hint: false,
        open_world_hint: false,
    };
    let destructive = ToolAnnotations {
        read_only_hint: false,
        destructive_hint: true,
        open_world_hint: false,
    };

    let all = vec![
        tool_def(
            "tunnels_list",
            "List all active HTTP, static, stack, and TCP tunnels managed live by telporad across profiles.",
            json!({ "type": "object", "properties": {} }),
            ro,
        ),
        tool_def(
            "tunnel_start_http",
            "Start an ephemeral 30m TTL HTTP tunnel to 127.0.0.1:<port> via telporad (enforces localhost-only, sensitive port hard-blocks, and dedicated tlp_mcp_ token).",
            json!({
                "type": "object",
                "required": ["target"],
                "properties": {
                    "target": { "type": "string", "description": "Localhost target ('3000' or '127.0.0.1:3000')." },
                    "profile": { "type": "string", "description": "Optional named profile." },
                    "region": { "type": "string", "description": "Optional region slug or 'auto'." },
                    "bearer_token": { "type": "string", "description": "Optional edge Bearer token gate." },
                    "prevent_cors": { "type": "boolean", "description": "Handle CORS preflight locally." }
                }
            }),
            net_create,
        ),
        tool_def(
            "tunnel_start_tcp",
            "Start an ephemeral 30m TTL raw TCP tunnel to 127.0.0.1:<port> via telporad (enforces sensitive port hard-blocks).",
            json!({
                "type": "object",
                "required": ["target"],
                "properties": {
                    "target": { "type": "string", "description": "Localhost TCP target ('127.0.0.1:8085')." },
                    "profile": { "type": "string" },
                    "port": { "type": "integer", "description": "Optional reserved remote TCP port." },
                    "region": { "type": "string" }
                }
            }),
            net_create,
        ),
        tool_def(
            "tunnel_start_static",
            "Publish a local static directory over HTTPS via telporad with 30m ephemeral TTL.",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "folder_path": { "type": "string", "description": "Absolute path to local folder." },
                    "profile": { "type": "string" },
                    "spa": { "type": "boolean" },
                    "dir_listing": { "type": "boolean" }
                }
            }),
            net_create,
        ),
        tool_def(
            "tunnel_stop",
            "Stop one active tunnel by ID/name/query, or stop all tunnels with all=true.",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "query": { "type": "string" },
                    "all": { "type": "boolean" }
                }
            }),
            destructive,
        ),
        tool_def(
            "services_discover",
            "Discover running local dev servers on 127.0.0.1, Laravel Herd/Valet sites, and Docker Compose ports.",
            json!({ "type": "object", "properties": {} }),
            ro,
        ),
        tool_def(
            "traffic_list",
            "List captured HTTP/WS/SSE exchanges from telporad (strictly secret-redacted and untrusted-data framed).",
            json!({
                "type": "object",
                "properties": {
                    "tunnel": { "type": "string" },
                    "method": { "type": "string" },
                    "status_min": { "type": "integer" },
                    "status_max": { "type": "integer" },
                    "provider": { "type": "string" },
                    "search": { "type": "string" },
                    "limit": { "type": "integer" }
                }
            }),
            ro,
        ),
        tool_def(
            "traffic_get",
            "Get full secret-redacted details of one captured traffic exchange by UUID.",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }),
            ro,
        ),
        tool_def(
            "traffic_replay",
            "Replay a previously captured request against its localhost target.",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "target": { "type": "string" }
                }
            }),
            local_mutate,
        ),
        tool_def(
            "traffic_replay_modified",
            "Replay a modified HTTP request (custom method, path, headers, body) against a localhost target.",
            json!({
                "type": "object",
                "required": ["target_base_url", "method", "path"],
                "properties": {
                    "parent_entry_id": { "type": "string" },
                    "target_base_url": { "type": "string" },
                    "method": { "type": "string" },
                    "path": { "type": "string" },
                    "headers": {
                        "type": "array",
                        "items": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 2 }
                    },
                    "body": { "type": "string" }
                }
            }),
            local_mutate,
        ),
        tool_def(
            "traffic_diff",
            "Compute a structured header and line-by-line body diff between two captured traffic entries.",
            json!({
                "type": "object",
                "required": ["left_id", "right_id"],
                "properties": {
                    "left_id": { "type": "string" },
                    "right_id": { "type": "string" }
                }
            }),
            ro,
        ),
        tool_def(
            "traffic_clear",
            "Clear captured traffic entries globally or for a specific tunnel scope_key.",
            json!({
                "type": "object",
                "properties": { "tunnel": { "type": "string" } }
            }),
            destructive,
        ),
        tool_def(
            "capture_toggle",
            "Pause or resume traffic recording for a tunnel scope_key while keeping the tunnel live.",
            json!({
                "type": "object",
                "required": ["scope_key", "paused"],
                "properties": {
                    "scope_key": { "type": "string" },
                    "paused": { "type": "boolean" }
                }
            }),
            local_mutate,
        ),
        tool_def(
            "breakpoints_list",
            "List configured mid-flight breakpoint rules and currently paused requests.",
            json!({ "type": "object", "properties": {} }),
            ro,
        ),
        tool_def(
            "breakpoint_upsert",
            "Create or update a mid-flight breakpoint rule.",
            json!({
                "type": "object",
                "required": ["path_pattern"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "enabled": { "type": "boolean" },
                    "scope_key": { "type": "string" },
                    "method": { "type": "string" },
                    "path_pattern": { "type": "string" }
                }
            }),
            local_mutate,
        ),
        tool_def(
            "breakpoint_resolve",
            "Resolve a paused mid-flight request (action: continue, respond, or abort).",
            json!({
                "type": "object",
                "required": ["pause_id", "resolution"],
                "properties": {
                    "pause_id": { "type": "string" },
                    "resolution": { "type": "object" }
                }
            }),
            local_mutate,
        ),
        tool_def(
            "mocks_list",
            "List configured local HTTP mock rules.",
            json!({ "type": "object", "properties": {} }),
            ro,
        ),
        tool_def(
            "mock_upsert",
            "Create or update a local HTTP mock rule.",
            json!({
                "type": "object",
                "required": ["path_pattern"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "enabled": { "type": "boolean" },
                    "scope_key": { "type": "string" },
                    "method": { "type": "string" },
                    "path_pattern": { "type": "string" },
                    "status": { "type": "integer" },
                    "headers": {
                        "type": "array",
                        "items": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 2 }
                    },
                    "body": { "type": "string" },
                    "delay_ms": { "type": "integer" }
                }
            }),
            local_mutate,
        ),
        tool_def(
            "mock_delete",
            "Delete a local HTTP mock rule by ID.",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }),
            destructive,
        ),
        tool_def(
            "inbox_list",
            "List queued Cloud Webhook Inbox deliveries for the active Cloud profile (strictly redacted).",
            json!({
                "type": "object",
                "properties": {
                    "profile": { "type": "string" },
                    "limit": { "type": "integer" }
                }
            }),
            ro,
        ),
        tool_def(
            "inbox_replay",
            "Trigger replay of a queued Cloud Webhook Inbox delivery by ID.",
            json!({
                "type": "object",
                "required": ["delivery_id"],
                "properties": {
                    "profile": { "type": "string" },
                    "delivery_id": { "type": "string" }
                }
            }),
            local_mutate,
        ),
    ];

    let filtered: Vec<Value> = if read_only {
        all.into_iter()
            .filter(|t| {
                t.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| !is_mutating_tool(n))
            })
            .collect()
    } else {
        all
    };

    json!({ "tools": filtered })
}

/// Dispatches an MCP `tools/call` invocation against `telporad`, enforcing `--read-only`,
/// `TunnelOrigin::Mcp` guardrails, and strict secret redaction on all outputs.
pub async fn call_tool(
    daemon: &DaemonClient,
    read_only: bool,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    if read_only && is_mutating_tool(name) {
        return Err(format!(
            "tool '{name}' is disabled because MCP server is running in --read-only mode"
        ));
    }

    let result: Value = match name {
        "tunnels_list" => json!(daemon.tunnels_list().await?),
        "tunnel_start_http" => {
            let target = req_str(args, "target")?;
            let policy = TunnelPolicyConfig {
                bearer_token: opt_str(args, "bearer_token"),
                ..TunnelPolicyConfig::default()
            };
            let snap = daemon
                .tunnels_start_http(&StartHttpTunnelRequest {
                    profile: opt_str(args, "profile"),
                    target,
                    region: opt_str(args, "region"),
                    prevent_cors: args
                        .get("prevent_cors")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    policy,
                    origin: TunnelOrigin::Mcp,
                    ..StartHttpTunnelRequest::default()
                })
                .await?;
            json!(snap)
        }
        "tunnel_start_tcp" => {
            let target = req_str(args, "target")?;
            let snap = daemon
                .tunnels_start_tcp(&StartTcpTunnelRequest {
                    profile: opt_str(args, "profile"),
                    target,
                    remote_port: args
                        .get("port")
                        .and_then(Value::as_u64)
                        .and_then(|p| u16::try_from(p).ok()),
                    region: opt_str(args, "region"),
                    origin: TunnelOrigin::Mcp,
                    ..StartTcpTunnelRequest::default()
                })
                .await?;
            json!(snap)
        }
        "tunnel_start_static" => {
            let folder_path = req_str(args, "folder_path")?;
            let snap = daemon
                .tunnels_start_static(&StartStaticFolderRequest {
                    profile: opt_str(args, "profile"),
                    folder_path,
                    spa: args.get("spa").and_then(Value::as_bool).unwrap_or(false),
                    dir_listing: args
                        .get("dir_listing")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    origin: TunnelOrigin::Mcp,
                    ..StartStaticFolderRequest::default()
                })
                .await?;
            json!(snap)
        }
        "tunnel_stop" => {
            if args.get("all").and_then(Value::as_bool).unwrap_or(false) {
                daemon.tunnels_stop_all().await?;
                json!({ "stopped_all": true })
            } else if let Some(id) = opt_str(args, "id") {
                let ok = daemon.tunnels_stop(&id).await?;
                json!({ "stopped": ok, "id": id })
            } else if let Some(query) = opt_str(args, "query") {
                json!(daemon.tunnels_stop_query(&query).await?)
            } else {
                return Err("tunnel_stop requires 'id', 'query', or 'all: true'".to_owned());
            }
        }
        "services_discover" => json!(daemon.services_discover().await?),
        "traffic_list" => {
            let filter = EntryFilter {
                tunnel: opt_str(args, "tunnel"),
                method: opt_str(args, "method"),
                status_min: args
                    .get("status_min")
                    .and_then(Value::as_u64)
                    .and_then(|n| u16::try_from(n).ok()),
                status_max: args
                    .get("status_max")
                    .and_then(Value::as_u64)
                    .and_then(|n| u16::try_from(n).ok()),
                provider: opt_str(args, "provider"),
                search: opt_str(args, "search"),
                limit: args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .or(Some(25)),
            };
            let entries = daemon.inspector_list(&filter).await?;
            let sanitized: Vec<_> = entries.iter().map(|e| e.for_ai()).collect();
            json!(sanitized)
        }
        "traffic_get" => {
            let id = parse_uuid(req_str(args, "id")?)?;
            let entry = daemon.inspector_get(id).await?;
            json!(entry.for_ai())
        }
        "traffic_replay" => {
            let id = parse_uuid(req_str(args, "id")?)?;
            let target = match opt_str(args, "target") {
                Some(raw) => Some(validate_mcp_replay_url(daemon, &raw).await?),
                None => None,
            };
            let replayed = daemon.inspector_replay(id, target.as_deref()).await?;
            json!(replayed.for_ai())
        }
        "traffic_replay_modified" => {
            let raw_target = req_str(args, "target_base_url")?;
            let target_base_url = validate_mcp_replay_url(daemon, &raw_target).await?;
            let headers: Vec<(String, String)> = args
                .get("headers")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|pair| {
                            let a = pair.as_array()?;
                            Some((
                                a.first()?.as_str()?.to_owned(),
                                a.get(1)?.as_str()?.to_owned(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let payload = ReplayModifiedPayload {
                parent_entry_id: opt_str(args, "parent_entry_id")
                    .and_then(|s| Uuid::parse_str(&s).ok()),
                target_base_url,
                method: req_str(args, "method")?,
                path: req_str(args, "path")?,
                headers,
                body: opt_str(args, "body").unwrap_or_default().into_bytes(),
            };
            let replayed = daemon.inspector_replay_modified(&payload).await?;
            json!(replayed.for_ai())
        }
        "traffic_diff" => {
            let left_id = parse_uuid(req_str(args, "left_id")?)?;
            let right_id = parse_uuid(req_str(args, "right_id")?)?;
            json!(daemon.inspector_diff(left_id, right_id).await?)
        }
        "traffic_clear" => {
            let tunnel = opt_str(args, "tunnel");
            daemon.inspector_clear(tunnel.as_deref()).await?;
            json!({ "cleared": true })
        }
        "capture_toggle" => {
            let scope_key = req_str(args, "scope_key")?;
            let paused = args
                .get("paused")
                .and_then(Value::as_bool)
                .ok_or_else(|| "missing boolean 'paused'".to_owned())?;
            let paused_scopes = daemon
                .inspector_set_capture_paused(&scope_key, paused)
                .await?;
            json!({ "paused_scopes": paused_scopes })
        }
        "breakpoints_list" => {
            let rules = daemon.breakpoints_list().await?;
            let paused = daemon.breakpoints_paused().await?;
            json!({ "rules": rules, "paused": paused })
        }
        "breakpoint_upsert" => {
            let rule = BreakpointRule {
                id: opt_str(args, "id").unwrap_or_default(),
                name: opt_str(args, "name").unwrap_or_default(),
                enabled: args.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                scope_key: opt_str(args, "scope_key"),
                method: opt_str(args, "method"),
                path_pattern: req_str(args, "path_pattern")?,
            };
            json!(daemon.breakpoints_upsert(&rule).await?)
        }
        "breakpoint_resolve" => {
            let pause_id = req_str(args, "pause_id")?;
            let resolution: BreakpointResolution = serde_json::from_value(
                args.get("resolution")
                    .cloned()
                    .ok_or_else(|| "missing 'resolution' object".to_owned())?,
            )
            .map_err(|e| format!("invalid resolution: {e}"))?;
            let resolved = daemon.breakpoints_resolve(&pause_id, resolution).await?;
            json!({ "resolved": resolved })
        }
        "mocks_list" => json!(daemon.mocks_list().await?),
        "mock_upsert" => {
            let headers: Vec<(String, String)> = args
                .get("headers")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|pair| {
                            let a = pair.as_array()?;
                            Some((
                                a.first()?.as_str()?.to_owned(),
                                a.get(1)?.as_str()?.to_owned(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let rule = MockRule {
                id: opt_str(args, "id").unwrap_or_default(),
                name: opt_str(args, "name").unwrap_or_default(),
                enabled: args.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                scope_key: opt_str(args, "scope_key"),
                method: opt_str(args, "method"),
                path_pattern: req_str(args, "path_pattern")?,
                status: args
                    .get("status")
                    .and_then(Value::as_u64)
                    .and_then(|s| u16::try_from(s).ok())
                    .unwrap_or(200),
                headers,
                body: opt_str(args, "body").unwrap_or_default(),
                delay_ms: args.get("delay_ms").and_then(Value::as_u64).unwrap_or(0),
            };
            json!(daemon.mocks_upsert(&rule).await?)
        }
        "mock_delete" => {
            let id = req_str(args, "id")?;
            json!({ "deleted": daemon.mocks_delete(&id).await? })
        }
        "inbox_list" => {
            let api = mcp_cloud_api(opt_str(args, "profile").as_deref())?;
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok());
            api.list_inbox(limit).await?
        }
        "inbox_replay" => {
            let api = mcp_cloud_api(opt_str(args, "profile").as_deref())?;
            let delivery_id = req_str(args, "delivery_id")?;
            api.replay_inbox(&delivery_id).await?
        }
        other => return Err(format!("unknown MCP tool '{other}'")),
    };

    Ok(json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(&result).unwrap_or_else(|_| "{}".to_owned())
        }]
    }))
}

fn mcp_cloud_api(profile_name: Option<&str>) -> Result<ControlPlaneApi, String> {
    let store = ProfileStore::load_default().map_err(|e| e.to_string())?;
    let profile = store.resolve(profile_name).map_err(|e| e.to_string())?;
    let keychain = Keychain::default_system().map_err(|e| e.to_string())?;
    // Strictly uses the dedicated `TokenSlot::Mcp` slot — NEVER touches `tlp_usr_`.
    ControlPlaneApi::from_profile(profile, &keychain, TokenSlot::Mcp)
}

fn req_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("missing required string argument '{key}'"))
}

fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

async fn validate_mcp_replay_url(
    daemon: &DaemonClient,
    raw_target: &str,
) -> Result<String, String> {
    let trimmed = raw_target.trim().trim_end_matches('/');
    let with_scheme = if let Ok(port) = trimmed.parse::<u16>() {
        format!("http://127.0.0.1:{port}")
    } else if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    };
    let parsed = url::Url::parse(&with_scheme)
        .map_err(|e| format!("invalid MCP replay target '{raw_target}': {e}"))?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(format!(
            "unsupported MCP replay scheme '{scheme}' (must be http or https)"
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("MCP replay URL must not contain embedded credentials".to_owned());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "MCP replay target is missing host".to_owned())?;
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| "MCP replay target is missing port".to_owned())?;
    let host_check = if host == "[::1]" { "127.0.0.1" } else { host };
    let host_port = format!("{host_check}:{port}");
    crate::mcp::validate_mcp_target(&host_port).map_err(|e| e.to_string())?;
    if crate::mcp::is_hard_blocked_port(port) {
        let pol = daemon.mcp_policy_get().await?;
        if !pol.overrides.iter().any(|o| o.port == port) {
            return Err(format!(
                "port {port} is hard-blocked for MCP replay (require out-of-band human confirmation)"
            ));
        }
    }
    let formatted_host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    Ok(format!("{scheme}://{formatted_host}:{port}"))
}

fn parse_uuid(raw: String) -> Result<Uuid, String> {
    Uuid::parse_str(&raw).map_err(|_| format!("invalid UUID '{raw}'"))
}
