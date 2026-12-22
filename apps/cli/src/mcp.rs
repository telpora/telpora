//! Local `telpora mcp` JSON-RPC 2.0 `stdio` MCP server (`clients.md §4.1`).
//!
//! Enforces strict anti-prompt-injection guardrails:
//! - Dedicated `TokenSlot::Mcp` (`tlp_mcp_`) Keychain isolation — NEVER touches `tlp_usr_`.
//! - Local `tlp_mcp_` privilege ceiling across both `cloud` and `server` profiles.
//! - `127.0.0.1` / `localhost` target allow-only + hard-blocked sensitive ports.
//! - Non-self-service user-level port allowlist requiring out-of-band human confirmation.
//! - Ephemeral subdomains & `30m` default auto-close TTL.
//! - Automatic header redaction & untrusted-data framing on all inspected/replayed payloads.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use telpora_client::detect::detect_local_servers;
use telpora_client::inspector::{DEFAULT_INSPECTOR_CAPACITY, Inspector};
use telpora_client::keychain::{Keychain, TokenSlot};
use telpora_client::mcp::{
    DEFAULT_MCP_TUNNEL_TTL_SECS, HARD_BLOCKED_PORTS, McpPortPolicy, ToolAnnotations,
    enforce_mcp_privilege_ceiling,
};
use telpora_client::profile::Profile;
use telpora_client::tunnel::{ReconnectPolicy, TunnelConfig, TunnelHandle, connect};
use telpora_protocol::{RouteKind, RouteRequest};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use uuid::Uuid;

const MCP_PROTOCOL_VERSION: &str = "2025-03-26";

/// Runtime configuration for the local `stdio` MCP server.
pub struct McpServerConfig {
    pub profile: Profile,
    pub keychain: Arc<Keychain>,
    pub allowlist_path: PathBuf,
    pub out_of_band_secret: Vec<u8>,
    pub inspector: Inspector,
    /// Optional explicit WebSocket URL override (defaults to `profile.websocket_connect_url()`).
    pub edge_ws_url_override: Option<String>,
}

impl McpServerConfig {
    /// Creates a new MCP server configuration with a fresh default-capacity [`Inspector`].
    #[must_use]
    pub fn new(
        profile: Profile,
        keychain: Arc<Keychain>,
        allowlist_path: PathBuf,
        out_of_band_secret: Vec<u8>,
    ) -> Self {
        Self {
            profile,
            keychain,
            allowlist_path,
            out_of_band_secret,
            inspector: Inspector::new(DEFAULT_INSPECTOR_CAPACITY),
            edge_ws_url_override: None,
        }
    }
}

struct ActiveMcpTunnel {
    id: String,
    session_id: Uuid,
    target: String,
    public_urls: Vec<String>,
    ttl_secs: u64,
    handle: TunnelHandle,
}

struct McpState {
    config: McpServerConfig,
    tunnels: Mutex<HashMap<String, ActiveMcpTunnel>>,
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    jsonrpc: String,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i32,
    message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolDefinition {
    name: &'static str,
    description: &'static str,
    input_schema: Value,
    annotations: ToolAnnotations,
}

/// Runs the local MCP JSON-RPC 2.0 server over process `stdin` / `stdout`.
pub async fn serve_stdio(config: McpServerConfig) -> telpora_client::Result<()> {
    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    serve_io(config, stdin, stdout).await
}

/// Runs the local MCP JSON-RPC 2.0 server over any async buffered reader and writer
/// (used directly by integration tests).
pub async fn serve_io<R, W>(
    config: McpServerConfig,
    mut reader: R,
    mut writer: W,
) -> telpora_client::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let state = Arc::new(McpState {
        config,
        tunnels: Mutex::new(HashMap::new()),
    });

    let mut line = String::new();
    loop {
        line.clear();
        let bytes = reader.read_line(&mut line).await?;
        if bytes == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<JsonRpcRequest>(trimmed) {
            Ok(req) => handle_request(&state, req).await,
            Err(err) => Some(JsonRpcResponse {
                jsonrpc: "2.0",
                id: Value::Null,
                result: None,
                error: Some(JsonRpcError {
                    code: -32700,
                    message: format!("parse error: {err}"),
                }),
            }),
        };

        if let Some(resp) = response {
            let mut encoded = serde_json::to_string(&resp)?;
            encoded.push('\n');
            writer.write_all(encoded.as_bytes()).await?;
            writer.flush().await?;
        }
    }

