//! Local MCP v2 (`clients.md §6.1`):
//! - 100% preserved D14 security guardrails (`127.0.0.1`-only, sensitive port hard-blocks,
//!   non-self-service HMAC out-of-band human port allowlist, `tlp_mcp_` slot & scope ceiling,
//!   30m ephemeral TTL, official `ToolAnnotations`, strict always-redacted AI outputs).
//! - Full daemon-backed 20-tool / 5-resource / 4-prompt JSON-RPC 2.0 MCP server supporting
//!   both `stdio` and loopback Streamable HTTP (`--http 127.0.0.1:4041`) + `--read-only`.
//! - `telpora mcp expose` stdio-to-HTTPS bridge (`expose`) and 1-click IDE config installer (`client_configs`).

pub mod client_configs;
pub mod expose;
pub mod resources;
pub mod tools;

use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use telpora_protocol::{Edition, TokenPrefix};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::daemon::client::DaemonClient;
use crate::{Error, Result};

/// Default auto-close TTL (30 minutes) for agent-opened tunnels.
pub const DEFAULT_MCP_TUNNEL_TTL_SECS: u64 = 1800;

/// Sensitive local ports hard-blocked by default for MCP `open_tunnel`.
pub const HARD_BLOCKED_PORTS: &[u16] = &[
    22,    // SSH
    2375,  // Docker daemon (unencrypted)
    2376,  // Docker daemon (TLS)
    3306,  // MySQL / MariaDB
    4040,  // Telpora Local Inspector (POST-C6)
    4041,  // Telpora Local MCP HTTP (POST-C6)
    5432,  // PostgreSQL
    6379,  // Redis
    9200,  // Elasticsearch
    27017, // MongoDB
];

/// Internal Telpora control ports that can NEVER be overridden via MCP port allowlist (`POST-C6`).
pub fn is_never_overridable_internal_port(port: u16) -> bool {
    matches!(port, 4040 | 4041)
}

/// Maximum local privilege ceiling allowed for `telpora mcp` sessions across both `cloud` and
/// self-hosted `server` profiles.
pub const MCP_ALLOWED_SCOPES: &[&str] = &[
    "tunnel:http",
    "inspector:read",
    "inspector:replay",
    "tunnels:read",
    "inbox:read",
    "traces:read",
    "traces:share",
];

const ALLOWLIST_FILE_NAME: &str = "mcp-allowlist.toml";

/// Official MCP `ToolAnnotations` metadata declared on every Telpora MCP tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolAnnotations {
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub open_world_hint: bool,
}

/// Validates that an MCP target strictly points to `127.0.0.1` or `localhost`.
///
/// Explicitly rejects LAN/RFC1918 (`10/8`, `172.16/12`, `192.168/16`), link-local / cloud metadata
/// (`169.254/16`), wildcard (`0.0.0.0`), IPv6 non-loopback, public IPs, and non-localhost hostnames.
pub fn validate_mcp_target(target: &str) -> Result<SocketAddr> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err(Error::McpPolicy("target must not be empty".into()));
    }
    if trimmed.contains("://") || trimmed.contains('/') || trimmed.contains('@') {
        return Err(Error::McpPolicy(
            "MCP target must be '127.0.0.1:<port>' or 'localhost:<port>' (no URL scheme or path)"
                .into(),
        ));
    }

    let (host, port_str) = trimmed.rsplit_once(':').ok_or_else(|| {
        Error::McpPolicy(format!(
            "target '{trimmed}' must include an explicit :<port>"
        ))
    })?;

    if host.contains('[') || host.contains(']') {
        return Err(Error::McpPolicy(format!(
            "target host '{host}' is not permitted; only 127.0.0.1 or localhost is allowed"
        )));
    }

    let port: u16 = port_str
        .parse()
        .map_err(|_| Error::McpPolicy(format!("invalid port '{port_str}'")))?;
    if port == 0 {
        return Err(Error::McpPolicy("port 0 is not permitted".into()));
    }

    let host_lower = host.to_ascii_lowercase();
    if host_lower == "localhost" {
        return Ok(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
    }

    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if ip == IpAddr::V4(Ipv4Addr::LOCALHOST) {
            return Ok(SocketAddr::new(ip, port));
        }
        return Err(Error::McpPolicy(format!(
            "non-localhost IP '{ip}' is forbidden for MCP tunnels (only 127.0.0.1/localhost allowed)"
        )));
    }

    Err(Error::McpPolicy(format!(
        "target host '{host}' is forbidden for MCP tunnels (only 127.0.0.1/localhost allowed)"
    )))
}

