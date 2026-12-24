//! Pure IPC + zero-polling `/v1/events` WebSocket client for talking to the external
//! `telporad` daemon (`telpora daemon run`) over Unix Domain Socket or Windows loopback TCP.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use bytes::Bytes;
use futures_util::StreamExt;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use uuid::Uuid;

use crate::cli_installer::detect_bundled_cli_path;
use crate::daemon::daemon_dir;
use crate::daemon::protocol::{
    BreakpointsGlobalStatus, CaptureToggleRequest, CloudUrlResponse, ConfirmMcpPortRequest,
    DaemonEvent, DaemonHealthResponse, DaemonMetadata, DecoderSaveRequest, DecoderTestRequest,
    DetectFolderStackRequest, DiffRequest, DismissWarningRequest, DismissedWarningsResponse,
    ExportResponse, HEADER_DAEMON_TOKEN, LinkStackFileRequest, McpPolicySnapshot, OkResponse,
    PausedCapturesResponse, ProfileRecord, ProfileSnapshot, ProvisionMcpTokenRequest,
    ResolveAllBreakpointsRequest, ResolveAllBreakpointsResponse, ResolveBreakpointRequest,
    SavePresetRequest, SaveProfileRequest, SaveStackRequest, SaveTargetRequest, StackEnvResponse,
    StartSavedTargetRequest, StopByQueryRequest, StopByQueryResponse, SwitchWorkspaceRequest,
    WorkspacesResponse,
};
use crate::decoder::DecoderSummary;
use crate::detect::services::DiscoveredService;
use crate::inspector::breakpoints::{
    BreakpointResolution, BreakpointRule, PausedRequest, RuleMatchPreview,
};
use crate::inspector::diff::EntryDiffResult;
use crate::inspector::mocks::MockRule;
use crate::inspector::{CapturedExchange, EntryFilter, ReplayModifiedPayload, TrafficStats};
use crate::stacks::{DetectedStack, PresetScope, SavedStack, StackPresetRecord, TargetHealth};
use crate::targets::{SavedTarget, TargetKind};
use crate::tunnel::manager::{
    ManagedTunnelSnapshot, StartHttpTunnelRequest, StartStackRequest, StartStaticFolderRequest,
    StartTcpTunnelRequest,
};

#[derive(Debug, Clone)]
enum Endpoint {
    #[cfg(unix)]
    Unix(PathBuf),
    Tcp(String),
}

#[derive(Debug, Clone)]
struct DaemonConn {
    endpoint: Endpoint,
    auth_token: String,
    metadata: DaemonMetadata,
}

/// Pure client handle bound to a running `telporad` instance.
#[derive(Debug, Clone)]
pub struct DaemonClient {
    dir: Option<PathBuf>,
    metadata: DaemonMetadata,
    conn: std::sync::Arc<tokio::sync::RwLock<DaemonConn>>,
}

impl DaemonClient {
    /// Returns a cloned client handle authenticated with the daemon's restricted MCP token,
    /// causing `telporad` to derive `TunnelOrigin::Mcp` server-side regardless of request payloads.
    #[must_use]
    pub fn with_mcp_origin(&self) -> Self {
        let mut conn_snap = self.conn.blocking_read_or_clone(&self.metadata);
        if !self.metadata.mcp_auth_token.is_empty() {
            conn_snap.auth_token = self.metadata.mcp_auth_token.clone();
        }
        Self {
            dir: self.dir.clone(),
            metadata: self.metadata.clone(),
            conn: std::sync::Arc::new(tokio::sync::RwLock::new(conn_snap)),
        }
    }

    /// Returns the discovered [`DaemonMetadata`] for this connection.
    #[must_use]
    pub fn metadata(&self) -> &DaemonMetadata {
        &self.metadata
    }

    async fn from_dir(dir: &Path) -> Option<Self> {
        let meta_file = dir.join("telporad.json");
        let raw = fs::read_to_string(&meta_file).ok()?;
        let metadata = serde_json::from_str::<DaemonMetadata>(&raw).ok()?;

        let endpoint = if let Some(ref sock) = metadata.socket_path {
            #[cfg(unix)]
            {
                let p = PathBuf::from(sock);
                if !p.exists() {
                    return None;
                }
                Endpoint::Unix(p)
            }
            #[cfg(not(unix))]
            {
                let _ = sock;
                return None;
            }
        } else {
            let addr = metadata.bind_addr.as_ref()?;
            Endpoint::Tcp(addr.clone())
        };

        let conn = DaemonConn {
            endpoint,
            auth_token: metadata.auth_token.clone(),
            metadata: metadata.clone(),
        };
        Some(Self {
            dir: Some(dir.to_path_buf()),
            metadata,
            conn: std::sync::Arc::new(tokio::sync::RwLock::new(conn)),
        })
    }

