//! 20 live daemon-backed Local MCP tools with official `ToolAnnotations`, `--read-only`
//! enforcement, `origin = TunnelOrigin::Mcp` D14 security guardrails, and strict always-redacted
//! AI outputs (zero `--include-secrets` bypass).

use serde_json::{Value, json};
use uuid::Uuid;

use crate::api_client::ControlPlaneApi;
use crate::daemon::client::DaemonClient;
use crate::inspector::breakpoints::{
    BreakpointCondition, BreakpointPhase, BreakpointResolution, BreakpointRule, PathMatchMode,
    TimeoutAction, WsDirectionFilter, parse_quick_filter,
};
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
    "breakpoint_delete",
    "breakpoint_set_global",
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
            "Discover running local dev servers on 127.0.0.1, local dev environment sites (Lerd, Yerd, Herd, Valet, Flock, DDEV, Lando, LocalWP, DevKinsta, ServBay, Laragon, FlyEnv, MAMP, XAMPP, Homebrew), and Docker/Podman Compose ports.",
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
            "Create or update a mid-flight HTTP/WebSocket breakpoint rule (supports Request, Response, Both, WebSocket, composable conditions, quick_filter, one-shot max_hits, and timeouts).",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "enabled": { "type": "boolean" },
                    "phase": { "type": "string", "enum": ["request", "response", "both", "websocket"] },
                    "ws_direction": { "type": "string", "enum": ["both", "client_to_server", "server_to_client"] },
                    "scope_key": { "type": "string" },
                    "method": { "type": "string" },
                    "path_pattern": { "type": "string" },
                    "path_match_mode": { "type": "string", "enum": ["glob", "regex", "exact", "prefix"] },
                    "conditions": { "type": "array", "items": { "type": "object" } },
                    "quick_filter": { "type": "string" },
                    "skip_binary_assets": { "type": "boolean" },
                    "max_hits": { "type": "integer" },
                    "timeout_secs": { "type": "integer" },
                    "timeout_action": { "type": "string", "enum": ["continue", "abort"] }
                }
            }),
            local_mutate,
        ),
        tool_def(
            "breakpoint_delete",
            "Delete a mid-flight breakpoint rule by ID.",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }),
            destructive,
        ),
        tool_def(
            "breakpoint_set_global",
            "Enable or mute all breakpoints globally without modifying individual rules.",
            json!({
                "type": "object",
                "required": ["enabled"],
                "properties": { "enabled": { "type": "boolean" } }
            }),
            local_mutate,
        ),
        tool_def(
            "breakpoint_resolve",
            "Resolve a paused mid-flight request, response, or WebSocket frame (action: continue, continue_response, respond, continue_ws_frame, drop_ws_frame, or abort).",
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
            validate_mcp_static_folder(&folder_path)?;
            let snap = daemon
                .tunnels_start_static(&StartStaticFolderRequest {
                    profile: opt_str(args, "profile"),
                    folder_path,
                    spa: args.get("spa").and_then(Value::as_bool).unwrap_or(false),
                    // Never allow AI agents to publish directory listings publicly (`RUST-C5`).
                    dir_listing: false,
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
            let raw_target = opt_str(args, "target").ok_or_else(|| {
                "traffic_replay via MCP requires an explicit loopback 'target' (e.g. 'http://127.0.0.1:3000')".to_owned()
            })?;
            let target = validate_mcp_replay_url(daemon, &raw_target).await?;
            let replayed = daemon.inspector_replay(id, Some(&target)).await?;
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
            let raw = json!(daemon.inspector_diff(left_id, right_id).await?);
            redact_ai_json(raw)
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
            let paused: Vec<Value> = daemon
                .breakpoints_paused()
                .await?
                .into_iter()
                .map(|p| p.for_ai())
                .collect();
            let global = daemon
                .breakpoints_global_status()
                .await
                .map(|s| s.enabled)
                .unwrap_or(true);
            json!({ "global_enabled": global, "rules": rules, "paused": paused })
        }
        "breakpoint_upsert" => {
            let mut rule = BreakpointRule {
                id: opt_str(args, "id").unwrap_or_default(),
                name: opt_str(args, "name").unwrap_or_default(),
                enabled: args.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                scope_key: opt_str(args, "scope_key"),
                method: opt_str(args, "method"),
                path_pattern: opt_str(args, "path_pattern").unwrap_or_else(|| "*".to_owned()),
                skip_binary_assets: args
                    .get("skip_binary_assets")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                max_hits: args.get("max_hits").and_then(Value::as_u64),
                timeout_secs: args.get("timeout_secs").and_then(Value::as_u64),
                ..Default::default()
            };
            if let Some(qf) = opt_str(args, "quick_filter") {
                let patch = parse_quick_filter(&qf)?;
                if let Some(p) = patch.phase {
                    rule.phase = p;
                }
                if let Some(m) = patch.method {
                    rule.method = Some(m);
                }
                if let Some(pat) = patch.path_pattern {
                    rule.path_pattern = pat;
                }
                if let Some(mode) = patch.path_match_mode {
                    rule.path_match_mode = mode;
                }
                rule.conditions.extend(patch.conditions);
                if rule.max_hits.is_none() {
                    rule.max_hits = patch.max_hits;
                }
            }
            if let Some(v) = args.get("phase") {
                rule.phase = serde_json::from_value::<BreakpointPhase>(v.clone())
                    .map_err(|e| format!("invalid phase: {e}"))?;
            }
            if let Some(v) = args.get("ws_direction") {
                rule.ws_direction = serde_json::from_value::<WsDirectionFilter>(v.clone())
                    .map_err(|e| format!("invalid ws_direction: {e}"))?;
            }
            if let Some(v) = args.get("path_match_mode") {
                rule.path_match_mode = serde_json::from_value::<PathMatchMode>(v.clone())
                    .map_err(|e| format!("invalid path_match_mode: {e}"))?;
            }
            if let Some(v) = args.get("timeout_action") {
                rule.timeout_action = serde_json::from_value::<TimeoutAction>(v.clone())
                    .map_err(|e| format!("invalid timeout_action: {e}"))?;
            }
            if let Some(v) = args.get("conditions") {
                let extra = serde_json::from_value::<Vec<BreakpointCondition>>(v.clone())
                    .map_err(|e| format!("invalid conditions: {e}"))?;
                rule.conditions.extend(extra);
            }
            json!(daemon.breakpoints_upsert(&rule).await?)
        }
        "breakpoint_delete" => {
            let id = req_str(args, "id")?;
            json!({ "deleted": daemon.breakpoints_delete(&id).await? })
        }
        "breakpoint_set_global" => {
            let enabled = args
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or_else(|| "missing boolean 'enabled'".to_owned())?;
            json!(daemon.breakpoints_set_global(enabled).await?)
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
            redact_ai_json(api.list_inbox(limit).await?)
        }
        "inbox_replay" => {
            let api = mcp_cloud_api(opt_str(args, "profile").as_deref())?;
            let delivery_id = req_str(args, "delivery_id")?;
            if delivery_id.len() > 128
                || !delivery_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(
                    "invalid delivery_id: must contain only ASCII letters, digits, '-' or '_'"
                        .into(),
                );
            }
            redact_ai_json(api.replay_inbox(&delivery_id).await?)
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
    if crate::mcp::is_never_overridable_internal_port(port) {
        return Err(format!(
            "port {port} is an internal Telpora control port and cannot be targeted via MCP"
        ));
    }
    let host_check = if host == "[::1]" { "127.0.0.1" } else { host };
    let host_port = format!("{host_check}:{port}");
    crate::mcp::validate_mcp_target(&host_port).map_err(|e| e.to_string())?;
    let pol = daemon.mcp_policy_get().await?;
    let blocked = crate::mcp::is_hard_blocked_port(port) || pol.hard_blocked_ports.contains(&port);
    if blocked && !pol.overrides.iter().any(|o| o.port == port) {
        return Err(format!(
            "port {port} is hard-blocked for MCP replay (require out-of-band human confirmation)"
        ));
    }
    let formatted_host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    Ok(format!("{scheme}://{formatted_host}:{port}"))
}

/// Validates that `folder_path` is safe for an AI agent to publish via `tunnel_start_static`
/// (`RUST-C5`): blocks filesystem roots, system directories, home directory itself, dot-config
/// / credential directories (`~/.ssh`, `~/.config`, `~/.aws`, `~/.gnupg`, `~/.telpora`, etc.),
/// and directories containing credential files.
pub fn validate_mcp_static_folder(folder_path: &str) -> Result<std::path::PathBuf, String> {
    let raw = std::path::Path::new(folder_path.trim());
    let canon = std::fs::canonicalize(raw)
        .map_err(|e| format!("invalid static folder '{folder_path}': {e}"))?;
    if !canon.is_dir() {
        return Err(format!("'{}' is not a directory", canon.display()));
    }
    if canon.parent().is_none() {
        return Err("refusing to expose filesystem root via MCP".to_owned());
    }

    let blocked_system_roots = [
        "/etc",
        "/private/etc",
        "/var",
        "/private/var",
        "/proc",
        "/sys",
        "/dev",
        "/root",
        "/usr",
        "/bin",
        "/sbin",
        "/System",
        "/Library",
        "C:\\Windows",
        "C:\\ProgramData",
    ];
    for sys_root in blocked_system_roots {
        let p = std::path::Path::new(sys_root);
        let p_canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if canon == p
            || canon.starts_with(p)
            || p.starts_with(&canon)
            || canon == p_canon
            || canon.starts_with(&p_canon)
            || p_canon.starts_with(&canon)
        {
            return Err(format!(
                "refusing to expose protected system directory or ancestor '{}' via MCP",
                canon.display()
            ));
        }
    }

    // Block exact user-root directories (e.g., `/Users`, `/home`, `C:\Users`) without
    // blocking normal project subdirectories under them (`AUDIT-P1-1`).
    for user_root in ["/Users", "/home", "C:\\Users"] {
        let p = std::path::Path::new(user_root);
        let p_canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if canon == p || canon == p_canon {
            return Err(format!(
                "refusing to expose user root directory '{}' via MCP",
                canon.display()
            ));
        }
    }

    if let Some(home) = dirs::home_dir().and_then(|h| std::fs::canonicalize(h).ok()) {
        if canon == home || home.starts_with(&canon) {
            return Err(
                "refusing to expose user home directory or its ancestor via MCP".to_owned(),
            );
        }
        let sensitive_home_subdirs = [
            ".ssh", ".gnupg", ".aws", ".kube", ".docker", ".config", ".telpora", ".npm", ".cargo",
            "Library", "AppData",
        ];
        for sub in sensitive_home_subdirs {
            let blocked = home.join(sub);
            if canon == blocked || canon.starts_with(&blocked) || blocked.starts_with(&canon) {
                return Err(format!(
                    "refusing to expose sensitive directory '{}' via MCP",
                    canon.display()
                ));
            }
        }
    }

    if let Ok(raw_cfg) = crate::resolve_config_dir()
        && let Ok(cfg_dir) = std::fs::canonicalize(raw_cfg)
        && (canon == cfg_dir || canon.starts_with(&cfg_dir) || cfg_dir.starts_with(&canon))
    {
        return Err("refusing to expose Telpora configuration directory via MCP".to_owned());
    }

    let forbidden_files = [
        "credentials.toml",
        "mcp-oob.secret",
        "id_rsa",
        "id_ed25519",
        ".env",
        ".env.local",
        ".env.production",
    ];
    for fname in forbidden_files {
        if canon.join(fname).exists() {
            return Err(format!(
                "refusing to expose directory containing sensitive file '{fname}' via MCP"
            ));
        }
    }

    Ok(canon)
}

fn is_sensitive_ai_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "x-auth-token"
            | "x-telpora-token"
            | "x-telpora-secret"
            | "x-webhook-secret"
            | "x-hub-signature"
            | "x-hub-signature-256"
            | "stripe-signature"
            | "webhook-signature"
            | "password"
            | "secret"
            | "token"
            | "access_token"
            | "refresh_token"
    )
}