    // Cleanly shut down any active MCP-managed tunnels when the stdio stream closes.
    let mut tunnels = state.tunnels.lock().await;
    for (_, tunnel) in tunnels.drain() {
        tunnel.handle.shutdown();
    }

    Ok(())
}

async fn handle_request(state: &Arc<McpState>, req: JsonRpcRequest) -> Option<JsonRpcResponse> {
    if req.jsonrpc != "2.0" {
        return req
            .id
            .map(|id| error_response(id, -32600, "jsonrpc must be '2.0'"));
    }

    // Notifications carry no `id` and expect no response.
    let id = req.id?;

    match req.method.as_str() {
        "initialize" => Some(ok_response(
            id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "telpora",
                    "version": telpora_client::BUILD_VERSION
                }
            }),
        )),
        "ping" => Some(ok_response(id, json!({}))),
        "tools/list" => Some(ok_response(id, json!({ "tools": tool_definitions() }))),
        "tools/call" => {
            let name = req
                .params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            match call_tool(state, name, args).await {
                Ok(payload) => Some(ok_response(
                    id,
                    json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())
                        }],
                        "isError": false
                    }),
                )),
                Err(msg) => Some(ok_response(
                    id,
                    json!({
                        "content": [{
                            "type": "text",
                            "text": msg
                        }],
                        "isError": true
                    }),
                )),
            }
        }
        other => Some(error_response(
            id,
            -32601,
            &format!("method not found: {other}"),
        )),
    }
}

fn tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "start_tunnel",
            description: "Open an ephemeral local HTTP tunnel to a 127.0.0.1/localhost target (30m default auto-close TTL; sensitive ports hard-blocked unless human-confirmed out-of-band).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "Localhost target as '127.0.0.1:<port>' or 'localhost:<port>'" },
                    "ttl_secs": { "type": "integer", "minimum": 30, "maximum": 1800, "description": "Auto-close TTL in seconds (default 1800)" }
                },
                "required": ["target"]
            }),
            annotations: ToolAnnotations {
                read_only_hint: false,
                destructive_hint: false,
                open_world_hint: true,
            },
        },
        ToolDefinition {
            name: "stop_tunnel",
            description: "Close an active local tunnel opened by this MCP session.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "tunnel_id": { "type": "string", "description": "Tunnel ID returned by start_tunnel" }
                },
                "required": ["tunnel_id"]
            }),
            annotations: ToolAnnotations {
                read_only_hint: false,
                destructive_hint: true,
                open_world_hint: false,
            },
        },
        ToolDefinition {
            name: "list_tunnels",
            description: "List active local tunnels managed by this MCP session.",
            input_schema: json!({ "type": "object", "properties": {} }),
            annotations: ToolAnnotations {
                read_only_hint: true,
                destructive_hint: false,
                open_world_hint: false,
            },
        },
        ToolDefinition {
            name: "inspect_requests",
            description: "Read captured local HTTP traffic from the Inspector ring buffer with sensitive headers redacted and external payloads wrapped in untrusted-data framing.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "description": "Maximum number of recent exchanges to return (default 20)" }
                }
            }),
            annotations: ToolAnnotations {
                read_only_hint: true,
                destructive_hint: false,
                open_world_hint: false,
            },
        },
        ToolDefinition {
            name: "replay_request",
            description: "Replay a captured HTTP request to a validated 127.0.0.1/localhost target and return the AI-sanitized response.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "request_id": { "type": "string", "description": "UUID of the captured request to replay" },
                    "target": { "type": "string", "description": "Localhost target as '127.0.0.1:<port>' or 'localhost:<port>'" }
                },
                "required": ["request_id", "target"]
            }),
            annotations: ToolAnnotations {
                read_only_hint: false,
                destructive_hint: false,
                open_world_hint: false,
            },
        },
        ToolDefinition {
            name: "detect_local_ports",
            description: "Probe common localhost development ports to discover running local dev servers.",
            input_schema: json!({ "type": "object", "properties": {} }),
            annotations: ToolAnnotations {
                read_only_hint: true,
                destructive_hint: false,
                open_world_hint: false,
            },
        },
        ToolDefinition {
            name: "server_status",
            description: "Show active profile edition, server URL, active MCP tunnel count, and hard-blocked port policy (never exposes tokens).",
            input_schema: json!({ "type": "object", "properties": {} }),
            annotations: ToolAnnotations {
                read_only_hint: true,
                destructive_hint: false,
                open_world_hint: false,
            },
        },
    ]
}