    /// Attempts to connect to a running `telporad` using the default daemon directory.
    pub async fn try_connect() -> Result<Option<Self>, String> {
        let dir = daemon_dir()?;
        Self::try_connect_in(&dir).await
    }

    /// Attempts to connect to a running `telporad` whose `telporad.json` lives in `dir`.
    pub async fn try_connect_in(dir: &Path) -> Result<Option<Self>, String> {
        let Some(client) = Self::from_dir(dir).await else {
            return Ok(None);
        };

        let probe_timeout = if cfg!(windows) {
            Duration::from_millis(300)
        } else {
            Duration::from_millis(800)
        };
        match tokio::time::timeout(probe_timeout, client.health()).await {
            Ok(Ok(h)) if h.ok => Ok(Some(client)),
            _ => Ok(None),
        }
    }

    /// Connects to an already-running `telporad` or spawns a detached `telpora daemon run`
    /// background process and waits until it becomes healthy.
    pub async fn ensure_running() -> Result<Self, String> {
        let dir = daemon_dir()?;
        Self::ensure_running_in(&dir, None).await
    }

    /// Connects or auto-spawns `telporad` inside an explicit directory using an optional CLI binary path.
    pub async fn ensure_running_in(
        dir: &Path,
        binary_override: Option<&Path>,
    ) -> Result<Self, String> {
        if let Some(client) = Self::try_connect_in(dir).await? {
            return Ok(client);
        }

        let bin = resolve_daemon_spawn_binary(binary_override)?;
        spawn_detached_daemon(&bin, dir)?;

        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if let Some(client) = Self::try_connect_in(dir).await? {
                return Ok(client);
            }
        }