/// Returns `true` if `port` is in the default sensitive hard-block list.
#[must_use]
pub fn is_hard_blocked_port(port: u16) -> bool {
    HARD_BLOCKED_PORTS.contains(&port)
}

/// A single out-of-band human-confirmed override for an otherwise hard-blocked local port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortAllowlistEntry {
    pub port: u16,
    pub reason: String,
    pub confirmed_by: String,
    pub confirmed_at_unix: i64,
    pub confirmation_digest: String,
}

impl PortAllowlistEntry {
    /// Computes the canonical out-of-band confirmation digest for this override entry.
    #[must_use]
    pub fn compute_digest(
        port: u16,
        reason: &str,
        confirmed_by: &str,
        confirmed_at_unix: i64,
        out_of_band_secret: &[u8],
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"telpora-mcp-port-override-v1:");
        hasher.update(port.to_be_bytes());
        hasher.update(b":");
        hasher.update(reason.as_bytes());
        hasher.update(b":");
        hasher.update(confirmed_by.as_bytes());
        hasher.update(b":");
        hasher.update(confirmed_at_unix.to_be_bytes());
        hasher.update(b":");
        hasher.update(out_of_band_secret);
        hex::encode(hasher.finalize())
    }

    /// Creates a freshly human-confirmed port override entry.
    #[must_use]
    pub fn confirm(
        port: u16,
        reason: impl Into<String>,
        confirmed_by: impl Into<String>,
        confirmed_at_unix: i64,
        out_of_band_secret: &[u8],
    ) -> Self {
        let reason = reason.into();
        let confirmed_by = confirmed_by.into();
        let confirmation_digest = Self::compute_digest(
            port,
            &reason,
            &confirmed_by,
            confirmed_at_unix,
            out_of_band_secret,
        );
        Self {
            port,
            reason,
            confirmed_by,
            confirmed_at_unix,
            confirmation_digest,
        }
    }

    /// Verifies that this entry carries a valid out-of-band confirmation digest (constant-time).
    #[must_use]
    pub fn verify(&self, out_of_band_secret: &[u8]) -> bool {
        if out_of_band_secret.is_empty() || self.confirmed_by.trim().is_empty() {
            return false;
        }
        let expected = Self::compute_digest(
            self.port,
            &self.reason,
            &self.confirmed_by,
            self.confirmed_at_unix,
            out_of_band_secret,
        );
        constant_time_eq(expected.as_bytes(), self.confirmation_digest.as_bytes())
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct AllowlistFile {
    #[serde(default)]
    overrides: BTreeMap<String, PortAllowlistEntry>,
}

/// User-level non-self-service MCP port allowlist (`<config_dir>/telpora/mcp-allowlist.toml`).
#[derive(Debug)]
pub struct McpPortPolicy {
    path: PathBuf,
    entries: BTreeMap<u16, PortAllowlistEntry>,
}

impl McpPortPolicy {
    /// Returns the default user-level allowlist path outside any project workspace.
    pub fn default_path() -> Result<PathBuf> {
        Ok(crate::resolve_config_dir()?.join(ALLOWLIST_FILE_NAME))
    }

    /// Loads the user-level MCP allowlist from `path` (returns empty policy if absent).
    pub fn load(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        if !path.exists() {
            return Ok(Self {
                path,
                entries: BTreeMap::new(),
            });
        }
        let raw = fs::read_to_string(&path)?;
        let parsed: AllowlistFile = toml::from_str(&raw)?;
        let mut entries = BTreeMap::new();
        for entry in parsed.overrides.into_values() {
            entries.insert(entry.port, entry);
        }
        Ok(Self { path, entries })
    }

    /// Rejects loading an allowlist from a project workspace `telpora.toml`.
    pub fn reject_project_config(path: &Path) -> Result<()> {
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("telpora.toml"))
        {
            return Err(Error::McpPolicy(
                "project telpora.toml cannot grant MCP port overrides; human out-of-band confirmation in user config is required".into(),
            ));
        }
        Ok(())
    }

    /// Atomically saves the user-level allowlist to disk.
    pub fn save(&self) -> Result<()> {
        let mut overrides = BTreeMap::new();
        for (port, entry) in &self.entries {
            overrides.insert(port.to_string(), entry.clone());
        }
        let encoded = toml::to_string_pretty(&AllowlistFile { overrides })?;
        crate::write_config_file_atomic(&self.path, encoded.as_bytes())
    }

    /// Records a human-confirmed port override into the user-level allowlist.
    pub fn add_confirmed_override(&mut self, entry: PortAllowlistEntry) {
        self.entries.insert(entry.port, entry);
    }

    /// Removes a previously confirmed port override.
    pub fn revoke(&mut self, port: u16) -> bool {
        self.entries.remove(&port).is_some()
    }

    /// Returns all currently verified human-confirmed port overrides.
    #[must_use]
    pub fn verified_entries(&self, out_of_band_secret: &[u8]) -> Vec<PortAllowlistEntry> {
        self.entries
            .values()
            .filter(|e| e.verify(out_of_band_secret))
            .cloned()
            .collect()
    }

    /// Validates both the target address (`127.0.0.1`/`localhost` only) AND port policy.
    pub fn validate_target_and_port(
        &self,
        target: &str,
        out_of_band_secret: &[u8],
    ) -> Result<SocketAddr> {
        let addr = validate_mcp_target(target)?;
        self.check_port(addr.port(), out_of_band_secret)?;
        Ok(addr)
    }

    /// Checks whether `port` is permitted under this policy.
    pub fn check_port(&self, port: u16, out_of_band_secret: &[u8]) -> Result<()> {
        if !is_hard_blocked_port(port) {
            return Ok(());
        }
        match self.entries.get(&port) {
            Some(entry) if entry.verify(out_of_band_secret) => Ok(()),
            Some(_) => Err(Error::McpPolicy(format!(
                "port {port} override failed out-of-band confirmation verification (tampered or unconfirmed)"
            ))),
            None => Err(Error::McpPolicy(format!(
                "port {port} is hard-blocked for MCP tunnels; explicit out-of-band human confirmation is required"
            ))),
        }
    }
}

