//! `telpora mcp expose` — spawns a local stdio MCP server subprocess, wraps it in a local
//! Streamable HTTP JSON-RPC bridge, and exposes it over HTTPS through `telporad` + Telpora Edge.

use std::net::SocketAddr;
use std::process::Stdio;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// Running local stdio-to-HTTP MCP bridge server.
pub struct StdioHttpBridge {
    addr: SocketAddr,
    cancel: CancellationToken,
}

impl StdioHttpBridge {
    /// Returns the local HTTP URL of the MCP Streamable HTTP endpoint (`http://127.0.0.1:<port>`).
    #[must_use]
    pub fn local_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Returns the bound loopback socket address.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stops the bridge and terminates the child stdio MCP subprocess.
    pub fn shutdown(&self) {
        self.cancel.cancel();
    }
}

impl Drop for StdioHttpBridge {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

struct BridgeState {
    io: Mutex<(ChildStdin, BufReader<ChildStdout>)>,
}

/// Spawns `command` (e.g. `["node", "dist/mcp-server.js"]`) and exposes its stdio JSON-RPC loop
/// over a local loopback HTTP server (`POST /` and `POST /mcp`, `GET /health`).
pub async fn start_stdio_http_bridge(command: &[String]) -> Result<StdioHttpBridge, String> {
    let (program, args) = command
        .split_first()
        .ok_or_else(|| "mcp expose requires a command after `--`".to_owned())?;

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("failed spawning stdio MCP server '{program}': {e}"))?;

    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "failed opening child stdin".to_owned())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "failed opening child stdout".to_owned())?;

    let state = Arc::new(BridgeState {
        io: Mutex::new((stdin, BufReader::new(stdout))),
    });

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("failed binding local MCP bridge: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let cancel = CancellationToken::new();
    let shutdown_token = cancel.clone();

    let app = Router::new()
        .route("/health", get(|| async { Json(json!({ "ok": true })) }))
        .route("/", post(handle_rpc))
        .route("/mcp", post(handle_rpc))
        .with_state(state);

    tokio::spawn(async move {
        let _child_guard = child;
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                shutdown_token.cancelled().await;
            })
            .await;
    });

    Ok(StdioHttpBridge { addr, cancel })
}

async fn handle_rpc(State(state): State<Arc<BridgeState>>, Json(payload): Json<Value>) -> Response {
    let is_notification = payload.get("id").is_none();
    let serialized = match serde_json::to_string(&payload) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    let mut guard = state.io.lock().await;
    let (stdin, stdout) = &mut *guard;

    if let Err(e) = stdin.write_all(format!("{serialized}\n").as_bytes()).await {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("failed writing to stdio MCP server: {e}") })),
        )
            .into_response();
    }
    if let Err(e) = stdin.flush().await {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("failed flushing stdio MCP server: {e}") })),
        )
            .into_response();
    }

    if is_notification {
        return StatusCode::ACCEPTED.into_response();
    }

    let mut line = String::new();
    match tokio::time::timeout(
        std::time::Duration::from_secs(60),
        stdout.read_line(&mut line),
    )
    .await
    {
        Ok(Ok(0)) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": "stdio MCP server closed stdout" })),
        )
            .into_response(),
        Ok(Ok(_)) => match serde_json::from_str::<Value>(line.trim()) {
            Ok(resp_val) => Json(resp_val).into_response(),
            Err(e) => (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("invalid JSON-RPC response from child: {e}") })),
            )
                .into_response(),
        },
        Ok(Err(e)) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("error reading stdio MCP server: {e}") })),
        )
            .into_response(),
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(json!({ "error": "stdio MCP server timed out" })),
        )
            .into_response(),
    }
}