/// Recursively redacts sensitive headers/keys and scrubs secret token patterns from JSON
/// payloads returned to AI agents (`RUST-H14`).
fn redact_ai_json(val: Value) -> Value {
    match val {
        Value::String(s) => Value::String(crate::redact_secrets_for_sentry(&s)),
        Value::Array(arr) => {
            // Handle `[header_name, header_value]` 2-element string tuples.
            if arr.len() == 2
                && let (Some(k), Some(_)) = (arr[0].as_str(), arr[1].as_str())
                && is_sensitive_ai_key(k)
            {
                return Value::Array(vec![
                    Value::String(k.to_owned()),
                    Value::String("[REDACTED]".to_owned()),
                ]);
            }
            Value::Array(arr.into_iter().map(redact_ai_json).collect())
        }
        Value::Object(map) => {
            // Handle `{ "name": "authorization", "left": "...", "right": "..." }` diff rows.
            let is_sensitive_named = map
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(is_sensitive_ai_key);
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                if is_sensitive_ai_key(&k)
                    || (is_sensitive_named
                        && matches!(k.as_str(), "value" | "left" | "right" | "old" | "new"))
                {
                    out.insert(k, Value::String("[REDACTED]".to_owned()));
                } else {
                    out.insert(k, redact_ai_json(v));
                }
            }
            Value::Object(out)
        }
        other => other,
    }
}