        Err(format!(
            "Timed out waiting for telporad to start (binary: {}). Check logs in {}/logs/telporad.log",
            bin.display(),
            dir.display()
        ))
    }

    /// Subscribes to the live zero-polling `/v1/events` WebSocket stream.
    pub async fn subscribe_events(&self) -> Result<mpsc::UnboundedReceiver<DaemonEvent>, String> {
        let conn_snapshot = self.conn.read().await.clone();
        let mut req = "ws://telporad.local/v1/events"
            .into_client_request()
            .map_err(|e| format!("failed building WS request: {e}"))?;
        let token_val = conn_snapshot
            .auth_token
            .parse()
            .map_err(|e: http::header::InvalidHeaderValue| e.to_string())?;
        req.headers_mut().insert(HEADER_DAEMON_TOKEN, token_val);

        let (tx, rx) = mpsc::unbounded_channel();

        match &conn_snapshot.endpoint {
            #[cfg(unix)]
            Endpoint::Unix(sock_path) => {
                let stream = tokio::net::UnixStream::connect(sock_path)
                    .await
                    .map_err(|e| format!("failed connecting to {}: {e}", sock_path.display()))?;
                let (mut ws, _resp) = tokio_tungstenite::client_async(req, stream)
                    .await
                    .map_err(|e| format!("daemon WS handshake failed: {e}"))?;
                tokio::spawn(async move {
                    while let Some(Ok(msg)) = ws.next().await {
                        if let Message::Text(text) = msg
                            && let Ok(evt) = serde_json::from_str::<DaemonEvent>(&text)
                            && tx.send(evt).is_err()
                        {
                            break;
                        }
                    }
                });
            }
            Endpoint::Tcp(addr) => {
                let stream = tokio::net::TcpStream::connect(addr)
                    .await
                    .map_err(|e| format!("failed connecting to {addr}: {e}"))?;
                let (mut ws, _resp) = tokio_tungstenite::client_async(req, stream)
                    .await
                    .map_err(|e| format!("daemon WS handshake failed: {e}"))?;
                tokio::spawn(async move {
                    while let Some(Ok(msg)) = ws.next().await {
                        if let Message::Text(text) = msg
                            && let Ok(evt) = serde_json::from_str::<DaemonEvent>(&text)
                            && tx.send(evt).is_err()
                        {
                            break;
                        }
                    }
                });
            }
        }

        Ok(rx)
    }

    async fn send_once(
        conn: &DaemonConn,
        method: &Method,
        path: &str,
        payload: &[u8],
        has_body: bool,
    ) -> Result<(StatusCode, Bytes), String> {
        let mut builder = Request::builder()
            .method(method.clone())
            .uri(path)
            .header("host", "telporad.local")
            .header(HEADER_DAEMON_TOKEN, &conn.auth_token);
        if has_body {
            builder = builder.header("content-type", "application/json");
        }
        let req = builder
            .body(Full::new(Bytes::from(payload.to_vec())))
            .map_err(|e| e.to_string())?;

        match &conn.endpoint {
            #[cfg(unix)]
            Endpoint::Unix(sock_path) => {
                let stream = tokio::net::UnixStream::connect(sock_path)
                    .await
                    .map_err(|e| format!("daemon IPC connect failed: {e}"))?;
                let io = TokioIo::new(stream);
                let (mut sender, conn_fut) = http1::handshake(io)
                    .await
                    .map_err(|e| format!("daemon IPC handshake failed: {e}"))?;
                tokio::spawn(async move {
                    let _ = conn_fut.await;
                });
                let resp = sender
                    .send_request(req)
                    .await
                    .map_err(|e| format!("daemon IPC request failed: {e}"))?;
                let status = resp.status();
                let bytes = resp
                    .into_body()
                    .collect()
                    .await
                    .map_err(|e| e.to_string())?
                    .to_bytes();
                Ok((status, bytes))
            }
            Endpoint::Tcp(addr) => {
                let stream = tokio::net::TcpStream::connect(addr)
                    .await
                    .map_err(|e| format!("daemon IPC connect failed: {e}"))?;
                let io = TokioIo::new(stream);
                let (mut sender, conn_fut) = http1::handshake(io)
                    .await
                    .map_err(|e| format!("daemon IPC handshake failed: {e}"))?;
                tokio::spawn(async move {
                    let _ = conn_fut.await;
                });
                let resp = sender
                    .send_request(req)
                    .await
                    .map_err(|e| format!("daemon IPC request failed: {e}"))?;
                let status = resp.status();
                let bytes = resp
                    .into_body()
                    .collect()
                    .await
                    .map_err(|e| e.to_string())?
                    .to_bytes();
                Ok((status, bytes))
            }
        }
    }

    async fn request_json<B: Serialize, R: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<R, String> {
        let payload = match body {
            Some(b) => serde_json::to_vec(b).map_err(|e| e.to_string())?,
            None => Vec::new(),
        };
        let has_body = body.is_some();

        let conn_snapshot = self.conn.read().await.clone();
        let mut outcome = Self::send_once(&conn_snapshot, &method, path, &payload, has_body).await;

        let should_refresh = match &outcome {
            Err(_) => true,
            Ok((status, _)) => *status == StatusCode::UNAUTHORIZED,
        };
        if should_refresh
            && let Some(ref dir) = self.dir
            && path != "/v1/shutdown"
            && !path.starts_with("/v1/health")
            && let Some(fresh) = Self::from_dir(dir).await
        {
            let next_conn = fresh.conn.read().await.clone();
            if next_conn.auth_token != conn_snapshot.auth_token
                || next_conn.metadata.pid != conn_snapshot.metadata.pid
            {
                *self.conn.write().await = next_conn.clone();
                outcome = Self::send_once(&next_conn, &method, path, &payload, has_body).await;
            }
        }

        let (status, resp_bytes) = outcome?;

        if !status.is_success() {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&resp_bytes)
                && let Some(msg) = val.get("error").and_then(|v| v.as_str())
            {
                return Err(msg.to_owned());
            }
            return Err(format!(
                "daemon IPC error (HTTP {}): {}",
                status.as_u16(),
                String::from_utf8_lossy(&resp_bytes)
            ));
        }

        if status == StatusCode::NO_CONTENT {
            return serde_json::from_str("null").map_err(|e| e.to_string());
        }

        serde_json::from_slice(&resp_bytes)
            .map_err(|e| format!("invalid daemon JSON response for {path}: {e}"))
    }

    pub async fn health(&self) -> Result<DaemonHealthResponse, String> {
        self.request_json::<(), _>(Method::GET, "/v1/health", None)
            .await
    }

    pub async fn shutdown(&self) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(Method::POST, "/v1/shutdown", None)
            .await?;
        Ok(resp.ok)
    }

    // --- Profiles ---

    pub async fn profiles_list(&self) -> Result<Vec<ProfileRecord>, String> {
        self.request_json::<(), _>(Method::GET, "/v1/profiles", None)
            .await
    }

    pub async fn profiles_active(&self) -> Result<ProfileSnapshot, String> {
        self.request_json::<(), _>(Method::GET, "/v1/profiles/active", None)
            .await
    }

    pub async fn profiles_save(&self, req: &SaveProfileRequest) -> Result<ProfileRecord, String> {
        self.request_json(Method::POST, "/v1/profiles", Some(req))
            .await
    }

    pub async fn profiles_select(&self, name: &str) -> Result<ProfileSnapshot, String> {
        self.request_json::<(), _>(
            Method::POST,
            &format!("/v1/profiles/{}/select", urlencoding_simple(name)),
            None,
        )
        .await
    }

    pub async fn profiles_logout(&self, name: &str) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(
                Method::POST,
                &format!("/v1/profiles/{}/logout", urlencoding_simple(name)),
                None,
            )
            .await?;
        Ok(resp.ok)
    }

    pub async fn profiles_delete(&self, name: &str) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(
                Method::DELETE,
                &format!("/v1/profiles/{}", urlencoding_simple(name)),
                None,
            )
            .await?;
        Ok(resp.ok)
    }

    // --- Tunnels ---

    pub async fn tunnels_list(&self) -> Result<Vec<ManagedTunnelSnapshot>, String> {
        self.request_json::<(), _>(Method::GET, "/v1/tunnels", None)
            .await
    }

    pub async fn tunnels_start_http(
        &self,
        req: &StartHttpTunnelRequest,
    ) -> Result<ManagedTunnelSnapshot, String> {
        self.request_json(Method::POST, "/v1/tunnels/http", Some(req))
            .await
    }

    pub async fn tunnels_start_tcp(
        &self,
        req: &StartTcpTunnelRequest,
    ) -> Result<ManagedTunnelSnapshot, String> {
        self.request_json(Method::POST, "/v1/tunnels/tcp", Some(req))
            .await
    }

    pub async fn tunnels_start_static(
        &self,
        req: &StartStaticFolderRequest,
    ) -> Result<ManagedTunnelSnapshot, String> {
        self.request_json(Method::POST, "/v1/tunnels/static", Some(req))
            .await
    }

    pub async fn tunnels_start_stack(
        &self,
        req: &StartStackRequest,
    ) -> Result<ManagedTunnelSnapshot, String> {
        self.request_json(Method::POST, "/v1/tunnels/stack", Some(req))
            .await
    }

    pub async fn tunnels_stop(&self, id: &str) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(
                Method::DELETE,
                &format!("/v1/tunnels/{}", urlencoding_simple(id)),
                None,
            )
            .await?;
        Ok(resp.ok)
    }

    pub async fn tunnels_stop_query(&self, query: &str) -> Result<StopByQueryResponse, String> {
        self.request_json(
            Method::POST,
            "/v1/tunnels/stop-query",
            Some(&StopByQueryRequest {
                query: query.to_owned(),
            }),
        )
        .await
    }

    pub async fn tunnels_stop_all(&self) -> Result<(), String> {
        let _: OkResponse = self
            .request_json::<(), _>(Method::POST, "/v1/tunnels/stop-all", None)
            .await?;
        Ok(())
    }

    // --- Inspector ---

    pub async fn inspector_list(
        &self,
        filter: &EntryFilter,
    ) -> Result<Vec<CapturedExchange>, String> {
        let mut params = Vec::new();
        if let Some(ref t) = filter.tunnel {
            params.push(format!("tunnel={}", urlencoding_simple(t)));
        }
        if let Some(ref m) = filter.method {
            params.push(format!("method={}", urlencoding_simple(m)));
        }
        if let Some(s) = filter.status_min {
            params.push(format!("status_min={s}"));
        }
        if let Some(s) = filter.status_max {
            params.push(format!("status_max={s}"));
        }
        if let Some(ref p) = filter.provider {
            params.push(format!("provider={}", urlencoding_simple(p)));
        }
        if let Some(ref q) = filter.search {
            params.push(format!("search={}", urlencoding_simple(q)));
        }
        if let Some(l) = filter.limit {
            params.push(format!("limit={l}"));
        }
        let path = if params.is_empty() {
            "/v1/inspector/entries".to_owned()
        } else {
            format!("/v1/inspector/entries?{}", params.join("&"))
        };
        self.request_json::<(), _>(Method::GET, &path, None).await
    }

    pub async fn inspector_get(&self, id: Uuid) -> Result<CapturedExchange, String> {
        self.request_json::<(), _>(Method::GET, &format!("/v1/inspector/entries/{id}"), None)
            .await
    }

    pub async fn inspector_clear(&self, tunnel: Option<&str>) -> Result<(), String> {
        let path = match tunnel {
            Some(t) if !t.trim().is_empty() => {
                format!("/v1/inspector/entries?tunnel={}", urlencoding_simple(t))
            }
            _ => "/v1/inspector/entries".to_owned(),
        };
        let _: OkResponse = self
            .request_json::<(), _>(Method::DELETE, &path, None)
            .await?;
        Ok(())
    }

    pub async fn inspector_replay(
        &self,
        id: Uuid,
        target: Option<&str>,
    ) -> Result<CapturedExchange, String> {
        let body = serde_json::json!({ "target": target });
        self.request_json(
            Method::POST,
            &format!("/v1/inspector/entries/{id}/replay"),
            Some(&body),
        )
        .await
    }

    pub async fn inspector_replay_modified(
        &self,
        payload: &ReplayModifiedPayload,
    ) -> Result<CapturedExchange, String> {
        self.request_json(
            Method::POST,
            "/v1/inspector/entries/replay-modified",
            Some(payload),
        )
        .await
    }

    pub async fn list_dismissed_warnings(&self) -> Result<Vec<String>, String> {
        let resp: DismissedWarningsResponse = self
            .request_json::<(), _>(Method::GET, "/v1/warnings/dismissed", None)
            .await?;
        Ok(resp.keys)
    }

    pub async fn dismiss_warning(&self, key: &str) -> Result<(), String> {
        let _: OkResponse = self
            .request_json(
                Method::POST,
                "/v1/warnings/dismiss",
                Some(&DismissWarningRequest {
                    key: key.to_owned(),
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn reset_dismissed_warnings(&self, key: Option<&str>) -> Result<(), String> {
        let path = match key.map(str::trim).filter(|s| !s.is_empty()) {
            Some(k) => format!("/v1/warnings/dismiss/{}", urlencoding_simple(k)),
            None => "/v1/warnings/dismiss".to_owned(),
        };
        let _: serde_json::Value = self
            .request_json::<(), _>(Method::DELETE, &path, None)
            .await?;
        Ok(())
    }

    pub async fn inspector_export(&self, id: Uuid, format: &str) -> Result<ExportResponse, String> {
        self.request_json::<(), _>(
            Method::GET,
            &format!(
                "/v1/inspector/entries/{id}/export?format={}",
                urlencoding_simple(format)
            ),
            None,
        )
        .await
    }

    pub async fn inspector_diff(
        &self,
        left_id: Uuid,
        right_id: Uuid,
    ) -> Result<EntryDiffResult, String> {
        self.request_json(
            Method::POST,
            "/v1/inspector/diff",
            Some(&DiffRequest { left_id, right_id }),
        )
        .await
    }

    pub async fn inspector_paused_captures(&self) -> Result<Vec<String>, String> {
        let resp: PausedCapturesResponse = self
            .request_json::<(), _>(Method::GET, "/v1/inspector/capture", None)
            .await?;
        Ok(resp.paused_scopes)
    }

    pub async fn inspector_set_capture_paused(
        &self,
        scope_key: &str,
        paused: bool,
    ) -> Result<Vec<String>, String> {
        let resp: PausedCapturesResponse = self
            .request_json(
                Method::POST,
                "/v1/inspector/capture",
                Some(&CaptureToggleRequest {
                    scope_key: scope_key.to_owned(),
                    paused,
                }),
            )
            .await?;
        Ok(resp.paused_scopes)
    }

    pub async fn inspector_stats(&self) -> Result<TrafficStats, String> {
        self.request_json::<(), _>(Method::GET, "/v1/inspector/stats", None)
            .await
    }

    // --- Breakpoints & Mocks ---

    pub async fn breakpoints_list(&self) -> Result<Vec<BreakpointRule>, String> {
        self.request_json::<(), _>(Method::GET, "/v1/breakpoints", None)
            .await
    }

    pub async fn breakpoints_upsert(
        &self,
        rule: &BreakpointRule,
    ) -> Result<BreakpointRule, String> {
        self.request_json(Method::POST, "/v1/breakpoints", Some(rule))
            .await
    }

    pub async fn breakpoints_delete(&self, id: &str) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(
                Method::DELETE,
                &format!("/v1/breakpoints/{}", urlencoding_simple(id)),
                None,
            )
            .await?;
        Ok(resp.ok)
    }

    pub async fn breakpoints_paused(&self) -> Result<Vec<PausedRequest>, String> {
        self.request_json::<(), _>(Method::GET, "/v1/breakpoints/paused", None)
            .await
    }

    pub async fn breakpoints_resolve(
        &self,
        pause_id: &str,
        resolution: BreakpointResolution,
    ) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json(
                Method::POST,
                &format!(
                    "/v1/breakpoints/paused/{}/resolve",
                    urlencoding_simple(pause_id)
                ),
                Some(&ResolveBreakpointRequest { resolution }),
            )
            .await?;
        Ok(resp.ok)
    }

    pub async fn breakpoints_global_status(&self) -> Result<BreakpointsGlobalStatus, String> {
        self.request_json::<(), _>(Method::GET, "/v1/breakpoints/status", None)
            .await
    }

    pub async fn breakpoints_set_global(
        &self,
        enabled: bool,
    ) -> Result<BreakpointsGlobalStatus, String> {
        self.request_json(
            Method::PUT,
            "/v1/breakpoints/status",
            Some(&BreakpointsGlobalStatus { enabled }),
        )
        .await
    }

    pub async fn breakpoints_preview(
        &self,
        rule: &BreakpointRule,
    ) -> Result<RuleMatchPreview, String> {
        self.request_json(Method::POST, "/v1/breakpoints/preview", Some(rule))
            .await
    }

    pub async fn breakpoints_reset_hits(&self, id: &str) -> Result<BreakpointRule, String> {
        self.request_json::<(), _>(
            Method::POST,
            &format!("/v1/breakpoints/{}/reset-hits", urlencoding_simple(id)),
            None,
        )
        .await
    }

    pub async fn breakpoints_resolve_all(&self, abort: bool) -> Result<usize, String> {
        let resp: ResolveAllBreakpointsResponse = self
            .request_json(
                Method::POST,
                "/v1/breakpoints/paused/resolve-all",
                Some(&ResolveAllBreakpointsRequest {
                    action: if abort { "abort" } else { "continue" }.to_owned(),
                }),
            )
            .await?;
        Ok(resp.resolved_count)
    }

    pub async fn mocks_list(&self) -> Result<Vec<MockRule>, String> {
        self.request_json::<(), _>(Method::GET, "/v1/mocks", None)
            .await
    }

    pub async fn mocks_upsert(&self, rule: &MockRule) -> Result<MockRule, String> {
        self.request_json(Method::POST, "/v1/mocks", Some(rule))
            .await
    }

    pub async fn mocks_delete(&self, id: &str) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(
                Method::DELETE,
                &format!("/v1/mocks/{}", urlencoding_simple(id)),
                None,
            )
            .await?;
        Ok(resp.ok)
    }

    // --- Decoders, Discovery & MCP Policy ---

    pub async fn decoders_list(&self) -> Result<Vec<DecoderSummary>, String> {
        self.request_json::<(), _>(Method::GET, "/v1/decoders", None)
            .await
    }

    pub async fn decoders_save(
        &self,
        req: &DecoderSaveRequest,
    ) -> Result<Vec<DecoderSummary>, String> {
        self.request_json(Method::POST, "/v1/decoders", Some(req))
            .await
    }

    pub async fn decoders_delete(&self, name: &str) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(
                Method::DELETE,
                &format!("/v1/decoders/{}", urlencoding_simple(name)),
                None,
            )
            .await?;
        Ok(resp.ok)
    }

    pub async fn decoders_test(
        &self,
        req: &DecoderTestRequest,
    ) -> Result<serde_json::Value, String> {
        self.request_json(Method::POST, "/v1/decoders/test", Some(req))
            .await
    }

    pub async fn decoders_reload(&self) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(Method::POST, "/v1/decoders/reload", None)
            .await?;
        Ok(resp.ok)
    }

    pub async fn services_discover(&self) -> Result<Vec<DiscoveredService>, String> {
        self.request_json::<(), _>(Method::GET, "/v1/services/discover", None)
            .await
    }

    pub async fn mcp_policy_get(&self) -> Result<McpPolicySnapshot, String> {
        self.request_json::<(), _>(Method::GET, "/v1/mcp/policy", None)
            .await
    }

    pub async fn mcp_policy_confirm(
        &self,
        req: &ConfirmMcpPortRequest,
    ) -> Result<McpPolicySnapshot, String> {
        self.request_json(Method::POST, "/v1/mcp/policy/confirm", Some(req))
            .await
    }

    pub async fn mcp_policy_revoke(&self, port: u16) -> Result<McpPolicySnapshot, String> {
        self.request_json::<(), _>(Method::DELETE, &format!("/v1/mcp/policy/{port}"), None)
            .await
    }

    // -------------------------------------------------------------------------
    // Multi-Stack Registry & 3-Tier Preset Library (`D20`)
    // -------------------------------------------------------------------------

    pub async fn stacks_list(&self) -> Result<Vec<SavedStack>, String> {
        self.request_json::<(), _>(Method::GET, "/v1/stacks", None)
            .await
    }

    pub async fn stacks_save(&self, req: &SaveStackRequest) -> Result<SavedStack, String> {
        self.request_json(Method::POST, "/v1/stacks", Some(req))
            .await
    }

    pub async fn stacks_link(&self, req: &LinkStackFileRequest) -> Result<SavedStack, String> {
        self.request_json(Method::POST, "/v1/stacks/link", Some(req))
            .await
    }

    pub async fn stacks_detect(&self, folder_path: &str) -> Result<DetectedStack, String> {
        self.request_json(
            Method::POST,
            "/v1/stacks/detect",
            Some(&DetectFolderStackRequest {
                folder_path: folder_path.to_owned(),
            }),
        )
        .await
    }

    pub async fn stacks_delete(&self, id_or_name: &str) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(
                Method::DELETE,
                &format!("/v1/stacks/{}", urlencoding_simple(id_or_name)),
                None,
            )
            .await?;
        Ok(resp.ok)
    }

    pub async fn stacks_start(&self, id_or_name: &str) -> Result<ManagedTunnelSnapshot, String> {
        self.request_json::<(), _>(
            Method::POST,
            &format!("/v1/stacks/{}/start", urlencoding_simple(id_or_name)),
            None,
        )
        .await
    }

    pub async fn stacks_stop(&self, id_or_name: &str) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json::<(), _>(
                Method::POST,
                &format!("/v1/stacks/{}/stop", urlencoding_simple(id_or_name)),
                None,
            )
            .await?;
        Ok(resp.ok)
    }

    pub async fn stacks_health(&self, id_or_name: &str) -> Result<Vec<TargetHealth>, String> {
        self.request_json::<(), _>(
            Method::GET,
            &format!("/v1/stacks/{}/health", urlencoding_simple(id_or_name)),
            None,
        )
        .await
    }

    pub async fn stacks_env(&self, id_or_name: &str) -> Result<StackEnvResponse, String> {
        self.request_json::<(), _>(
            Method::GET,
            &format!("/v1/stacks/{}/env", urlencoding_simple(id_or_name)),
            None,
        )
        .await
    }

    pub async fn presets_list(
        &self,
        profile: Option<&str>,
        refresh: bool,
    ) -> Result<Vec<StackPresetRecord>, String> {
        let mut params = Vec::new();
        if let Some(p) = profile.filter(|s| !s.trim().is_empty()) {
            params.push(format!("profile={}", urlencoding_simple(p)));
        }
        if refresh {
            params.push("refresh=true".to_owned());
        }
        let path = if params.is_empty() {
            "/v1/presets".to_owned()
        } else {
            format!("/v1/presets?{}", params.join("&"))
        };
        self.request_json::<(), _>(Method::GET, &path, None).await
    }

    pub async fn presets_save(&self, req: &SavePresetRequest) -> Result<StackPresetRecord, String> {
        self.request_json(Method::POST, "/v1/presets", Some(req))
            .await
    }

    pub async fn presets_delete(
        &self,
        id_or_slug: &str,
        scope: PresetScope,
        profile: Option<&str>,
    ) -> Result<bool, String> {
        let scope_str = match scope {
            PresetScope::System => "system",
            PresetScope::Workspace => "workspace",
            PresetScope::Local => "local",
        };
        let mut path = format!(
            "/v1/presets/{}?scope={scope_str}",
            urlencoding_simple(id_or_slug)
        );
        if let Some(p) = profile.filter(|s| !s.trim().is_empty()) {
            path.push_str(&format!("&profile={}", urlencoding_simple(p)));
        }
        let resp: OkResponse = self
            .request_json::<(), _>(Method::DELETE, &path, None)
            .await?;
        Ok(resp.ok)
    }

    pub async fn default_cloud_url(&self) -> Result<String, String> {
        let resp: CloudUrlResponse = self
            .request_json::<(), _>(Method::GET, "/v1/config/cloud-url", None)
            .await?;
        Ok(resp.cloud_url)
    }

    pub async fn list_workspaces(&self) -> Result<WorkspacesResponse, String> {
        self.request_json::<(), _>(Method::GET, "/v1/connections/workspaces", None)
            .await
    }

    pub async fn switch_workspace(
        &self,
        profile: Option<String>,
        workspace_id: String,
    ) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json(
                Method::POST,
                "/v1/connections/workspace",
                Some(&SwitchWorkspaceRequest {
                    profile,
                    workspace_id,
                }),
            )
            .await?;
        Ok(resp.ok)
    }

    pub async fn provision_mcp_token(
        &self,
        profile: Option<String>,
        device_name: Option<String>,
    ) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json(
                Method::POST,
                "/v1/auth/mcp/provision",
                Some(&ProvisionMcpTokenRequest {
                    profile,
                    device_name,
                }),
            )
            .await?;
        Ok(resp.ok)
    }

    // -------------------------------------------------------------------------
    // Daemon-Owned Persistent Saved Targets (`D28`)
    // -------------------------------------------------------------------------

    /// Lists saved targets for the active `(profile, workspace_id)` scope.
    pub async fn targets_list(&self, kind: Option<TargetKind>) -> Result<Vec<SavedTarget>, String> {
        let path = match kind {
            Some(k) => format!("/v1/targets?kind={}", k.as_str()),
            None => "/v1/targets".to_owned(),
        };
        self.request_json(Method::GET, &path, None::<&()>).await
    }

    /// Creates or updates a persistent saved target (+ optional tri-state secret updates).
    pub async fn targets_save(&self, req: &SaveTargetRequest) -> Result<SavedTarget, String> {
        self.request_json(Method::POST, "/v1/targets", Some(req))
            .await
    }

    /// Deletes a persistent saved target and its isolated secrets within the active scope.
    pub async fn targets_delete(&self, id: &str) -> Result<bool, String> {
        let resp: OkResponse = self
            .request_json(
                Method::DELETE,
                &format!("/v1/targets/{}", urlencoding_simple(id)),
                None::<&()>,
            )
            .await?;
        Ok(resp.ok)
    }

    /// Starts a persisted saved target by ID within the active scope.
    pub async fn targets_start(
        &self,
        id: &str,
        req: &StartSavedTargetRequest,
    ) -> Result<ManagedTunnelSnapshot, String> {
        self.request_json(
            Method::POST,
            &format!("/v1/targets/{}/start", urlencoding_simple(id)),
            Some(req),
        )
        .await
    }
}

