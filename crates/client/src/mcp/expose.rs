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

    let mut cmd = build_stdio_command(program, args);
    let mut child = cmd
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
        let kill_token = shutdown_token.clone();
        let server = axum::serve(listener, app).with_graceful_shutdown(async move {
            shutdown_token.cancelled().await;
        });
        tokio::select! {
            _ = server => {}
            () = kill_token.cancelled() => {
                // Allow brief graceful HTTP teardown before terminating the stdio child.
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            }
        }
        #[cfg(windows)]
        if let Some(pid) = child.id() {
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .status();
        }
        let _ = child.start_kill();
        let _ = child.wait().await;
    });

    Ok(StdioHttpBridge { addr, cancel })
}

fn build_stdio_command(program: &str, args: &[String]) -> Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

        let p_path = std::path::Path::new(program);
        let has_exe_ext = p_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));

        // On Windows, `npx`, `pnpm`, `yarn`, etc. resolve to `.cmd` / `.bat` shims which
        // fail with `os error 2` unless invoked via `cmd.exe /C` (with CREATE_NO_WINDOW).
        let mut cmd = if has_exe_ext && p_path.is_file() {
            let mut c = Command::new(program);
            c.args(args);
            c
        } else {
            let mut c = Command::new("cmd.exe");
            c.arg("/D").arg("/S").arg("/C").arg(program).args(args);
            c
        };
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new(program);
        cmd.args(args);
        cmd.kill_on_drop(true);
        cmd
    }
}

async fn handle_rpc(State(state): State<Arc<BridgeState>>, Json(payload): Json<Value>) -> Response {
    let request_id = payload.get("id").cloned();
    let is_notification = request_id.as_ref().is_none_or(Value::is_null);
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

    let expected_id = request_id.expect("checked non-null");
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);

    loop {
        let mut line = String::new();
        let read_res = tokio::time::timeout_at(deadline, stdout.read_line(&mut line)).await;
        match read_res {
            Ok(Ok(0)) => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({ "error": "stdio MCP server closed stdout" })),
                )
                    .into_response();
            }
            Ok(Ok(_)) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match serde_json::from_str::<Value>(trimmed) {
                    Ok(resp_val) => {
                        // Skip async notifications (`id` absent/null) and mismatched stale IDs.
                        if resp_val.get("id") == Some(&expected_id) {
                            return Json(resp_val).into_response();
                        }
                    }
                    Err(e) => {
                        return (
                            StatusCode::BAD_GATEWAY,
                            Json(json!({ "error": format!("invalid JSON-RPC response from child: {e}") })),
                        )
                            .into_response();
                    }
                }
            }
            Ok(Err(e)) => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({ "error": format!("error reading stdio MCP server: {e}") })),
                )
                    .into_response();
            }
            Err(_) => {
                return (
                    StatusCode::GATEWAY_TIMEOUT,
                    Json(json!({ "error": "stdio MCP server timed out" })),
                )
                    .into_response();
            }
        }
    }
}