fn parse_uuid(raw: String) -> Result<Uuid, String> {
    Uuid::parse_str(&raw).map_err(|_| format!("invalid UUID '{raw}'"))
}

#[cfg(test)]
mod audit_p1_tests {
    use super::validate_mcp_static_folder;

    #[test]
    fn audit_p1_1_validate_mcp_static_folder_allows_normal_project_dir_and_blocks_roots() {
        // Test under `$HOME` (macOS `/Users/<user>/...`, Linux `/home/<user>/...`, Windows `C:\Users\...`)
        // to prove normal user project folders are allowed while roots/home/system dirs remain blocked.
        let base = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
        let tmp = tempfile::Builder::new()
            .prefix(".telpora-test-mcp-")
            .tempdir_in(&base)
            .expect("tempdir in home");
        let project = tmp.path().join("my-static-site");
        std::fs::create_dir_all(&project).expect("create project dir");
        std::fs::write(project.join("index.html"), "<h1>ok</h1>").expect("write index.html");

        // Positive case: normal user project subdirectory MUST be allowed
        let ok = validate_mcp_static_folder(&project.to_string_lossy());
        assert!(
            ok.is_ok(),
            "Expected clean user project dir to be allowed, got: {ok:?}"
        );

        // Negative cases: filesystem root, user root, home dir, and system dirs MUST stay blocked
        assert!(validate_mcp_static_folder("/").is_err());
        if let Some(home) = dirs::home_dir() {
            assert!(validate_mcp_static_folder(&home.to_string_lossy()).is_err());
            if let Some(parent) = home.parent() {
                assert!(validate_mcp_static_folder(&parent.to_string_lossy()).is_err());
            }
        }
        if std::path::Path::new("/etc").exists() {
            assert!(validate_mcp_static_folder("/etc").is_err());
        }
    }
}