trait ReadOrClone {
    fn blocking_read_or_clone(&self, fallback: &DaemonMetadata) -> DaemonConn;
}

impl ReadOrClone for tokio::sync::RwLock<DaemonConn> {
    fn blocking_read_or_clone(&self, fallback: &DaemonMetadata) -> DaemonConn {
        if let Ok(g) = self.try_read() {
            return g.clone();
        }
        let endpoint = if let Some(ref _sock) = fallback.socket_path {
            #[cfg(unix)]
            {
                Endpoint::Unix(PathBuf::from(_sock))
            }
            #[cfg(not(unix))]
            {
                Endpoint::Tcp(fallback.bind_addr.clone().unwrap_or_default())
            }
        } else {
            Endpoint::Tcp(fallback.bind_addr.clone().unwrap_or_default())
        };
        DaemonConn {
            endpoint,
            auth_token: fallback.auth_token.clone(),
            metadata: fallback.clone(),
        }
    }
}

fn resolve_daemon_spawn_binary(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = explicit
        && p.is_file()
    {
        return Ok(p.to_path_buf());
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(stem) = exe.file_stem().and_then(|s| s.to_str())
        && stem.eq_ignore_ascii_case("telpora")
    {
        return Ok(exe);
    }

    if let Some(bundled) = detect_bundled_cli_path() {
        return Ok(bundled);
    }

    // Dev fallback: look for `target/debug/telpora` in ancestor workspace folders.
    if let Ok(exe) = std::env::current_exe() {
        let bin_name = if cfg!(windows) {
            "telpora.exe"
        } else {
            "telpora"
        };
        for ancestor in exe.ancestors().take(6) {
            for rel in [
                format!("target/debug/{bin_name}"),
                format!("target/release/{bin_name}"),
                format!("../../target/debug/{bin_name}"),
            ] {
                let cand = ancestor.join(rel);
                if cand.is_file() {
                    return Ok(cand);
                }
            }
        }
    }

    Ok(PathBuf::from("telpora"))
}

fn spawn_detached_daemon(bin: &Path, dir: &Path) -> Result<(), String> {
    let mut cmd = Command::new(bin);
    cmd.args(["daemon", "run"])
        .env("TELPORA_DAEMON_DIR", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Start in its own process group so daemon survives Desktop UI quit or parent Ctrl+C.
        cmd.process_group(0);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Hide child console window and isolate process group (CREATE_NO_WINDOW and
        // DETACHED_PROCESS are mutually exclusive in CreateProcessW).
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }

    cmd.spawn()
        .map_err(|e| format!("failed spawning `{}` daemon run: {e}", bin.display()))?;
    Ok(())
}

fn urlencoding_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