async fn call_tool(state: &Arc<McpState>, name: &str, args: Value) -> Result<Value, String> {
    match name {
        "start_tunnel" => tool_start_tunnel(state, args).await,
        "stop_tunnel" => tool_stop_tunnel(state, args).await,
        "list_tunnels" => tool_list_tunnels(state).await,
        "inspect_requests" => tool_inspect_requests(state, args),
        "replay_request" => tool_replay_request(state, args).await,
        "detect_local_ports" => tool_detect_local_ports().await,
        "server_status" => tool_server_status(state).await,
        other => Err(format!("unknown tool: {other}")),
    }
}

fn load_verified_policy(state: &McpState) -> Result<McpPortPolicy, String> {
    McpPortPolicy::reject_project_config(&state.config.allowlist_path)
        .map_err(|e| e.to_string())?;
    McpPortPolicy::load(&state.config.allowlist_path).map_err(|e| e.to_string())
}

async fn tool_start_tunnel(state: &Arc<McpState>, args: Value) -> Result<Value, String> {
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required string parameter 'target'".to_owned())?;

    // Reject reserved subdomain hijacking attempts: agent-opened tunnels are strictly ephemeral.
    if args.get("subdomain").is_some() || args.get("domain").is_some() {
        return Err(
            "MCP-opened tunnels are strictly ephemeral and cannot claim reserved subdomains or custom domains".into(),
        );
    }

    let policy = load_verified_policy(state)?;
    let validated_addr = policy
        .validate_target_and_port(target, &state.config.out_of_band_secret)
        .map_err(|e| e.to_string())?;

    let requested_ttl = args
        .get("ttl_secs")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_MCP_TUNNEL_TTL_SECS);
    let ttl_secs = requested_ttl.clamp(30, DEFAULT_MCP_TUNNEL_TTL_SECS);

    let ws_url = match &state.config.edge_ws_url_override {
        Some(url) => url.clone(),
        None => state
            .config
            .profile
            .websocket_connect_url()
            .map_err(|e| e.to_string())?,
    };

    // Resolve token strictly from the isolated `TokenSlot::Mcp` slot (NEVER `TokenSlot::Interactive`).
    let token = state
        .config
        .keychain
        .resolve_token(&state.config.profile, TokenSlot::Mcp, &ws_url)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            "no MCP token configured in the dedicated MCP Keychain slot (run `telpora auth login --mcp`)"
                .to_owned()
        })?;

    // Defense-in-depth local privilege ceiling enforcement.
    let scopes = vec!["tunnel:http".into(), "inspector:read".into()];
    enforce_mcp_privilege_ceiling(state.config.profile.edition, &token, &scopes)
        .map_err(|e| e.to_string())?;

    let route_id = format!("mcp_{}", Uuid::new_v4().simple());
    let handle = connect(TunnelConfig {
        edge_ws_url: ws_url,
        token,
        token_provider: None,
        workspace_id: state.config.profile.workspace_id,
        client_version: telpora_client::BUILD_VERSION.to_owned(),
        requested_region: state.config.profile.default_region.clone(),
        routes: vec![RouteRequest {
            id: route_id.clone(),
            kind: RouteKind::Http,
            subdomain: None,
            domain: None,
            port: None,
            target: validated_addr.to_string(),
            policy: None,
            extra: None,
        }],
        reconnect: ReconnectPolicy::default(),
        inspector: Some(state.config.inspector.clone()),
    })
    .await
    .map_err(|e| e.to_string())?;

    let grant = handle
        .current_grant()
        .ok_or_else(|| "tunnel connected without an active Grant".to_owned())?;
    let public_urls: Vec<String> = grant
        .routes
        .iter()
        .filter_map(|r| r.host.as_ref().map(|h| format!("https://{h}")))
        .collect();

    let tunnel_id = format!("tun_{}", Uuid::new_v4().simple());
    let entry = ActiveMcpTunnel {
        id: tunnel_id.clone(),
        session_id: grant.session_id,
        target: validated_addr.to_string(),
        public_urls: public_urls.clone(),
        ttl_secs,
        handle: handle.clone(),
    };
    state.tunnels.lock().await.insert(tunnel_id.clone(), entry);

    // Enforce auto-close TTL on agent-opened tunnels.
    let state_weak = Arc::downgrade(state);
    let tid_clone = tunnel_id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(ttl_secs)).await;
        handle.shutdown();
        if let Some(st) = state_weak.upgrade() {
            st.tunnels.lock().await.remove(&tid_clone);
        }
    });

    Ok(json!({
        "tunnel_id": tunnel_id,
        "session_id": grant.session_id,
        "target": validated_addr.to_string(),
        "public_urls": public_urls,
        "ephemeral": true,
        "ttl_secs": ttl_secs
    }))
}