/// Enforces the local `tlp_mcp_` privilege ceiling as defense-in-depth across both `cloud`
/// and self-hosted `server` profiles.
pub fn enforce_mcp_privilege_ceiling(
    edition: Edition,
    token: &str,
    requested_scopes: &[String],
) -> Result<Vec<String>> {
    match (edition, TokenPrefix::detect(token)) {
        (Edition::Cloud, Some(TokenPrefix::Mcp)) => {}
        (Edition::Cloud, _) => {
            return Err(Error::McpPolicy(
                "local MCP on cloud profiles requires a dedicated 'tlp_mcp_' token".into(),
            ));
        }
        (Edition::Server, Some(TokenPrefix::Mcp | TokenPrefix::Server)) => {}
        (Edition::Server, _) => {
            return Err(Error::McpPolicy(
                "local MCP on server profiles requires a 'tlp_mcp_' or 'tlp_srv_' token".into(),
            ));
        }
    }

    let mut approved = Vec::with_capacity(requested_scopes.len());
    for scope in requested_scopes {
        if !MCP_ALLOWED_SCOPES.contains(&scope.as_str()) {
            return Err(Error::McpPolicy(format!(
                "scope '{scope}' exceeds the local tlp_mcp_ privilege ceiling"
            )));
        }
        approved.push(scope.clone());
    }
    Ok(approved)
}

/// Handles a single MCP JSON-RPC 2.0 request against `telporad`.
pub async fn handle_jsonrpc_message(
    daemon: &DaemonClient,
    read_only: bool,
    msg: &Value,
) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

    if method == "notifications/initialized" || id.is_none() {
        return None;
    }

    let response = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2025-03-26",
            "serverInfo": {
                "name": "telpora-mcp",
                "version": env!("CARGO_PKG_VERSION")
            },
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false },
                "prompts": { "listChanged": false }
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(tools::list_tools(read_only)),
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            tools::call_tool(daemon, read_only, tool_name, &args).await
        }
        "resources/list" => Ok(resources::list_resources()),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            resources::read_resource(daemon, uri).await
        }
        "prompts/list" => Ok(resources::list_prompts()),
        "prompts/get" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            resources::get_prompt(name, &args)
        }
        other => Err(format!("method not found: {other}")),
    };

    let id_val = id.unwrap_or(Value::Null);
    match response {
        Ok(result) => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": result
        })),
        Err(message) => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "error": {
                "code": -32000,
                "message": message
            }
        })),
    }
}