async fn tool_stop_tunnel(state: &Arc<McpState>, args: Value) -> Result<Value, String> {
    let tunnel_id = args
        .get("tunnel_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required string parameter 'tunnel_id'".to_owned())?;

    let removed = state.tunnels.lock().await.remove(tunnel_id);
    match removed {
        Some(tunnel) => {
            tunnel.handle.shutdown();
            Ok(json!({ "stopped": true, "tunnel_id": tunnel.id }))
        }
        None => Err(format!("tunnel '{tunnel_id}' not found")),
    }
}

async fn tool_list_tunnels(state: &Arc<McpState>) -> Result<Value, String> {
    let tunnels = state.tunnels.lock().await;
    let items: Vec<Value> = tunnels
        .values()
        .map(|t| {
            json!({
                "tunnel_id": t.id,
                "session_id": t.session_id,
                "target": t.target,
                "public_urls": t.public_urls,
                "ttl_secs": t.ttl_secs,
                "active": !t.handle.is_closed()
            })
        })
        .collect();
    Ok(json!({ "tunnels": items }))
}

fn tool_inspect_requests(state: &McpState, args: Value) -> Result<Value, String> {
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map_or(20, |n| usize::try_from(n).unwrap_or(20).clamp(1, 100));

    // Mandatory AI output hygiene: redact sensitive headers & wrap payloads in untrusted-data framing.
    let sanitized: Vec<_> = state
        .config
        .inspector
        .list()
        .into_iter()
        .take(limit)
        .map(|ex| ex.for_ai())
        .collect();

    Ok(json!({ "requests": sanitized }))
}

async fn tool_replay_request(state: &Arc<McpState>, args: Value) -> Result<Value, String> {
    let id_str = args
        .get("request_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required string parameter 'request_id'".to_owned())?;
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required string parameter 'target'".to_owned())?;

    let req_id = Uuid::parse_str(id_str).map_err(|e| format!("invalid request_id UUID: {e}"))?;

    let policy = load_verified_policy(state)?;
    let addr = policy
        .validate_target_and_port(target, &state.config.out_of_band_secret)
        .map_err(|e| e.to_string())?;

    let replayed = state
        .config
        .inspector
        .replay(req_id, &format!("http://{addr}"))
        .await
        .map_err(|e| e.to_string())?;

    Ok(json!({ "replayed": replayed.for_ai() }))
}

async fn tool_detect_local_ports() -> Result<Value, String> {
    let servers = detect_local_servers(Duration::from_millis(200)).await;
    Ok(json!({ "servers": servers }))
}

async fn tool_server_status(state: &Arc<McpState>) -> Result<Value, String> {
    let active_tunnels = state.tunnels.lock().await.len();
    Ok(json!({
        "profile": state.config.profile.name,
        "server_url": state.config.profile.server_url,
        "edition": state.config.profile.edition,
        "active_tunnels": active_tunnels,
        "default_ttl_secs": DEFAULT_MCP_TUNNEL_TTL_SECS,
        "hard_blocked_ports": HARD_BLOCKED_PORTS
    }))
}

fn ok_response(id: Value, result: Value) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: Some(result),
        error: None,
    }
}

fn error_response(id: Value, code: i32, message: &str) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: None,
        error: Some(JsonRpcError {
            code,
            message: message.to_owned(),
        }),
    }
}