/// Runs the daemon-backed MCP server over stdin/stdout JSON-RPC lines.
pub async fn serve_daemon_stdio(daemon: DaemonClient, read_only: bool) -> std::io::Result<()> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if let Some(reply) = handle_jsonrpc_message(&daemon, read_only, &msg).await {
            let encoded = serde_json::to_string(&reply).unwrap_or_else(|_| "{}".to_owned());
            stdout.write_all(format!("{encoded}\n").as_bytes()).await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}

struct HttpMcpState {
    daemon: DaemonClient,
    read_only: bool,
    auth_token: String,
}

/// Runs the daemon-backed MCP server over loopback Streamable HTTP (`127.0.0.1:<port>` only),
/// enforcing constant-time `Authorization: Bearer <token>` and loopback `Host`/`Origin` checks.
pub async fn serve_daemon_http(
    daemon: DaemonClient,
    bind_addr: &str,
    read_only: bool,
) -> std::result::Result<(), String> {
    let addr: SocketAddr = bind_addr
        .parse()
        .map_err(|_| format!("invalid bind address '{bind_addr}' (expected 127.0.0.1:<port>)"))?;
    if !addr.ip().is_loopback() {
        return Err(format!(
            "refusing to bind local MCP HTTP server to non-loopback address {addr}"
        ));
    }

    let auth_token = std::env::var("TELPORA_MCP_HTTP_TOKEN")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            let mut bytes = [0u8; 32];
            rand::RngExt::fill(&mut rand::rng(), &mut bytes);
            let tok = hex::encode(bytes);
            eprintln!("MCP HTTP Bearer token: {tok}");
            tok
        });

    let state = Arc::new(HttpMcpState {
        daemon,
        read_only,
        auth_token,
    });
    let app = Router::new()
        .route("/", post(handle_http_mcp))
        .route("/mcp", post(handle_http_mcp))
        .with_state(state);

    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| format!("failed binding MCP HTTP server on {addr}: {e}"))?;
    axum::serve(listener, app)
        .await
        .map_err(|e| format!("MCP HTTP server exited: {e}"))
}

fn is_mcp_loopback_host(raw: &str) -> bool {
    let trimmed = raw.trim().to_ascii_lowercase();
    let host = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        trimmed.split(':').next().unwrap_or("")
    };
    host == "127.0.0.1" || host == "localhost" || host == "::1"
}

async fn handle_http_mcp(
    State(state): State<Arc<HttpMcpState>>,
    headers: axum::http::HeaderMap,
    Json(msg): Json<Value>,
) -> Response {
    if let Some(host) = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        && !is_mcp_loopback_host(host)
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "non-loopback Host rejected" })),
        )
            .into_response();
    }
    if let Some(origin) = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        let origin_ok = url::Url::parse(origin.trim())
            .ok()
            .and_then(|u| u.host_str().map(is_mcp_loopback_host))
            .unwrap_or(false);
        if !origin_ok {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "cross-origin MCP access rejected" })),
            )
                .into_response();
        }
    }

    let provided = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|h| telpora_protocol::extract_bearer(h).ok());
    let auth_ok = provided.is_some_and(|tok| {
        bool::from(subtle::ConstantTimeEq::ct_eq(
            tok.as_bytes(),
            state.auth_token.as_bytes(),
        ))
    });
    if !auth_ok {
        return (
            StatusCode::UNAUTHORIZED,
            [(
                axum::http::header::WWW_AUTHENTICATE,
                "Bearer realm=\"telpora-mcp\"",
            )],
            Json(json!({ "error": "missing or invalid Authorization Bearer token" })),
        )
            .into_response();
    }

    match handle_jsonrpc_message(&state.daemon, state.read_only, &msg).await {
        Some(reply) => Json(reply).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}
