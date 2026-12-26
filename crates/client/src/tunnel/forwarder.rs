//! Local HTTP/WS/SSE/TCP forwarder supporting:
//! - Path-prefix routing (`--route /api=http://127.0.0.1:8000`)
//! - Host header mode (`rewrite`, `preserve`, or custom host)
//! - Custom request/response header injection
//! - Local CORS preflight + header bypass (`--prevent-cors`)
//! - Local Mock rule interception
//! - Mid-flight Breakpoint suspension, mutation, synthetic respond, and abort
//! - Zero-buffered SSE streaming with live `SseEventRecord` capture
//! - WebSocket bidirectional proxying with live `WsFrameRecord` capture

use std::collections::HashMap;
use std::convert::Infallible;
use std::io::Read;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use flate2::read::{DeflateDecoder, GzDecoder};
use futures_util::{SinkExt, StreamExt};
use http::header::{HeaderName, HeaderValue};
use http::{HeaderMap, Method, Request, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use telpora_protocol::{StreamHeader, StreamKind};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::protocol::Role as WsRole;
use tracing::debug;
use url::Url;
use uuid::Uuid;

use crate::inspector::breakpoints::{
    BreakpointPhase, BreakpointResolution, DEFAULT_BREAKPOINT_TIMEOUT_SECS, PausedRequest,
    RequestMatchCtx, ResponseMatchCtx, TimeoutAction, WsMatchCtx, prepare_inline_body,
};
use crate::inspector::{
    CapturedExchange, Inspector, ProxyRewritePhase, ProxyRewriteRecord, ProxyRewriteTarget,
    SseEventRecord, TrafficKind, WsDirection, WsFrameRecord, now_unix_ms,
};
use crate::tunnel::config::{LocalHttpsMode, ProxyConfig, ProxyMode};
use crate::tunnel::proxy_warnings::{ProxyWarningPayload, build_mixed_content_warning};

/// How the local forwarder sets the HTTP `Host` header sent to localhost upstreams.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostHeaderMode {
    /// Rewrite `Host` to match the local upstream target (default; required for Herd/Valet/vhosts).
    #[default]
    Rewrite,
    /// Preserve the public tunnel `Host` header verbatim.
    Preserve,
    /// Force a specific custom `Host` header value.
    Custom(String),
}

impl HostHeaderMode {
    /// Parses CLI/config string (`rewrite`, `preserve`, or an explicit custom hostname).
    #[must_use]
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None => Self::Rewrite,
            Some(v) if v.eq_ignore_ascii_case("rewrite") => Self::Rewrite,
            Some(v) if v.eq_ignore_ascii_case("preserve") => Self::Preserve,
            Some(custom) => Self::Custom(custom.to_owned()),
        }
    }
}

/// Resolved local upstream target plus per-target forwarding options.
#[derive(Debug, Clone)]
pub struct LocalTarget {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub host_header: HostHeaderMode,
    pub request_headers: Vec<(String, String)>,
    pub response_headers: Vec<(String, String)>,
    pub prevent_cors: bool,
    pub proxy: ProxyConfig,
    /// True when the user explicitly wrote `http://` or `https://` in the target string.
    pub explicit_scheme: bool,
    /// True when `local_https = "auto"` verified `:443` + TLS/CA handshake on a bare hostname.
    pub local_https_detected: bool,
    /// Populated when a local cert existed on disk but `:443`/TLS verification failed, so we stayed on HTTP.
    pub local_https_fallback_reason: Option<String>,
}

impl LocalTarget {
    /// Parses a port (`3000`), `host:port`, hostname (`myapp.test`), or URL (`https://myapp.test`).
    pub fn parse(raw: &str, prevent_cors: bool) -> Result<Self, String> {
        Self::parse_with_proxy(
            raw,
            HostHeaderMode::Rewrite,
            false,
            Vec::new(),
            Vec::new(),
            prevent_cors,
            ProxyConfig::default(),
        )
    }

    /// Parses a local target with explicit forwarding options and default [`ProxyConfig`].
    pub fn parse_with_options(
        raw: &str,
        host_header: HostHeaderMode,
        request_headers: Vec<(String, String)>,
        response_headers: Vec<(String, String)>,
        prevent_cors: bool,
    ) -> Result<Self, String> {
        Self::parse_with_proxy(
            raw,
            host_header,
            true,
            request_headers,
            response_headers,
            prevent_cors,
            ProxyConfig::default(),
        )
    }

    /// Parses a local target with explicit forwarding options and [`ProxyConfig`] (`D32`).
    ///
    /// - Explicit `http://` or `https://` is NEVER overridden by `local_https`.
    /// - In `ProxyMode::Passthrough`, `host_header` defaults to `Preserve` unless explicitly specified.
    /// - Bare hostnames in `LocalHttpsMode::Auto` start as `http://` until
    ///   [`Self::probe_local_https_if_auto`] verifies `:443` reachability and Rust TLS/CA trust.
    #[allow(clippy::too_many_arguments)]
    pub fn parse_with_proxy(
        raw: &str,
        host_header: HostHeaderMode,
        explicit_host_header: bool,
        request_headers: Vec<(String, String)>,
        response_headers: Vec<(String, String)>,
        prevent_cors: bool,
        proxy: ProxyConfig,
    ) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("local target must not be empty".to_owned());
        }

        let effective_host_header = if proxy.mode == ProxyMode::Passthrough && !explicit_host_header
        {
            HostHeaderMode::Preserve
        } else {
            host_header
        };

        // Plain port number (e.g. "3000") -> resolve dual-stack via `localhost` so both
        // IPv4 (127.0.0.1) and IPv6-only ([::1], e.g. Vite/Next.js/Node 18+) dev servers work.
        if let Ok(port) = trimmed.parse::<u16>() {
            if port == 0 {
                return Err("port must be >= 1".to_owned());
            }
            return Ok(Self {
                scheme: "http".to_owned(),
                host: "localhost".to_owned(),
                port,
                host_header: effective_host_header,
                request_headers,
                response_headers,
                prevent_cors,
                proxy,
                explicit_scheme: false,
                local_https_detected: false,
                local_https_fallback_reason: None,
            });
        }

        if crate::looks_like_filesystem_path(trimmed) {
            return Err(format!(
                "local target '{trimmed}' is a filesystem path, not an HTTP/TCP address"
            ));
        }

        let explicit_scheme = trimmed.contains("://");
        let candidate = if explicit_scheme {
            trimmed.to_owned()
        } else {
            let host_part = trimmed.split('/').next().unwrap_or(trimmed);
            let is_bare_hostname = !host_part.contains(':');
            let scheme_prefix = if is_bare_hostname && proxy.local_https == LocalHttpsMode::Always {
                "https"
            } else {
                "http"
            };
            format!("{scheme_prefix}://{trimmed}")
        };

        let parsed =
            Url::parse(&candidate).map_err(|e| format!("invalid local target '{trimmed}': {e}"))?;
        let scheme = parsed.scheme().to_owned();
        if scheme != "http" && scheme != "https" {
            return Err(format!("unsupported target scheme '{scheme}'"));
        }
        let host = parsed
            .host_str()
            .ok_or_else(|| format!("target '{trimmed}' is missing a host"))?
            .to_owned();
        let port = parsed
            .port_or_known_default()
            .ok_or_else(|| format!("target '{trimmed}' is missing a port"))?;

        Ok(Self {
            scheme,
            host,
            port,
            host_header: effective_host_header,
            request_headers,
            response_headers,
            prevent_cors,
            proxy,
            explicit_scheme,
            local_https_detected: false,
            local_https_fallback_reason: None,
        })
    }

    /// Probes `:443` reachability and Rust TLS/CA trust for bare hostnames when
    /// `proxy.local_https == LocalHttpsMode::Auto` (and explicit `http://` was NOT given).
    /// Upgrades to `https://<host>` only if both `:443` and TLS handshake succeed;
    /// otherwise stays on `http://` and records `local_https_fallback_reason`.
    pub async fn probe_local_https_if_auto(&mut self) {
        if self.explicit_scheme
            || self.proxy.mode == ProxyMode::Passthrough
            || self.proxy.local_https != LocalHttpsMode::Auto
            || self.scheme != "http"
            || self.port != 80
        {
            return;
        }
        if !crate::detect::has_local_tls_cert(&self.host) {
            return;
        }
        match probe_local_https(&self.host, 443, Duration::from_millis(350)).await {
            Ok(()) => {
                self.scheme = "https".to_owned();
                self.port = 443;
                self.local_https_detected = true;
                self.local_https_fallback_reason = None;
            }
            Err(reason) => {
                self.local_https_detected = false;
                self.local_https_fallback_reason = Some(format!(
                    "Local TLS cert found for {} but HTTPS probe on :443 failed ({reason}); staying on HTTP.",
                    self.host
                ));
            }
        }
    }

    /// Returns `host:port` string suitable for TCP connections and protocol `RouteRequest.target`.
    #[must_use]
    pub fn connect_addr(&self) -> String {
        let host_fmt = if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("{host_fmt}:{}", self.port)
    }

    /// Returns the base URL (`http://localhost:3000` or `https://myapp.test`).
    #[must_use]
    pub fn base_url(&self) -> String {
        let default_port = if self.scheme == "https" { 443 } else { 80 };
        let host_fmt = if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == default_port {
            format!("{}://{host_fmt}", self.scheme)
        } else {
            format!("{}://{host_fmt}:{}", self.scheme, self.port)
        }
    }

    /// Computes the upstream `Host` header value for a given public incoming `Host`.
    #[must_use]
    pub fn effective_host_header(&self, incoming_host: Option<&str>) -> String {
        match &self.host_header {
            HostHeaderMode::Rewrite => {
                let default_port = if self.scheme == "https" { 443 } else { 80 };
                if self.port == default_port {
                    self.host.clone()
                } else {
                    format!("{}:{}", self.host, self.port)
                }
            }
            HostHeaderMode::Preserve => incoming_host
                .map(str::to_owned)
                .unwrap_or_else(|| self.connect_addr()),
            HostHeaderMode::Custom(custom) => custom.clone(),
        }
    }
}

/// Path-prefix route entry evaluated locally inside `crates/client`.
#[derive(Debug, Clone)]
pub struct LocalPathRoute {
    pub prefix: String,
    pub target: Arc<LocalTarget>,
}

/// Callback invoked when the local forwarder detects an actionable mixed-content warning (`D32`).
pub type ProxyWarningSink = Arc<dyn Fn(ProxyWarningPayload) + Send + Sync>;

/// Per-tunnel local routing table (default target + optional longest-prefix `--route` overrides).
#[derive(Clone)]
pub struct TunnelRouteTable {
    pub scope_key: String,
    pub default_target: Arc<LocalTarget>,
    pub path_routes: Vec<LocalPathRoute>,
    pub tunnel_id: String,
    pub cwd: Option<String>,
    pub warning_sink: Option<ProxyWarningSink>,
}

impl std::fmt::Debug for TunnelRouteTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TunnelRouteTable")
            .field("scope_key", &self.scope_key)
            .field("default_target", &self.default_target)
            .field("path_routes", &self.path_routes)
            .field("tunnel_id", &self.tunnel_id)
            .field("cwd", &self.cwd)
            .field("warning_sink", &self.warning_sink.is_some())
            .finish()
    }
}

impl TunnelRouteTable {
    /// Creates a single-target routing table with no path overrides.
    #[must_use]
    pub fn single(scope_key: impl Into<String>, target: Arc<LocalTarget>) -> Self {
        let scope = scope_key.into();
        Self {
            tunnel_id: scope.clone(),
            scope_key: scope,
            default_target: target,
            path_routes: Vec::new(),
            cwd: None,
            warning_sink: None,
        }
    }

    /// Attaches tunnel warning context (`tunnel_id`, optional project `cwd`, and warning sink).
    #[must_use]
    pub fn with_warning_context(
        mut self,
        tunnel_id: impl Into<String>,
        cwd: Option<String>,
        warning_sink: Option<ProxyWarningSink>,
    ) -> Self {
        self.tunnel_id = tunnel_id.into();
        self.cwd = cwd;
        self.warning_sink = warning_sink;
        self
    }

    /// Resolves the best local target for `path` using longest-prefix matching.
    #[must_use]
    pub fn resolve_for_path(&self, path: &str) -> Arc<LocalTarget> {
        let path_only = path.split('?').next().unwrap_or(path);
        let mut best: Option<&LocalPathRoute> = None;
        for route in &self.path_routes {
            let prefix = route.prefix.trim_end_matches('/');
            let matched = if prefix.is_empty() || prefix == "/" {
                true
            } else {
                path_only == prefix || path_only.starts_with(&format!("{prefix}/"))
            };
            if matched && best.is_none_or(|b| route.prefix.len() > b.prefix.len()) {
                best = Some(route);
            }
        }
        best.map_or_else(
            || Arc::clone(&self.default_target),
            |r| Arc::clone(&r.target),
        )
    }
}

/// Map from granted `route_id` -> [`TunnelRouteTable`].
pub type TunnelRoutingMap = HashMap<String, TunnelRouteTable>;

/// Parses a `Header-Name: Value` CLI/config header pair.
pub fn parse_header_pair(raw: &str) -> Result<(String, String), String> {
    let (k, v) = raw
        .split_once(':')
        .ok_or_else(|| format!("invalid header '{raw}' (expected 'Name: Value')"))?;
    let name = k.trim();
    if name.is_empty() || HeaderName::from_bytes(name.as_bytes()).is_err() {
        return Err(format!("invalid header name '{name}'"));
    }
    let val = v.trim();
    if HeaderValue::from_str(val).is_err() {
        return Err(format!("invalid header value for '{name}'"));
    }
    Ok((name.to_owned(), val.to_owned()))
}

/// Parses a `--route /api=http://127.0.0.1:8000` pair into `(prefix, target)`.
pub fn parse_route_pair(raw: &str) -> Result<(String, String), String> {
    let (prefix, target) = raw
        .split_once('=')
        .ok_or_else(|| format!("invalid route '{raw}' (expected '/prefix=target')"))?;
    let p = prefix.trim();
    let t = target.trim();
    if !p.starts_with('/') || t.is_empty() {
        return Err(format!(
            "invalid route '{raw}' (prefix must start with '/' and target must be non-empty)"
        ));
    }
    Ok((p.to_owned(), t.to_owned()))
}

/// Maximum buffered request/response body size in local forwarder (50 MiB).
const MAX_LOCAL_BUFFERED_BODY_BYTES: usize = 50 * 1024 * 1024;
/// Maximum artificial mock delay (60 seconds) to prevent Tokio timer panics.
const MAX_MOCK_DELAY_MS: u64 = 60_000;

fn allow_insecure_local_tls() -> bool {
    std::env::var("TELPORA_INSECURE_LOCAL_TLS")
        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn load_local_dev_reqwest_certs() -> Vec<reqwest::Certificate> {
    crate::detect::site::load_local_dev_ca_pems()
        .into_iter()
        .flat_map(|pem| reqwest::Certificate::from_pem_bundle(&pem).unwrap_or_default())
        .collect()
}

/// Shared HTTP client for local forwarding.
/// Uses `connect_timeout` ONLY (no total request timeout) so long-lived SSE streams
/// are never killed at 300s. Trusts the OS native certificate store (`rustls-platform-verifier`)
/// plus any detected local dev root CAs (Lerd, Yerd, Herd, Valet, mkcert, Lando, ServBay,
/// Laragon, Warden), and keeps TLS verification enabled unless opted out via
/// `TELPORA_INSECURE_LOCAL_TLS=1`.
pub fn build_local_http_client() -> reqwest::Client {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10));
    let local_certs = load_local_dev_reqwest_certs();
    if !local_certs.is_empty() {
        builder = builder.tls_certs_merge(local_certs);
    }
    if allow_insecure_local_tls() {
        builder = builder.danger_accept_invalid_certs(true);
    }
    builder.build().unwrap_or_default()
}

fn local_ws_http_client() -> &'static reqwest::Client {
    static WS_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    WS_CLIENT.get_or_init(|| {
        let mut builder = reqwest::Client::builder()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10));
        let local_certs = load_local_dev_reqwest_certs();
        if !local_certs.is_empty() {
            builder = builder.tls_certs_merge(local_certs);
        }
        if allow_insecure_local_tls() {
            builder = builder.danger_accept_invalid_certs(true);
        }
        builder.build().unwrap_or_default()
    })
}

/// Ensures `path_and_query` is strictly an origin-form path starting with a single `/`
/// so a breakpoint mutation like `@evil.com/x` or `//evil.com/x` can never hijack
/// `format!("{}{}", target.base_url(), path_and_query)` into SSRF.
fn sanitize_origin_path(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok("/".to_owned());
    }
    if !trimmed.starts_with('/')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/\\")
        || trimmed.contains('\r')
        || trimmed.contains('\n')
        || trimmed.contains('\0')
    {
        return Err("mutated request path must be a valid origin-form path starting with '/'");
    }
    Ok(trimmed.to_owned())
}

/// Handles one incoming multiplexed Yamux data stream (HTTP, WebSocket, or Raw TCP).
pub async fn handle_stream<S>(
    mut stream: S,
    header: StreamHeader,
    table: TunnelRouteTable,
    inspector: Option<Inspector>,
    http_client: reqwest::Client,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    match header.kind {
        StreamKind::Tcp => {
            let addr = table.default_target.connect_addr();
            if let Ok(mut local) = tokio::net::TcpStream::connect(&addr).await {
                let _ = tokio::io::copy_bidirectional(&mut stream, &mut local).await;
            }
        }
        StreamKind::Ws => {
            let io = TokioIo::new(stream);
            let header = Arc::new(header);
            let table = Arc::new(table);
            let svc = service_fn(move |req: Request<Incoming>| {
                let header = Arc::clone(&header);
                let table = Arc::clone(&table);
                let inspector = inspector.clone();
                async move {
                    Ok::<_, Infallible>(forward_ws_request(req, &header, &table, inspector).await)
                }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(io, svc)
                .with_upgrades()
                .await;
        }
        StreamKind::Http => {
            let io = TokioIo::new(stream);
            let header = Arc::new(header);
            let table = Arc::new(table);
            let svc = service_fn(move |req: Request<Incoming>| {
                let header = Arc::clone(&header);
                let table = Arc::clone(&table);
                let inspector = inspector.clone();
                let client = http_client.clone();
                async move {
                    Ok::<_, Infallible>(
                        forward_http_request(req, &header, &table, inspector, client).await,
                    )
                }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(io, svc)
                .await;
        }
    }
}

type RespBody = BoxBody<Bytes, std::io::Error>;

fn full_body(bytes: impl Into<Bytes>) -> RespBody {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed()
}

/// Forwards a single HTTP/1.1 request through CORS, Local Mocks, Mid-Flight Breakpoints,
/// path-prefix routing, header rewrites, zero-buffered SSE tap, and Inspector capture.
async fn forward_http_request(
    req: Request<Incoming>,
    stream_header: &StreamHeader,
    table: &TunnelRouteTable,
    inspector: Option<Inspector>,
    client: reqwest::Client,
) -> Response<RespBody> {
    let started = Instant::now();
    let (parts, incoming_body) = req.into_parts();

    let mut method = parts.method.as_str().to_owned();
    let mut path_and_query = parts
        .uri
        .path_and_query()
        .map_or_else(|| "/".to_owned(), |pq| pq.as_str().to_owned());
    let mut req_headers: Vec<(String, String)> = parts
        .headers
        .iter()
        .map(|(k, v)| {
            (
                k.as_str().to_owned(),
                v.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let incoming_host = stream_header.host.clone().or_else(|| {
        req_headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("host"))
            .map(|(_, v)| v.clone())
    });

    let mut req_body =
        match http_body_util::Limited::new(incoming_body, MAX_LOCAL_BUFFERED_BODY_BYTES)
            .collect()
            .await
        {
            Ok(collected) => collected.to_bytes().to_vec(),
            Err(err) => {
                debug!(error = %err, "failed reading visitor HTTP body");
                if err
                    .downcast_ref::<http_body_util::LengthLimitError>()
                    .is_some()
                {
                    return simple_response(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "request body exceeds limit",
                    );
                }
                return simple_response(StatusCode::BAD_REQUEST, "failed reading request body");
            }
        };

    let target = table.resolve_for_path(&path_and_query);

    // 1. Local CORS preflight short-circuit (`--prevent-cors`).
    if target.prevent_cors && method.eq_ignore_ascii_case("OPTIONS") {
        let mut resp = Response::builder()
            .status(StatusCode::NO_CONTENT)
            .body(full_body(Bytes::new()))
            .expect("valid CORS preflight response");
        apply_cors_headers(resp.headers_mut(), &req_headers);
        return resp;
    }

    // 2. Local Mock rule interception (evaluated before breakpoints and upstream).
    if let Some(ref insp) = inspector
        && let Some(mock) = insp
            .mocks()
            .find_match(&table.scope_key, &method, &path_and_query)
    {
        if mock.delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(mock.delay_ms.min(MAX_MOCK_DELAY_MS))).await;
        }
        let status = StatusCode::from_u16(mock.status).unwrap_or(StatusCode::OK);
        let mut resp = Response::builder().status(status);
        let mut resp_headers = mock.headers.clone();
        if !resp_headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            resp_headers.push(("content-type".to_owned(), "application/json".to_owned()));
        }
        resp_headers.push(("x-telpora-mock".to_owned(), mock.id.clone()));
        for (k, v) in &resp_headers {
            if let (Ok(hn), Ok(hv)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                resp = resp.header(hn, hv);
            }
        }
        let body_bytes = mock.body.into_bytes();
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        insp.record(CapturedExchange {
            id: Uuid::new_v4(),
            trace_id: Some(stream_header.trace_id),
            route_id: stream_header.route_id.clone(),
            scope_key: table.scope_key.clone(),
            kind: TrafficKind::Http,
            client_ip: stream_header.client_ip.clone(),
            timestamp_unix_ms: now_unix_ms(),
            duration_ms,
            method,
            path: path_and_query,
            host: incoming_host,
            request_headers: req_headers,
            request_body: req_body,
            status: status.as_u16(),
            response_headers: resp_headers,
            response_body: body_bytes.clone(),
            decoded_webhook: None,
            mocked: true,
            intercepted: false,
            breakpoint_rule: None,
            ws_frames: Vec::new(),
            sse_events: Vec::new(),
            proxy_rewrites: Vec::new(),
        });
        return resp
            .body(full_body(body_bytes))
            .unwrap_or_else(|_| simple_response(StatusCode::INTERNAL_SERVER_ERROR, "mock error"));
    }

    // 3. Mid-flight Request Breakpoint interception (pause -> mutate/respond/abort/step-into-response).
    let mut force_break_on_response = false;
    let mut step_through_rule_id = String::new();
    let mut step_through_rule_name = String::new();
    let mut intercepted = false;
    let mut breakpoint_rule_name: Option<String> = None;

    if let Some(ref insp) = inspector
        && let Some(bp_rule) = insp.breakpoints().find_request_match(&RequestMatchCtx {
            scope_key: &table.scope_key,
            host: incoming_host.as_deref(),
            method: &method,
            path_and_query: &path_and_query,
            headers: &req_headers,
            body: &req_body,
        })
    {
        let hit = insp.breakpoints().record_hit(&bp_rule.id);
        if hit.hit_count > 0 {
            insp.emit_rules_changed();
        }
        let now_ms = now_unix_ms();
        let timeout = bp_rule.effective_timeout();
        let timeout_ms = i64::try_from(timeout.as_millis()).unwrap_or(300_000);
        let (inline_body, body_size_bytes, body_truncated, body_is_binary) =
            prepare_inline_body(&req_body, &req_headers);
        let snapshot = PausedRequest {
            id: format!("pause_{}", Uuid::new_v4().simple()),
            rule_id: bp_rule.id.clone(),
            rule_name: bp_rule.name.clone(),
            phase: BreakpointPhase::Request,
            scope_key: table.scope_key.clone(),
            route_id: stream_header.route_id.clone(),
            host: incoming_host.clone(),
            tunnel_name: incoming_host.clone(),
            method: method.clone(),
            path: path_and_query.clone(),
            headers: req_headers.clone(),
            body: inline_body,
            body_size_bytes,
            body_truncated,
            body_is_binary,
            paused_at_unix_ms: now_ms,
            expires_at_unix_ms: now_ms.saturating_add(timeout_ms),
            response_status: None,
            response_headers: Vec::new(),
            response_body: Vec::new(),
            response_body_size_bytes: 0,
            response_body_truncated: false,
            response_body_is_binary: false,
            response_decoded_from: None,
            ws_direction: None,
            ws_opcode: None,
            ws_seq: None,
            ws_entry_id: None,
        };
        let (paused, rx) = insp.breakpoints().register_pause_item(snapshot);
        let pause_id = paused.id.clone();
        insp.emit_breakpoint_hit(paused);

        let insp_cleanup = insp.clone();
        let resolution = insp
            .breakpoints()
            .wait_for_resolution_with_cleanup(
                &pause_id,
                BreakpointPhase::Request,
                rx,
                timeout,
                bp_rule.timeout_action,
                move |pid| insp_cleanup.emit_breakpoint_resolved(pid),
            )
            .await;
        insp.emit_breakpoint_resolved(pause_id);

        match resolution {
            BreakpointResolution::Continue {
                method: m,
                path: p,
                headers: h,
                body: b,
                break_on_response,
                delay_ms,
            } => {
                if let Some(ms) = delay_ms
                    && ms > 0
                {
                    tokio::time::sleep(Duration::from_millis(ms.min(60_000))).await;
                }
                let mut mutated = false;
                if let Some(new_method) = m
                    && !new_method.trim().is_empty()
                {
                    if new_method != method {
                        mutated = true;
                    }
                    method = new_method;
                }
                if let Some(new_path) = p
                    && !new_path.trim().is_empty()
                {
                    if new_path != path_and_query {
                        mutated = true;
                    }
                    path_and_query = new_path;
                }
                if let Some(new_headers) = h {
                    mutated = true;
                    req_headers = new_headers;
                }
                if let Some(new_body) = b {
                    mutated = true;
                    req_body = new_body;
                    normalize_content_length(&mut req_headers, req_body.len(), false);
                }
                if mutated || delay_ms.is_some_and(|ms| ms > 0) {
                    intercepted = true;
                    breakpoint_rule_name = Some(bp_rule.name.clone());
                }
                if break_on_response {
                    force_break_on_response = true;
                    step_through_rule_id = bp_rule.id.clone();
                    step_through_rule_name = bp_rule.name.clone();
                }
            }
            BreakpointResolution::Respond {
                status,
                mut headers,
                body,
                delay_ms,
            } => {
                if let Some(ms) = delay_ms
                    && ms > 0
                {
                    tokio::time::sleep(Duration::from_millis(ms.min(60_000))).await;
                }
                normalize_content_length(&mut headers, body.len(), true);
                let sc = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
                let mut builder = Response::builder().status(sc);
                for (k, v) in &headers {
                    if let (Ok(hn), Ok(hv)) = (
                        HeaderName::from_bytes(k.as_bytes()),
                        HeaderValue::from_str(v),
                    ) {
                        builder = builder.header(hn, hv);
                    }
                }
                let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                insp.record(CapturedExchange {
                    id: Uuid::new_v4(),
                    trace_id: Some(stream_header.trace_id),
                    route_id: stream_header.route_id.clone(),
                    scope_key: table.scope_key.clone(),
                    kind: TrafficKind::Http,
                    client_ip: stream_header.client_ip.clone(),
                    timestamp_unix_ms: now_unix_ms(),
                    duration_ms,
                    method,
                    path: path_and_query,
                    host: incoming_host,
                    request_headers: req_headers,
                    request_body: req_body,
                    status: sc.as_u16(),
                    response_headers: headers,
                    response_body: body.clone(),
                    decoded_webhook: None,
                    mocked: true,
                    intercepted: true,
                    breakpoint_rule: Some(bp_rule.name.clone()),
                    ws_frames: Vec::new(),
                    sse_events: Vec::new(),
                    proxy_rewrites: Vec::new(),
                });
                return builder.body(full_body(body)).unwrap_or_else(|_| {
                    simple_response(StatusCode::BAD_GATEWAY, "bp respond err")
                });
            }
            BreakpointResolution::Abort { reason, status } => {
                let sc = status
                    .and_then(|s| StatusCode::from_u16(s).ok())
                    .unwrap_or(StatusCode::BAD_GATEWAY);
                let msg = reason.unwrap_or_else(|| "aborted at breakpoint".to_owned());
                return simple_response(sc, &msg);
            }
            BreakpointResolution::ContinueResponse { .. }
            | BreakpointResolution::ContinueWsFrame { .. }
            | BreakpointResolution::DropWsFrame => {}
        }
    }

    // 4. Re-resolve target if breakpoint mutated the path (guard against @evil.com / //evil.com SSRF).
    let safe_path = match sanitize_origin_path(&path_and_query) {
        Ok(p) => p,
        Err(msg) => return simple_response(StatusCode::BAD_REQUEST, msg),
    };
    path_and_query = safe_path;
    let target = table.resolve_for_path(&path_and_query);
    let url = format!("{}{}", target.base_url(), path_and_query);

    let Ok(req_method) = Method::from_bytes(method.as_bytes()) else {
        return simple_response(StatusCode::BAD_REQUEST, "invalid HTTP method");
    };

    let wants_uncompressed_response = force_break_on_response
        || inspector
            .as_ref()
            .is_some_and(|i| i.breakpoints().has_active_response_rules());
    let upstream_req_headers: Vec<(String, String)> = if wants_uncompressed_response {
        let mut h: Vec<(String, String)> = req_headers
            .iter()
            .filter(|(k, _)| !k.eq_ignore_ascii_case("accept-encoding"))
            .cloned()
            .collect();
        h.push(("accept-encoding".to_owned(), "identity".to_owned()));
        h
    } else {
        req_headers.clone()
    };

    let mut proxy_rewrites: Vec<ProxyRewriteRecord> = Vec::new();
    let public_proto = resolve_public_proto(stream_header, &req_headers);
    let effective_host = target.effective_host_header(incoming_host.as_deref());
    let mut upstream_req = apply_upstream_headers(
        client.request(req_method, &url),
        &target,
        stream_header,
        incoming_host.as_deref(),
        &effective_host,
        public_proto,
        &upstream_req_headers,
        false,
        &mut proxy_rewrites,
    );
    if !req_body.is_empty() {
        upstream_req = upstream_req.body(req_body.clone());
    }

    let upstream_resp = match upstream_req.send().await {
        Ok(r) => r,
        Err(err) => {
            debug!(url = %url, error = %err, "local upstream connection failed");
            let err_body = format!(
                "failed connecting to local target {}: {err}",
                target.base_url()
            );
            let resp_headers = vec![
                (
                    "content-type".to_owned(),
                    "text/plain; charset=utf-8".to_owned(),
                ),
                (
                    telpora_protocol::UPSTREAM_DOWN_HEADER.to_owned(),
                    "1".to_owned(),
                ),
            ];
            let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            if let Some(ref insp) = inspector {
                insp.record(CapturedExchange {
                    id: Uuid::new_v4(),
                    trace_id: Some(stream_header.trace_id),
                    route_id: stream_header.route_id.clone(),
                    scope_key: table.scope_key.clone(),
                    kind: TrafficKind::Http,
                    client_ip: stream_header.client_ip.clone(),
                    timestamp_unix_ms: now_unix_ms(),
                    duration_ms,
                    method,
                    path: path_and_query,
                    host: incoming_host,
                    request_headers: req_headers.clone(),
                    request_body: req_body,
                    status: StatusCode::BAD_GATEWAY.as_u16(),
                    response_headers: resp_headers.clone(),
                    response_body: err_body.as_bytes().to_vec(),
                    decoded_webhook: None,
                    mocked: false,
                    intercepted,
                    breakpoint_rule: breakpoint_rule_name,
                    ws_frames: Vec::new(),
                    sse_events: Vec::new(),
                    proxy_rewrites,
                });
            }
            let mut resp = simple_response(StatusCode::BAD_GATEWAY, &err_body);
            resp.headers_mut().insert(
                HeaderName::from_static(telpora_protocol::UPSTREAM_DOWN_HEADER),
                HeaderValue::from_static("1"),
            );
            return resp;
        }
    };

    let status = upstream_resp.status();
    let mut resp_headers: Vec<(String, String)> = upstream_resp
        .headers()
        .iter()
        .filter(|(k, _)| !is_hop_by_hop_response(k.as_str(), false))
        .map(|(k, v)| {
            (
                k.as_str().to_owned(),
                v.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    for (k, v) in &target.response_headers {
        resp_headers.push((k.clone(), v.clone()));
    }
    let raw_link_mixed_sample = if target.proxy.mode == ProxyMode::Smart
        && target.proxy.warnings
        && public_proto == "https"
    {
        incoming_host
            .as_deref()
            .and_then(|pub_host| find_mixed_content_in_headers(&resp_headers, pub_host))
    } else {
        None
    };
    rewrite_response_headers(
        &mut resp_headers,
        &target,
        &effective_host,
        incoming_host.as_deref(),
        public_proto,
        &mut proxy_rewrites,
    );
    maybe_inject_upgrade_insecure_csp(
        &mut resp_headers,
        &target,
        public_proto,
        &mut proxy_rewrites,
    );

    let is_sse = resp_headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("content-type")
            && v.to_ascii_lowercase().contains("text/event-stream")
    });

    // 5A. Zero-buffered SSE streaming path with live `SseEventRecord` capture.
    if is_sse {
        let entry_id = Uuid::new_v4();
        let initial_duration = u64::try_from(started.elapsed().as_millis()).unwrap_or(0);
        if let Some(ref insp) = inspector {
            insp.record(CapturedExchange {
                id: entry_id,
                trace_id: Some(stream_header.trace_id),
                route_id: stream_header.route_id.clone(),
                scope_key: table.scope_key.clone(),
                kind: TrafficKind::Sse,
                client_ip: stream_header.client_ip.clone(),
                timestamp_unix_ms: now_unix_ms(),
                duration_ms: initial_duration,
                method,
                path: path_and_query,
                host: incoming_host,
                request_headers: req_headers.clone(),
                request_body: req_body,
                status: status.as_u16(),
                response_headers: resp_headers.clone(),
                response_body: Vec::new(),
                decoded_webhook: None,
                mocked: false,
                intercepted,
                breakpoint_rule: breakpoint_rule_name.clone(),
                ws_frames: Vec::new(),
                sse_events: Vec::new(),
                proxy_rewrites: proxy_rewrites.clone(),
            });
        }

        let (tx, rx) = mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(32);
        let insp_clone = inspector.clone();
        tokio::spawn(async move {
            let mut upstream_resp = upstream_resp;
            let mut pending_text = String::new();
            let mut seq = 0u64;
            loop {
                match upstream_resp.chunk().await {
                    Ok(Some(chunk)) => {
                        if let Some(ref insp) = insp_clone {
                            pending_text.push_str(&String::from_utf8_lossy(&chunk));
                            if pending_text.contains('\r') {
                                pending_text = pending_text.replace("\r\n", "\n");
                            }
                            while let Some(idx) = pending_text.find("\n\n") {
                                let block = pending_text[..idx].to_owned();
                                pending_text.drain(..idx + 2);
                                if let Some(evt) = parse_sse_block(&block, &mut seq) {
                                    insp.push_sse_event(entry_id, evt);
                                }
                            }
                            if pending_text.len() > 1024 * 1024 {
                                let keep_from = pending_text.len().saturating_sub(64 * 1024);
                                let boundary = pending_text.ceil_char_boundary(keep_from);
                                pending_text.drain(..boundary);
                            }
                        }
                        if tx.send(Ok(Frame::data(chunk))).await.is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(err) => {
                        let _ = tx.send(Err(std::io::Error::other(err.to_string()))).await;
                        break;
                    }
                }
            }
            if let Some(ref insp) = insp_clone {
                let dur = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                insp.update_entry(entry_id, |e| e.duration_ms = dur);
            }
        });

        let stream = tokio_stream_from_rx(rx);
        let body: RespBody = BodyExt::boxed(StreamBody::new(stream));
        let mut resp =
            build_response_headers(status, &resp_headers, target.prevent_cors, &req_headers);
        *resp.body_mut() = body;
        return resp;
    }

    // 5B. Standard buffered HTTP response path with Response Breakpoints + full capture.
    let mut status = status;
    let mut resp_bytes = Vec::new();
    let mut upstream_resp = upstream_resp;
    loop {
        match upstream_resp.chunk().await {
            Ok(Some(chunk)) => {
                if resp_bytes.len().saturating_add(chunk.len()) > MAX_LOCAL_BUFFERED_BODY_BYTES {
                    return simple_response(
                        StatusCode::BAD_GATEWAY,
                        "local upstream response exceeds maximum buffered size",
                    );
                }
                resp_bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(err) => {
                debug!(url = %url, error = %err, "local upstream response stream failed");
                return simple_response(
                    StatusCode::BAD_GATEWAY,
                    "local upstream connection reset mid-response",
                );
            }
        }
    }

    // 5C. Mixed-content warning detection & opt-in same-host HTML rewrite (never on SSE).
    if target.proxy.mode == ProxyMode::Smart && public_proto == "https" {
        let mixed_sample = raw_link_mixed_sample.or_else(|| {
            if target.proxy.warnings
                && is_html_response(&resp_headers)
                && resp_bytes.len() <= MAX_HTML_REWRITE_BYTES
                && let Some(pub_host) = incoming_host.as_deref()
            {
                find_mixed_content_in_html(&resp_headers, &resp_bytes, pub_host)
            } else {
                None
            }
        });
        if let (Some(sample_url), Some(sink)) = (mixed_sample, table.warning_sink.as_ref()) {
            let warning = build_mixed_content_warning(
                &table.tunnel_id,
                table.cwd.as_deref(),
                &target.host,
                &resp_headers,
                &sample_url,
            );
            sink(warning);
        }
        if target.proxy.rewrite_html
            && let Some(pub_host) = incoming_host.as_deref()
        {
            maybe_rewrite_same_host_html(
                &mut resp_headers,
                &mut resp_bytes,
                pub_host,
                &mut proxy_rewrites,
            );
        }
    }

    if let Some(ref insp) = inspector
        && (force_break_on_response || insp.breakpoints().has_active_response_rules())
    {
        let decoded_pair = try_decompress_body(&resp_headers, &resp_bytes);
        let (working_body_slice, decoded_from) = match &decoded_pair {
            Some((dec, enc)) => (dec.as_slice(), Some(enc.clone())),
            None => (resp_bytes.as_slice(), None),
        };

        let matched_rule = if force_break_on_response {
            None
        } else {
            insp.breakpoints().find_response_match(&ResponseMatchCtx {
                scope_key: &table.scope_key,
                host: incoming_host.as_deref(),
                method: &method,
                path_and_query: &path_and_query,
                request_headers: &req_headers,
                request_body: &req_body,
                status: status.as_u16(),
                response_headers: &resp_headers,
                response_body: working_body_slice,
            })
        };

        if force_break_on_response || matched_rule.is_some() {
            let (rule_id, rule_name, timeout, timeout_action) = if let Some(ref r) = matched_rule {
                let hit = insp.breakpoints().record_hit(&r.id);
                if hit.hit_count > 0 {
                    insp.emit_rules_changed();
                }
                (
                    r.id.clone(),
                    r.name.clone(),
                    r.effective_timeout(),
                    r.timeout_action,
                )
            } else {
                (
                    step_through_rule_id.clone(),
                    if step_through_rule_name.is_empty() {
                        format!("Response {} {}", method, path_and_query)
                    } else {
                        step_through_rule_name.clone()
                    },
                    Duration::from_secs(DEFAULT_BREAKPOINT_TIMEOUT_SECS),
                    TimeoutAction::Continue,
                )
            };

            let now_ms = now_unix_ms();
            let timeout_ms = i64::try_from(timeout.as_millis()).unwrap_or(300_000);
            let (req_inline, req_size, req_trunc, req_bin) =
                prepare_inline_body(&req_body, &req_headers);
            let (resp_inline, resp_size, resp_trunc, resp_bin) =
                prepare_inline_body(working_body_slice, &resp_headers);

            let snapshot = PausedRequest {
                id: format!("pause_{}", Uuid::new_v4().simple()),
                rule_id,
                rule_name: rule_name.clone(),
                phase: BreakpointPhase::Response,
                scope_key: table.scope_key.clone(),
                route_id: stream_header.route_id.clone(),
                host: incoming_host.clone(),
                tunnel_name: incoming_host.clone(),
                method: method.clone(),
                path: path_and_query.clone(),
                headers: req_headers.clone(),
                body: req_inline,
                body_size_bytes: req_size,
                body_truncated: req_trunc,
                body_is_binary: req_bin,
                paused_at_unix_ms: now_ms,
                expires_at_unix_ms: now_ms.saturating_add(timeout_ms),
                response_status: Some(status.as_u16()),
                response_headers: resp_headers.clone(),
                response_body: resp_inline,
                response_body_size_bytes: resp_size,
                response_body_truncated: resp_trunc,
                response_body_is_binary: resp_bin,
                response_decoded_from: decoded_from,
                ws_direction: None,
                ws_opcode: None,
                ws_seq: None,
                ws_entry_id: None,
            };
            let (paused, rx) = insp.breakpoints().register_pause_item(snapshot);
            let pause_id = paused.id.clone();
            insp.emit_breakpoint_hit(paused);

            let insp_cleanup = insp.clone();
            let resolution = insp
                .breakpoints()
                .wait_for_resolution_with_cleanup(
                    &pause_id,
                    BreakpointPhase::Response,
                    rx,
                    timeout,
                    timeout_action,
                    move |pid| insp_cleanup.emit_breakpoint_resolved(pid),
                )
                .await;
            insp.emit_breakpoint_resolved(pause_id);

            match resolution {
                BreakpointResolution::ContinueResponse {
                    status: new_status,
                    headers: new_headers,
                    body: new_body,
                    delay_ms,
                } => {
                    if let Some(ms) = delay_ms
                        && ms > 0
                    {
                        tokio::time::sleep(Duration::from_millis(ms.min(60_000))).await;
                    }
                    let mut mutated = false;
                    if let Some(s) = new_status
                        && let Ok(sc) = StatusCode::from_u16(s)
                    {
                        if sc != status {
                            mutated = true;
                        }
                        status = sc;
                    }
                    if let Some(h) = new_headers {
                        mutated = true;
                        resp_headers = h;
                    }
                    if let Some(b) = new_body {
                        mutated = true;
                        resp_bytes = b;
                        normalize_content_length(&mut resp_headers, resp_bytes.len(), true);
                    }
                    if mutated || delay_ms.is_some_and(|ms| ms > 0) {
                        intercepted = true;
                        breakpoint_rule_name = Some(rule_name);
                    }
                }
                BreakpointResolution::Respond {
                    status: new_status,
                    mut headers,
                    body,
                    delay_ms,
                } => {
                    if let Some(ms) = delay_ms
                        && ms > 0
                    {
                        tokio::time::sleep(Duration::from_millis(ms.min(60_000))).await;
                    }
                    if let Ok(sc) = StatusCode::from_u16(new_status) {
                        status = sc;
                    }
                    normalize_content_length(&mut headers, body.len(), true);
                    resp_headers = headers;
                    resp_bytes = body;
                    intercepted = true;
                    breakpoint_rule_name = Some(rule_name);
                }
                BreakpointResolution::Abort {
                    reason,
                    status: abort_status,
                } => {
                    let sc = abort_status
                        .and_then(|s| StatusCode::from_u16(s).ok())
                        .unwrap_or(StatusCode::BAD_GATEWAY);
                    let msg = reason.unwrap_or_else(|| "aborted at response breakpoint".to_owned());
                    let duration_ms =
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                    insp.record(CapturedExchange {
                        id: Uuid::new_v4(),
                        trace_id: Some(stream_header.trace_id),
                        route_id: stream_header.route_id.clone(),
                        scope_key: table.scope_key.clone(),
                        kind: TrafficKind::Http,
                        client_ip: stream_header.client_ip.clone(),
                        timestamp_unix_ms: now_unix_ms(),
                        duration_ms,
                        method,
                        path: path_and_query,
                        host: incoming_host,
                        request_headers: req_headers.clone(),
                        request_body: req_body,
                        status: sc.as_u16(),
                        response_headers: vec![(
                            "content-type".to_owned(),
                            "text/plain; charset=utf-8".to_owned(),
                        )],
                        response_body: msg.as_bytes().to_vec(),
                        decoded_webhook: None,
                        mocked: false,
                        intercepted: true,
                        breakpoint_rule: Some(rule_name),
                        ws_frames: Vec::new(),
                        sse_events: Vec::new(),
                        proxy_rewrites: proxy_rewrites.clone(),
                    });
                    return simple_response(sc, &msg);
                }
                BreakpointResolution::Continue { .. }
                | BreakpointResolution::ContinueWsFrame { .. }
                | BreakpointResolution::DropWsFrame => {}
            }
        }
    }

    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

    if let Some(ref insp) = inspector {
        insp.record(CapturedExchange {
            id: Uuid::new_v4(),
            trace_id: Some(stream_header.trace_id),
            route_id: stream_header.route_id.clone(),
            scope_key: table.scope_key.clone(),
            kind: TrafficKind::Http,
            client_ip: stream_header.client_ip.clone(),
            timestamp_unix_ms: now_unix_ms(),
            duration_ms,
            method,
            path: path_and_query,
            host: incoming_host,
            request_headers: req_headers.clone(),
            request_body: req_body,
            status: status.as_u16(),
            response_headers: resp_headers.clone(),
            response_body: resp_bytes.clone(),
            decoded_webhook: None,
            mocked: false,
            intercepted,
            breakpoint_rule: breakpoint_rule_name,
            ws_frames: Vec::new(),
            sse_events: Vec::new(),
            proxy_rewrites,
        });
    }

    let mut resp = build_response_headers(status, &resp_headers, target.prevent_cors, &req_headers);
    *resp.body_mut() = full_body(resp_bytes);
    resp
}

fn normalize_content_length(
    headers: &mut Vec<(String, String)>,
    body_len: usize,
    strip_encoding: bool,
) {
    headers.retain(|(k, _)| {
        !k.eq_ignore_ascii_case("content-length")
            && !k.eq_ignore_ascii_case("transfer-encoding")
            && !(strip_encoding && k.eq_ignore_ascii_case("content-encoding"))
    });
    headers.push(("content-length".to_owned(), body_len.to_string()));
}

const MAX_DECOMPRESSED_BYTES: u64 = 16 * 1024 * 1024;

fn try_decompress_body(headers: &[(String, String)], raw: &[u8]) -> Option<(Vec<u8>, String)> {
    let enc = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-encoding"))
        .map(|(_, v)| v.trim().to_ascii_lowercase())?;
    let mut out = Vec::new();
    if enc == "gzip" || enc == "x-gzip" {
        let mut decoder = GzDecoder::new(raw).take(MAX_DECOMPRESSED_BYTES);
        decoder.read_to_end(&mut out).ok()?;
        Some((out, "gzip".to_owned()))
    } else if enc == "deflate" {
        let mut decoder = DeflateDecoder::new(raw).take(MAX_DECOMPRESSED_BYTES);
        decoder.read_to_end(&mut out).ok()?;
        Some((out, "deflate".to_owned()))
    } else {
        None
    }
}

fn build_response_headers(
    status: StatusCode,
    resp_headers: &[(String, String)],
    prevent_cors: bool,
    req_headers: &[(String, String)],
) -> Response<RespBody> {
    let mut resp = Response::new(full_body(Bytes::new()));
    *resp.status_mut() = status;
    for (k, v) in resp_headers {
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            resp.headers_mut().append(hn, hv);
        }
    }
    if prevent_cors {
        apply_cors_headers(resp.headers_mut(), req_headers);
    }
    resp
}

fn apply_cors_headers(headers: &mut HeaderMap, req_headers: &[(String, String)]) {
    let origin = req_headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("origin"))
        .map(|(_, v)| v.as_str())
        .unwrap_or("*");
    if let Ok(val) = HeaderValue::from_str(origin) {
        headers.insert(HeaderName::from_static("access-control-allow-origin"), val);
    }
    headers.insert(
        HeaderName::from_static("access-control-allow-methods"),
        HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS, HEAD"),
    );
    let req_hdrs = req_headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("access-control-request-headers"))
        .map(|(_, v)| v.as_str())
        .unwrap_or("Authorization, Content-Type, X-Requested-With");
    if let Ok(val) = HeaderValue::from_str(req_hdrs) {
        headers.insert(HeaderName::from_static("access-control-allow-headers"), val);
    }
    headers.insert(
        HeaderName::from_static("access-control-allow-credentials"),
        HeaderValue::from_static("true"),
    );
}

fn simple_response(status: StatusCode, message: &str) -> Response<RespBody> {
    Response::builder()
        .status(status)
        .header("content-type", "text/plain; charset=utf-8")
        .body(full_body(message.as_bytes().to_vec()))
        .expect("valid text response")
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

const MAX_HTML_REWRITE_BYTES: usize = 2 * 1024 * 1024;

/// Verifies BOTH TCP `:port` reachability AND a valid TLS/CA handshake using the
/// same local-dev CA configuration as [`build_local_http_client`].
pub async fn probe_local_https(host: &str, port: u16, timeout: Duration) -> Result<(), String> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(timeout)
        .timeout(timeout);
    let local_certs = load_local_dev_reqwest_certs();
    if !local_certs.is_empty() {
        builder = builder.tls_certs_merge(local_certs);
    }
    if allow_insecure_local_tls() {
        builder = builder.danger_accept_invalid_certs(true);
    }
    let client = builder
        .build()
        .map_err(|e| format!("TLS probe client build error: {e}"))?;
    let host_fmt = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let url = if port == 443 {
        format!("https://{host_fmt}/")
    } else {
        format!("https://{host_fmt}:{port}/")
    };
    client
        .head(&url)
        .send()
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn resolve_public_proto(
    stream_header: &StreamHeader,
    req_headers: &[(String, String)],
) -> &'static str {
    // Edge-verified TLS SNI takes precedence so a visitor cannot spoof `X-Forwarded-Proto: http`
    // to downgrade an HTTPS tunnel.
    if stream_header.tls_sni.is_some() {
        return "https";
    }
    if let Some(xfp) = find_header(req_headers, "x-forwarded-proto") {
        let lower = xfp
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if lower == "https" {
            return "https";
        }
        if lower == "http" {
            return "http";
        }
    }
    if let Some(origin) = find_header(req_headers, "origin")
        && origin.trim().to_ascii_lowercase().starts_with("https://")
    {
        return "https";
    }
    "http"
}

fn is_spoofable_forwarded_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("forwarded")
        || name.eq_ignore_ascii_case("x-forwarded-for")
        || name.eq_ignore_ascii_case("x-forwarded-proto")
        || name.eq_ignore_ascii_case("x-forwarded-host")
        || name.eq_ignore_ascii_case("x-forwarded-port")
        || name.eq_ignore_ascii_case("x-forwarded-ssl")
}

/// Formats an RFC 7239 `Forwarded` header value, quoting IPv6 `for` addresses (`for="[...]"` )
/// and quoting `host` values containing `:` per RFC 7239 §6.
#[must_use]
pub fn format_rfc7239_forwarded(
    client_ip: &str,
    pub_host: Option<&str>,
    public_proto: &str,
) -> String {
    let mut parts = Vec::with_capacity(3);
    let ip = client_ip.trim();
    if !ip.is_empty() {
        if ip.contains(':') {
            let bare = ip.trim_start_matches('[').trim_end_matches(']');
            parts.push(format!("for=\"[{bare}]\""));
        } else {
            parts.push(format!("for={ip}"));
        }
    }
    if let Some(host) = pub_host.map(str::trim).filter(|h| !h.is_empty()) {
        if host.contains(':') {
            parts.push(format!("host=\"{host}\""));
        } else {
            parts.push(format!("host={host}"));
        }
    }
    parts.push(format!("proto={public_proto}"));
    parts.join(";")
}

fn record_header_change(
    rewrites: &mut Vec<ProxyRewriteRecord>,
    phase: ProxyRewritePhase,
    name: &str,
    original: Option<String>,
    rewritten: Option<String>,
    reason: &str,
) {
    if original == rewritten {
        return;
    }
    rewrites.push(ProxyRewriteRecord {
        phase,
        target: ProxyRewriteTarget::Header,
        name: name.to_owned(),
        original,
        rewritten,
        reason: reason.to_owned(),
    });
}

fn find_header_joined(headers: &[(String, String)], name: &str) -> Option<String> {
    let vals: Vec<&str> = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
        .collect();
    if vals.is_empty() {
        None
    } else {
        Some(vals.join(", "))
    }
}

fn extract_host_port(authority: &str, default_port: &str) -> String {
    if let Some(bracket_end) = authority.rfind("]:") {
        return authority[bracket_end + 2..].to_owned();
    }
    if !authority.starts_with('[')
        && let Some((_, port)) = authority.rsplit_once(':')
        && !port.is_empty()
    {
        return port.to_owned();
    }
    default_port.to_owned()
}

fn extract_hostname(authority: &str) -> &str {
    if authority.starts_with('[')
        && let Some(end) = authority.find(']')
    {
        return &authority[1..end];
    }
    authority
        .rsplit_once(':')
        .map_or(authority, |(host, _)| host)
}

#[allow(clippy::too_many_arguments)]
fn apply_upstream_headers(
    mut builder: reqwest::RequestBuilder,
    target: &LocalTarget,
    stream_header: &StreamHeader,
    incoming_host: Option<&str>,
    effective_host: &str,
    public_proto: &str,
    req_headers: &[(String, String)],
    preserve_ws_upgrade: bool,
    proxy_rewrites: &mut Vec<ProxyRewriteRecord>,
) -> reqwest::RequestBuilder {
    builder = builder.header("host", effective_host);

    if target.proxy.mode == ProxyMode::Passthrough {
        for (k, v) in req_headers {
            if is_hop_by_hop_or_host(k, preserve_ws_upgrade) {
                continue;
            }
            builder = builder.header(k.as_str(), v.as_str());
        }
        for (k, v) in &target.request_headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        return builder;
    }

    // Smart mode: strip all incoming spoofable forwarded headers and replace with trusted values.
    let orig_forwarded = find_header_joined(req_headers, "forwarded");
    let orig_xff = find_header_joined(req_headers, "x-forwarded-for");
    let orig_xfp = find_header_joined(req_headers, "x-forwarded-proto");
    let orig_xfh = find_header_joined(req_headers, "x-forwarded-host");
    let orig_xfport = find_header_joined(req_headers, "x-forwarded-port");
    let orig_xfssl = find_header_joined(req_headers, "x-forwarded-ssl");

    let forwarded_val =
        format_rfc7239_forwarded(&stream_header.client_ip, incoming_host, public_proto);
    builder = builder.header("forwarded", &forwarded_val);
    record_header_change(
        proxy_rewrites,
        ProxyRewritePhase::Request,
        "forwarded",
        orig_forwarded,
        Some(forwarded_val),
        "trusted RFC 7239 Forwarded",
    );

    let trusted_ip = stream_header.client_ip.trim();
    if !trusted_ip.is_empty() {
        builder = builder.header("x-forwarded-for", trusted_ip);
        record_header_change(
            proxy_rewrites,
            ProxyRewritePhase::Request,
            "x-forwarded-for",
            orig_xff,
            Some(trusted_ip.to_owned()),
            "trusted client IP (spoof stripped)",
        );
    } else if let Some(spoofed) = orig_xff {
        record_header_change(
            proxy_rewrites,
            ProxyRewritePhase::Request,
            "x-forwarded-for",
            Some(spoofed),
            None,
            "stripped spoofed header",
        );
    }

    builder = builder.header("x-forwarded-proto", public_proto);
    record_header_change(
        proxy_rewrites,
        ProxyRewritePhase::Request,
        "x-forwarded-proto",
        orig_xfp,
        Some(public_proto.to_owned()),
        "trusted public scheme",
    );

    if public_proto == "https" {
        builder = builder.header("x-forwarded-ssl", "on");
        record_header_change(
            proxy_rewrites,
            ProxyRewritePhase::Request,
            "x-forwarded-ssl",
            orig_xfssl,
            Some("on".to_owned()),
            "trusted public scheme",
        );
    } else if let Some(spoofed) = orig_xfssl {
        record_header_change(
            proxy_rewrites,
            ProxyRewritePhase::Request,
            "x-forwarded-ssl",
            Some(spoofed),
            None,
            "stripped spoofed header",
        );
    }

    if let Some(pub_host) = incoming_host {
        builder = builder.header("x-forwarded-host", pub_host);
        record_header_change(
            proxy_rewrites,
            ProxyRewritePhase::Request,
            "x-forwarded-host",
            orig_xfh,
            Some(pub_host.to_owned()),
            "trusted public host",
        );

        let default_port = if public_proto == "https" { "443" } else { "80" };
        let port_val = extract_host_port(pub_host, default_port);
        builder = builder.header("x-forwarded-port", &port_val);
        record_header_change(
            proxy_rewrites,
            ProxyRewritePhase::Request,
            "x-forwarded-port",
            orig_xfport,
            Some(port_val),
            "trusted public port",
        );
    } else {
        if let Some(spoofed) = orig_xfh {
            record_header_change(
                proxy_rewrites,
                ProxyRewritePhase::Request,
                "x-forwarded-host",
                Some(spoofed),
                None,
                "stripped spoofed header",
            );
        }
        if let Some(spoofed) = orig_xfport {
            record_header_change(
                proxy_rewrites,
                ProxyRewritePhase::Request,
                "x-forwarded-port",
                Some(spoofed),
                None,
                "stripped spoofed header",
            );
        }
    }

    for (k, v) in req_headers {
        if is_hop_by_hop_or_host(k, preserve_ws_upgrade) || is_spoofable_forwarded_header(k) {
            continue;
        }
        builder = builder.header(k.as_str(), v.as_str());
    }
    for (k, v) in &target.request_headers {
        builder = builder.header(k.as_str(), v.as_str());
    }
    builder
}

fn rewrite_response_headers(
    resp_headers: &mut [(String, String)],
    target: &LocalTarget,
    effective_host: &str,
    incoming_host: Option<&str>,
    public_proto: &str,
    proxy_rewrites: &mut Vec<ProxyRewriteRecord>,
) {
    if target.proxy.mode == ProxyMode::Passthrough || !target.proxy.rewrite_headers {
        return;
    }
    let Some(pub_host) = incoming_host else {
        return;
    };
    let host_changed = !pub_host.eq_ignore_ascii_case(effective_host);
    if !host_changed && public_proto != "https" {
        return;
    }

    let target_host = target.host.to_ascii_lowercase();
    let eff_hostname = extract_hostname(effective_host).to_ascii_lowercase();
    let pub_hostname = extract_hostname(pub_host).to_ascii_lowercase();
    let matches_local_host = |candidate: &str| -> bool {
        let lower = candidate
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        lower == target_host || (!eff_hostname.is_empty() && lower == eff_hostname)
    };
    let matches_location_host = |candidate: &str| -> bool {
        let lower = candidate
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        matches_local_host(&lower) || (public_proto == "https" && lower == pub_hostname)
    };

    for (k, v) in resp_headers.iter_mut() {
        if k.eq_ignore_ascii_case("location") {
            if let Some(rewritten) = rewrite_location_value(
                v,
                &matches_location_host,
                target.port,
                public_proto,
                pub_host,
            ) && rewritten != *v
            {
                let original = v.clone();
                *v = rewritten.clone();
                record_header_change(
                    proxy_rewrites,
                    ProxyRewritePhase::Response,
                    "location",
                    Some(original),
                    Some(rewritten),
                    "same-host redirect upgrade",
                );
            }
        } else if k.eq_ignore_ascii_case("link") && public_proto == "https" {
            if let Some(rewritten) = rewrite_link_header_value(v, pub_host)
                && rewritten != *v
            {
                let original = v.clone();
                *v = rewritten.clone();
                record_header_change(
                    proxy_rewrites,
                    ProxyRewritePhase::Response,
                    "link",
                    Some(original),
                    Some(rewritten),
                    "same-host Link preload upgrade",
                );
            }
        } else if k.eq_ignore_ascii_case("set-cookie") {
            let original = v.clone();
            let mut updated = if host_changed {
                strip_local_cookie_domain(v, &matches_local_host)
            } else {
                v.clone()
            };
            if public_proto == "https" {
                updated = ensure_cookie_secure(&updated);
            }
            if updated != original {
                *v = updated.clone();
                record_header_change(
                    proxy_rewrites,
                    ProxyRewritePhase::Response,
                    "set-cookie",
                    Some(original),
                    Some(updated),
                    if public_proto == "https" {
                        "ensure Secure cookie over HTTPS"
                    } else {
                        "strip local cookie domain"
                    },
                );
            }
        }
    }
}

/// Rewrites `<http://<pub_host>/...>` entries in an HTTP `Link` header to `https://<pub_host>/...`
/// without touching external domains or already-HTTPS URLs.
fn rewrite_link_header_value(raw: &str, pub_host: &str) -> Option<String> {
    let prefix = format!("http://{pub_host}");
    let prefix_lower = prefix.to_ascii_lowercase();
    let mut changed = false;
    let mut out = String::with_capacity(raw.len() + 16);
    let mut rest = raw;

    while let Some(open_idx) = rest.find('<') {
        out.push_str(&rest[..=open_idx]);
        rest = &rest[open_idx + 1..];
        let Some(close_idx) = rest.find('>') else {
            out.push_str(rest);
            rest = "";
            break;
        };
        let url_part = &rest[..close_idx];
        let trimmed = url_part.trim();
        let trimmed_lower = trimmed.to_ascii_lowercase();
        if trimmed_lower.starts_with(&prefix_lower) {
            let after = &trimmed[prefix.len()..];
            let valid_boundary = after.is_empty()
                || after.starts_with('/')
                || after.starts_with('?')
                || after.starts_with('#');
            if valid_boundary {
                out.push_str("https://");
                out.push_str(pub_host);
                out.push_str(after);
                changed = true;
            } else {
                out.push_str(url_part);
            }
        } else {
            out.push_str(url_part);
        }
        out.push('>');
        rest = &rest[close_idx + 1..];
    }
    out.push_str(rest);
    changed.then_some(out)
}

fn ensure_cookie_secure(raw: &str) -> String {
    let has_secure = raw
        .split(';')
        .skip(1)
        .any(|attr| attr.trim().eq_ignore_ascii_case("secure"));
    if has_secure {
        raw.to_owned()
    } else {
        format!("{}; Secure", raw.trim_end_matches(';').trim_end())
    }
}

fn is_html_response(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("content-type") && v.to_ascii_lowercase().contains("text/html")
    })
}

fn maybe_inject_upgrade_insecure_csp(
    resp_headers: &mut Vec<(String, String)>,
    target: &LocalTarget,
    public_proto: &str,
    proxy_rewrites: &mut Vec<ProxyRewriteRecord>,
) {
    if target.proxy.mode != ProxyMode::Smart
        || !target.proxy.upgrade_insecure
        || public_proto != "https"
        || !is_html_response(resp_headers)
        || has_header(resp_headers, "content-security-policy")
    {
        return;
    }
    let val = "upgrade-insecure-requests".to_owned();
    resp_headers.push(("content-security-policy".to_owned(), val.clone()));
    record_header_change(
        proxy_rewrites,
        ProxyRewritePhase::Response,
        "content-security-policy",
        None,
        Some(val),
        "opt-in upgrade_insecure CSP",
    );
}

fn maybe_rewrite_same_host_html(
    resp_headers: &mut Vec<(String, String)>,
    resp_bytes: &mut Vec<u8>,
    pub_host: &str,
    proxy_rewrites: &mut Vec<ProxyRewriteRecord>,
) {
    if !is_html_response(resp_headers)
        || resp_bytes.is_empty()
        || resp_bytes.len() > MAX_HTML_REWRITE_BYTES
    {
        return;
    }

    let encoding = find_header(resp_headers, "content-encoding")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "identity");

    let (working_bytes, was_decompressed) = match encoding.as_deref() {
        None => (resp_bytes.clone(), false),
        Some("gzip" | "x-gzip" | "deflate") => {
            let Some((decoded, _)) = try_decompress_body(resp_headers, resp_bytes) else {
                return; // Decompression failed -> skip cleanly, never corrupt body.
            };
            if decoded.len() > MAX_HTML_REWRITE_BYTES {
                return;
            }
            (decoded, true)
        }
        Some(_) => {
            // Unsupported encoding (e.g. br, zstd) -> skip cleanly, never corrupt body.
            return;
        }
    };

    let Ok(html) = std::str::from_utf8(&working_bytes) else {
        return;
    };

    let (rewritten_html, count, sample_before, sample_after) =
        replace_same_host_insecure_urls(html, pub_host);
    if count == 0 {
        return;
    }

    *resp_bytes = rewritten_html.into_bytes();
    normalize_content_length(resp_headers, resp_bytes.len(), was_decompressed);

    // Strip stale ETag after body mutation so caches never validate against pre-rewrite bytes.
    if let Some(orig_etag) = find_header_joined(resp_headers, "etag") {
        resp_headers.retain(|(k, _)| !k.eq_ignore_ascii_case("etag"));
        record_header_change(
            proxy_rewrites,
            ProxyRewritePhase::Response,
            "etag",
            Some(orig_etag),
            None,
            "stripped stale ETag after HTML rewrite",
        );
    }

    proxy_rewrites.push(ProxyRewriteRecord {
        phase: ProxyRewritePhase::Response,
        target: ProxyRewriteTarget::Body,
        name: format!("html ({count} URL{})", if count == 1 { "" } else { "s" }),
        original: sample_before,
        rewritten: sample_after,
        reason: "opt-in rewrite_html (same-host)".to_owned(),
    });
}

fn replace_same_host_insecure_urls(
    html: &str,
    pub_host: &str,
) -> (String, usize, Option<String>, Option<String>) {
    let http_needle = format!("http://{pub_host}");
    let ws_needle = format!("ws://{pub_host}");
    let (step1, c1, b1, a1) =
        replace_scheme_prefix(html, &http_needle, &format!("https://{pub_host}"));
    let (step2, c2, b2, a2) =
        replace_scheme_prefix(&step1, &ws_needle, &format!("wss://{pub_host}"));
    (step2, c1 + c2, b1.or(b2), a1.or(a2))
}

fn replace_scheme_prefix(
    input: &str,
    needle: &str,
    replacement: &str,
) -> (String, usize, Option<String>, Option<String>) {
    let needle_lower = needle.to_ascii_lowercase();
    let input_lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len() + 32);
    let mut count = 0usize;
    let mut sample_before: Option<String> = None;
    let mut sample_after: Option<String> = None;
    let mut cursor = 0usize;

    while let Some(rel) = input_lower[cursor..].find(&needle_lower) {
        let idx = cursor + rel;
        let end = idx + needle.len();
        let next_ch = input[end..].chars().next();
        let valid_boundary = matches!(
            next_ch,
            None | Some('/' | '"' | '\'' | ')' | '>' | ' ' | '\t' | '\r' | '\n' | '?' | '#')
        );
        out.push_str(&input[cursor..idx]);
        if valid_boundary {
            out.push_str(replacement);
            count += 1;
            if sample_before.is_none() {
                sample_before = Some(needle.to_owned());
                sample_after = Some(replacement.to_owned());
            }
        } else {
            out.push_str(&input[idx..end]);
        }
        cursor = end;
    }
    out.push_str(&input[cursor..]);
    (out, count, sample_before, sample_after)
}

fn find_mixed_content_in_headers(headers: &[(String, String)], pub_host: &str) -> Option<String> {
    let needle = format!("http://{pub_host}").to_ascii_lowercase();
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("link") {
            continue;
        }
        if let Some(url) = extract_first_matching_url(v, &needle) {
            return Some(url);
        }
    }
    None
}

fn find_mixed_content_in_html(
    headers: &[(String, String)],
    raw: &[u8],
    pub_host: &str,
) -> Option<String> {
    let needle = format!("http://{pub_host}").to_ascii_lowercase();
    let encoding = find_header(headers, "content-encoding")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "identity");
    let decoded;
    let slice = match encoding.as_deref() {
        None => raw,
        Some("gzip" | "x-gzip" | "deflate") => {
            decoded = try_decompress_body(headers, raw)?.0;
            &decoded
        }
        Some(_) => return None,
    };
    let text = std::str::from_utf8(slice).ok()?;
    extract_first_matching_url(text, &needle)
}

fn extract_first_matching_url(haystack: &str, needle_lower: &str) -> Option<String> {
    let lower = haystack.to_ascii_lowercase();
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find(needle_lower) {
        let start = cursor + rel;
        let end = start + needle_lower.len();
        let next_ch = haystack[end..].chars().next();
        if matches!(
            next_ch,
            None | Some('/' | '"' | '\'' | ')' | '>' | ' ' | '\t' | '\r' | '\n' | '?' | '#')
        ) {
            let tail_end = haystack[start..]
                .find(['"', '\'', '>', ')', ' ', '\t', '\r', '\n', '<'])
                .map_or(haystack.len(), |i| start + i);
            return Some(haystack[start..tail_end].to_owned());
        }
        cursor = end;
    }
    None
}

fn rewrite_location_value<F>(
    raw: &str,
    matches_local_host: &F,
    target_port: u16,
    public_proto: &str,
    pub_host: &str,
) -> Option<String>
where
    F: Fn(&str) -> bool,
{
    let trimmed = raw.trim();
    let is_protocol_relative = trimmed.starts_with("//");
    let parse_input = if is_protocol_relative {
        format!("{public_proto}:{trimmed}")
    } else {
        trimmed.to_owned()
    };

    let parsed = Url::parse(&parse_input).ok()?;
    let host = parsed.host_str()?;
    if !matches_local_host(host) {
        return None;
    }

    if let Some(port) = parsed.port() {
        let default_for_scheme = if parsed.scheme() == "https" { 443 } else { 80 };
        if port != target_port && port != default_for_scheme {
            return None;
        }
    }

    let mut suffix = parsed.path().to_owned();
    if let Some(query) = parsed.query() {
        suffix.push('?');
        suffix.push_str(query);
    }
    if let Some(frag) = parsed.fragment() {
        suffix.push('#');
        suffix.push_str(frag);
    }

    if is_protocol_relative {
        Some(format!("//{pub_host}{suffix}"))
    } else {
        Some(format!("{public_proto}://{pub_host}{suffix}"))
    }
}

fn strip_local_cookie_domain<F>(raw: &str, matches_local_host: &F) -> String
where
    F: Fn(&str) -> bool,
{
    let mut parts = raw.split(';');
    let Some(first) = parts.next() else {
        return raw.to_owned();
    };
    let mut kept = Vec::new();
    kept.push(first.trim_end().to_owned());
    for attr in parts {
        let trimmed = attr.trim();
        if let Some((name, val)) = trimmed.split_once('=')
            && name.trim().eq_ignore_ascii_case("domain")
            && matches_local_host(val)
        {
            continue;
        }
        kept.push(trimmed.to_owned());
    }
    kept.join("; ")
}

fn is_hop_by_hop_or_host(name: &str, preserve_ws_upgrade: bool) -> bool {
    if preserve_ws_upgrade
        && (name.eq_ignore_ascii_case("connection") || name.eq_ignore_ascii_case("upgrade"))
    {
        return false;
    }
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host"
            | "connection"
            | "keep-alive"
            | "transfer-encoding"
            | "upgrade"
            | "content-length"
            | "te"
            | "trailer"
    )
}

fn is_hop_by_hop_response(name: &str, preserve_ws_upgrade: bool) -> bool {
    if preserve_ws_upgrade
        && (name.eq_ignore_ascii_case("connection") || name.eq_ignore_ascii_case("upgrade"))
    {
        return false;
    }
    matches!(
        name.to_ascii_lowercase().as_str(),
        "connection"
            | "keep-alive"
            | "transfer-encoding"
            | "upgrade"
            | "content-length"
            | "te"
            | "trailer"
    )
}

fn parse_sse_block(block: &str, seq: &mut u64) -> Option<SseEventRecord> {
    let mut event_name: Option<String> = None;
    let mut id: Option<String> = None;
    let mut data_lines = Vec::new();
    for line in block.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() || trimmed.starts_with(':') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("event:") {
            event_name = Some(rest.trim().to_owned());
        } else if let Some(rest) = trimmed.strip_prefix("id:") {
            id = Some(rest.trim().to_owned());
        } else if let Some(rest) = trimmed.strip_prefix("data:") {
            data_lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_owned());
        }
    }
    if data_lines.is_empty() && event_name.is_none() {
        return None;
    }
    *seq = seq.saturating_add(1);
    Some(SseEventRecord {
        seq: *seq,
        event: event_name,
        id,
        data: data_lines.join("\n"),
        timestamp_unix_ms: now_unix_ms(),
    })
}

struct RxStream {
    rx: mpsc::Receiver<Result<Frame<Bytes>, std::io::Error>>,
}

impl futures_util::Stream for RxStream {
    type Item = Result<Frame<Bytes>, std::io::Error>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx)
    }
}

fn tokio_stream_from_rx(rx: mpsc::Receiver<Result<Frame<Bytes>, std::io::Error>>) -> RxStream {
    RxStream { rx }
}

/// Forwards an HTTP/1.1 WebSocket Upgrade over plain HTTP or HTTPS (including self-signed local
/// `.test` certs), preserving Host/X-Forwarded-* rewrites, Set-Cookie normalization, and frame capture.
async fn forward_ws_request(
    mut req: Request<Incoming>,
    stream_header: &StreamHeader,
    table: &TunnelRouteTable,
    inspector: Option<Inspector>,
) -> Response<RespBody> {
    let downstream_upgrade = hyper::upgrade::on(&mut req);
    let (parts, _body) = req.into_parts();

    let method = parts.method.as_str().to_owned();
    let path_and_query = parts
        .uri
        .path_and_query()
        .map_or_else(|| "/".to_owned(), |pq| pq.as_str().to_owned());
    let req_headers: Vec<(String, String)> = parts
        .headers
        .iter()
        .map(|(k, v)| {
            (
                k.as_str().to_owned(),
                v.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let incoming_host = stream_header
        .host
        .clone()
        .or_else(|| find_header(&req_headers, "host").map(str::to_owned));

    let safe_ws_path = match sanitize_origin_path(&path_and_query) {
        Ok(p) => p,
        Err(msg) => return simple_response(StatusCode::BAD_REQUEST, msg),
    };
    let target = table.resolve_for_path(&safe_ws_path);
    let url = format!("{}{}", target.base_url(), safe_ws_path);
    let Ok(req_method) = Method::from_bytes(method.as_bytes()) else {
        return simple_response(StatusCode::BAD_REQUEST, "invalid HTTP method");
    };

    let intercept_ws = inspector
        .as_ref()
        .is_some_and(|i| i.breakpoints().has_active_ws_rules());

    let upstream_ws_headers: Vec<(String, String)> = if intercept_ws {
        req_headers
            .iter()
            .filter(|(k, _)| !k.eq_ignore_ascii_case("sec-websocket-extensions"))
            .cloned()
            .collect()
    } else {
        req_headers.clone()
    };

    let mut proxy_rewrites: Vec<ProxyRewriteRecord> = Vec::new();
    let public_proto = resolve_public_proto(stream_header, &req_headers);
    let effective_host = target.effective_host_header(incoming_host.as_deref());
    let upstream_req = apply_upstream_headers(
        local_ws_http_client().request(req_method, &url),
        &target,
        stream_header,
        incoming_host.as_deref(),
        &effective_host,
        public_proto,
        &upstream_ws_headers,
        true,
        &mut proxy_rewrites,
    );

    let upstream_resp = match upstream_req.send().await {
        Ok(r) => r,
        Err(err) => {
            debug!(url = %url, error = %err, "local websocket upstream connection failed");
            return simple_response(
                StatusCode::BAD_GATEWAY,
                &format!(
                    "failed connecting to local websocket target {}: {err}",
                    target.base_url()
                ),
            );
        }
    };

    let status = upstream_resp.status();
    let mut resp_headers: Vec<(String, String)> = upstream_resp
        .headers()
        .iter()
        .filter(|(k, _)| !is_hop_by_hop_response(k.as_str(), true))
        .map(|(k, v)| {
            (
                k.as_str().to_owned(),
                v.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    for (k, v) in &target.response_headers {
        resp_headers.push((k.clone(), v.clone()));
    }
    rewrite_response_headers(
        &mut resp_headers,
        &target,
        &effective_host,
        incoming_host.as_deref(),
        public_proto,
        &mut proxy_rewrites,
    );

    if status != StatusCode::SWITCHING_PROTOCOLS {
        let body = upstream_resp.bytes().await.unwrap_or_default();
        let mut resp =
            build_response_headers(status, &resp_headers, target.prevent_cors, &req_headers);
        *resp.body_mut() = full_body(body);
        return resp;
    }

    let resp = build_response_headers(status, &resp_headers, target.prevent_cors, &req_headers);
    let stream_header_clone = stream_header.clone();
    let scope_key = table.scope_key.clone();
    let ws_meta = WsCaptureMeta {
        path: path_and_query,
        host: incoming_host,
        request_headers: req_headers,
        response_headers: resp_headers,
        proxy_rewrites,
    };

    tokio::spawn(async move {
        let (down_res, up_res) = tokio::join!(downstream_upgrade, upstream_resp.upgrade());
        let (Ok(down_io), Ok(up_io)) = (down_res, up_res) else {
            return;
        };
        let mut down = TokioIo::new(down_io);
        let mut up = up_io;
        if let Some(insp) = inspector {
            proxy_upgraded_ws_with_tap(
                down,
                up,
                stream_header_clone,
                scope_key,
                insp,
                ws_meta,
                intercept_ws,
            )
            .await;
        } else {
            let _ = tokio::io::copy_bidirectional(&mut down, &mut up).await;
        }
    });

    resp
}

struct WsCaptureMeta {
    path: String,
    host: Option<String>,
    request_headers: Vec<(String, String)>,
    response_headers: Vec<(String, String)>,
    proxy_rewrites: Vec<ProxyRewriteRecord>,
}

/// Proxies a WebSocket (`101`) upgraded stream while recording an inspector entry and
/// optionally intercepting RFC 6455 messages via WebSocket breakpoints.
async fn proxy_upgraded_ws_with_tap<D, U>(
    edge_stream: D,
    local_stream: U,
    header: StreamHeader,
    scope_key: String,
    inspector: Inspector,
    meta: WsCaptureMeta,
    intercept_ws: bool,
) where
    D: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    U: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let entry_id = Uuid::new_v4();
    let started = Instant::now();
    inspector.record(CapturedExchange {
        id: entry_id,
        trace_id: Some(header.trace_id),
        route_id: header.route_id.clone(),
        scope_key: scope_key.clone(),
        kind: TrafficKind::WebSocket,
        client_ip: header.client_ip.clone(),
        timestamp_unix_ms: now_unix_ms(),
        duration_ms: 0,
        method: "WS".to_owned(),
        path: meta.path.clone(),
        host: meta.host.clone(),
        request_headers: meta.request_headers.clone(),
        request_body: Vec::new(),
        status: 101,
        response_headers: meta.response_headers.clone(),
        response_body: Vec::new(),
        decoded_webhook: None,
        mocked: false,
        intercepted: false,
        breakpoint_rule: None,
        ws_frames: Vec::new(),
        sse_events: Vec::new(),
        proxy_rewrites: meta.proxy_rewrites.clone(),
    });

    if intercept_ws {
        proxy_upgraded_ws_with_breakpoints(
            edge_stream,
            local_stream,
            entry_id,
            header,
            scope_key,
            inspector.clone(),
            meta,
        )
        .await;
        let dur = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        inspector.update_entry(entry_id, |e| e.duration_ms = dur);
        return;
    }

    let (mut edge_read, mut edge_write) = tokio::io::split(edge_stream);
    let (mut local_read, mut local_write) = tokio::io::split(local_stream);
    let seq = Arc::new(std::sync::atomic::AtomicU64::new(0));

    let ws_cancel = tokio_util::sync::CancellationToken::new();

    let insp_c2s = inspector.clone();
    let seq_c2s = Arc::clone(&seq);
    let cancel_c2s = ws_cancel.clone();
    let c2s = async move {
        let mut buf = [0u8; 8192];
        loop {
            tokio::select! {
                () = cancel_c2s.cancelled() => {
                    let _ = local_write.shutdown().await;
                    break;
                }
                res = edge_read.read(&mut buf) => {
                    match res {
                        Ok(0) => {
                            let _ = local_write.shutdown().await;
                            cancel_c2s.cancel();
                            break;
                        }
                        Ok(n) => {
                            if local_write.write_all(&buf[..n]).await.is_err() {
                                cancel_c2s.cancel();
                                break;
                            }
                            if let Some(frame) =
                                decode_ws_frame_preview(&buf[..n], WsDirection::ClientToServer, &seq_c2s)
                            {
                                insp_c2s.push_ws_frame(entry_id, frame);
                            }
                        }
                        Err(_) => {
                            cancel_c2s.cancel();
                            break;
                        }
                    }
                }
            }
        }
    };

    let insp_s2c = inspector.clone();
    let seq_s2c = Arc::clone(&seq);
    let cancel_s2c = ws_cancel.clone();
    let s2c = async move {
        let mut buf = [0u8; 8192];
        loop {
            tokio::select! {
                () = cancel_s2c.cancelled() => {
                    let _ = edge_write.shutdown().await;
                    break;
                }
                res = local_read.read(&mut buf) => {
                    match res {
                        Ok(0) => {
                            let _ = edge_write.shutdown().await;
                            cancel_s2c.cancel();
                            break;
                        }
                        Ok(n) => {
                            if edge_write.write_all(&buf[..n]).await.is_err() {
                                cancel_s2c.cancel();
                                break;
                            }
                            if let Some(frame) =
                                decode_ws_frame_preview(&buf[..n], WsDirection::ServerToClient, &seq_s2c)
                            {
                                insp_s2c.push_ws_frame(entry_id, frame);
                            }
                        }
                        Err(_) => {
                            cancel_s2c.cancel();
                            break;
                        }
                    }
                }
            }
        }
    };

    let _ = tokio::join!(c2s, s2c);
    let dur = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    inspector.update_entry(entry_id, |e| e.duration_ms = dur);
}

/// RFC 6455 WebSocket proxy with bidirectional message breakpoint interception and
/// non-blocking Ping/Pong control frame keepalive while data frames are paused.
async fn proxy_upgraded_ws_with_breakpoints<D, U>(
    edge_stream: D,
    local_stream: U,
    entry_id: Uuid,
    header: StreamHeader,
    scope_key: String,
    inspector: Inspector,
    meta: WsCaptureMeta,
) where
    D: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    U: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let edge_ws = WebSocketStream::from_raw_socket(edge_stream, WsRole::Server, None).await;
    let local_ws = WebSocketStream::from_raw_socket(local_stream, WsRole::Client, None).await;

    let (edge_sink, mut edge_read) = edge_ws.split();
    let (local_sink, mut local_read) = local_ws.split();
    let edge_sink = Arc::new(AsyncMutex::new(edge_sink));
    let local_sink = Arc::new(AsyncMutex::new(local_sink));
    let seq = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let meta = Arc::new(meta);
    let route_id = Arc::new(header.route_id);
    let scope_key = Arc::new(scope_key);

    // Per-direction sequential queues for data frames so Ping/Pong on the reader loop
    // never stall while a data frame is paused at a breakpoint.
    let (c2s_tx, mut c2s_rx) = mpsc::channel::<WsMessage>(64);
    let (s2c_tx, mut s2c_rx) = mpsc::channel::<WsMessage>(64);
    let ws_cancel = tokio_util::sync::CancellationToken::new();

    let edge_sink_pong = Arc::clone(&edge_sink);
    let cancel_c2s_r = ws_cancel.clone();
    let c2s_reader = async move {
        loop {
            let msg = tokio::select! {
                () = cancel_c2s_r.cancelled() => break,
                next = edge_read.next() => match next {
                    Some(Ok(m)) => m,
                    _ => break,
                }
            };
            match msg {
                WsMessage::Ping(payload) => {
                    let _ = edge_sink_pong
                        .lock()
                        .await
                        .send(WsMessage::Pong(payload))
                        .await;
                }
                WsMessage::Pong(_) => {}
                WsMessage::Close(frame) => {
                    let _ = c2s_tx.send(WsMessage::Close(frame)).await;
                    return;
                }
                other => {
                    let send_res = tokio::select! {
                        () = cancel_c2s_r.cancelled() => Err(()),
                        res = c2s_tx.send(other) => res.map_err(|_| ()),
                    };
                    if send_res.is_err() {
                        break;
                    }
                }
            }
        }
        cancel_c2s_r.cancel();
    };

    let local_sink_pong = Arc::clone(&local_sink);
    let cancel_s2c_r = ws_cancel.clone();
    let s2c_reader = async move {
        loop {
            let msg = tokio::select! {
                () = cancel_s2c_r.cancelled() => break,
                next = local_read.next() => match next {
                    Some(Ok(m)) => m,
                    _ => break,
                }
            };
            match msg {
                WsMessage::Ping(payload) => {
                    let _ = local_sink_pong
                        .lock()
                        .await
                        .send(WsMessage::Pong(payload))
                        .await;
                }
                WsMessage::Pong(_) => {}
                WsMessage::Close(frame) => {
                    let _ = s2c_tx.send(WsMessage::Close(frame)).await;
                    return;
                }
                other => {
                    let send_res = tokio::select! {
                        () = cancel_s2c_r.cancelled() => Err(()),
                        res = s2c_tx.send(other) => res.map_err(|_| ()),
                    };
                    if send_res.is_err() {
                        break;
                    }
                }
            }
        }
        cancel_s2c_r.cancel();
    };

    let c2s_worker = {
        let sink = Arc::clone(&local_sink);
        let peer_sink = Arc::clone(&edge_sink);
        let insp = inspector.clone();
        let seq = Arc::clone(&seq);
        let meta = Arc::clone(&meta);
        let route_id = Arc::clone(&route_id);
        let scope_key = Arc::clone(&scope_key);
        let cancel_w = ws_cancel.clone();
        async move {
            loop {
                let msg = tokio::select! {
                    () = cancel_w.cancelled() => break,
                    m = c2s_rx.recv() => match m {
                        Some(m) => m,
                        None => break,
                    }
                };
                if !handle_ws_breakpoint_message(
                    msg,
                    WsDirection::ClientToServer,
                    entry_id,
                    &scope_key,
                    &route_id,
                    &meta,
                    &insp,
                    &seq,
                    &sink,
                    &peer_sink,
                )
                .await
                {
                    cancel_w.cancel();
                    break;
                }
            }
        }
    };

    let s2c_worker = {
        let sink = Arc::clone(&edge_sink);
        let peer_sink = Arc::clone(&local_sink);
        let insp = inspector.clone();
        let seq = Arc::clone(&seq);
        let meta = Arc::clone(&meta);
        let route_id = Arc::clone(&route_id);
        let scope_key = Arc::clone(&scope_key);
        let cancel_w = ws_cancel.clone();
        async move {
            loop {
                let msg = tokio::select! {
                    () = cancel_w.cancelled() => break,
                    m = s2c_rx.recv() => match m {
                        Some(m) => m,
                        None => break,
                    }
                };
                if !handle_ws_breakpoint_message(
                    msg,
                    WsDirection::ServerToClient,
                    entry_id,
                    &scope_key,
                    &route_id,
                    &meta,
                    &insp,
                    &seq,
                    &sink,
                    &peer_sink,
                )
                .await
                {
                    cancel_w.cancel();
                    break;
                }
            }
        }
    };

    let _ = tokio::join!(c2s_reader, s2c_reader, c2s_worker, s2c_worker);
}

#[allow(clippy::too_many_arguments)]
async fn handle_ws_breakpoint_message<S1, S2>(
    msg: WsMessage,
    direction: WsDirection,
    entry_id: Uuid,
    scope_key: &str,
    route_id: &str,
    meta: &WsCaptureMeta,
    inspector: &Inspector,
    seq: &Arc<std::sync::atomic::AtomicU64>,
    dest_sink: &Arc<AsyncMutex<S1>>,
    peer_sink: &Arc<AsyncMutex<S2>>,
) -> bool
where
    S1: futures_util::Sink<WsMessage> + Unpin,
    S2: futures_util::Sink<WsMessage> + Unpin,
{
    if let WsMessage::Close(frame) = msg {
        let _ = dest_sink.lock().await.send(WsMessage::Close(frame)).await;
        return false;
    }

    let (is_binary, mut payload) = match msg {
        WsMessage::Text(t) => (false, t.as_bytes().to_vec()),
        WsMessage::Binary(b) => (true, b.to_vec()),
        other => {
            return dest_sink.lock().await.send(other).await.is_ok();
        }
    };

    let frame_seq = seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let mut final_binary = is_binary;

    if let Some(bp_rule) = inspector.breakpoints().find_ws_match(&WsMatchCtx {
        scope_key,
        host: meta.host.as_deref(),
        path_and_query: &meta.path,
        request_headers: &meta.request_headers,
        direction,
        payload: &payload,
    }) {
        let hit = inspector.breakpoints().record_hit(&bp_rule.id);
        if hit.hit_count > 0 {
            inspector.emit_rules_changed();
        }
        let now_ms = now_unix_ms();
        let timeout = bp_rule.effective_timeout();
        let timeout_ms = i64::try_from(timeout.as_millis()).unwrap_or(300_000);
        let (inline_body, body_size_bytes, body_truncated, body_is_binary) = if is_binary {
            (Vec::new(), payload.len(), !payload.is_empty(), true)
        } else {
            prepare_inline_body(&payload, &[])
        };
        let snapshot = PausedRequest {
            id: format!("pause_{}", Uuid::new_v4().simple()),
            rule_id: bp_rule.id.clone(),
            rule_name: bp_rule.name.clone(),
            phase: BreakpointPhase::WebSocket,
            scope_key: scope_key.to_owned(),
            route_id: route_id.to_owned(),
            host: meta.host.clone(),
            tunnel_name: meta.host.clone(),
            method: "WS".to_owned(),
            path: meta.path.clone(),
            headers: meta.request_headers.clone(),
            body: inline_body,
            body_size_bytes,
            body_truncated,
            body_is_binary,
            paused_at_unix_ms: now_ms,
            expires_at_unix_ms: now_ms.saturating_add(timeout_ms),
            response_status: None,
            response_headers: Vec::new(),
            response_body: Vec::new(),
            response_body_size_bytes: 0,
            response_body_truncated: false,
            response_body_is_binary: false,
            response_decoded_from: None,
            ws_direction: Some(direction),
            ws_opcode: Some(if is_binary { "binary" } else { "text" }.to_owned()),
            ws_seq: Some(frame_seq),
            ws_entry_id: Some(entry_id),
        };
        let (paused, rx) = inspector.breakpoints().register_pause_item(snapshot);
        let pause_id = paused.id.clone();
        inspector.emit_breakpoint_hit(paused);

        let insp_cleanup = inspector.clone();
        let resolution = inspector
            .breakpoints()
            .wait_for_resolution_with_cleanup(
                &pause_id,
                BreakpointPhase::WebSocket,
                rx,
                timeout,
                bp_rule.timeout_action,
                move |pid| insp_cleanup.emit_breakpoint_resolved(pid),
            )
            .await;
        inspector.emit_breakpoint_resolved(pause_id);

        match resolution {
            BreakpointResolution::ContinueWsFrame {
                payload: new_payload,
                is_binary: new_bin,
                delay_ms,
            } => {
                if let Some(ms) = delay_ms
                    && ms > 0
                {
                    tokio::time::sleep(Duration::from_millis(ms.min(60_000))).await;
                }
                let mut mutated = false;
                if let Some(b) = new_bin {
                    if b != final_binary {
                        mutated = true;
                    }
                    final_binary = b;
                }
                if let Some(p) = new_payload {
                    mutated = true;
                    payload = p;
                }
                if mutated || delay_ms.is_some_and(|ms| ms > 0) {
                    let rule_name = bp_rule.name.clone();
                    inspector.update_entry(entry_id, move |e| {
                        e.intercepted = true;
                        e.breakpoint_rule = Some(rule_name);
                    });
                }
            }
            BreakpointResolution::DropWsFrame => {
                let rule_name = bp_rule.name.clone();
                inspector.update_entry(entry_id, move |e| {
                    e.intercepted = true;
                    e.breakpoint_rule = Some(rule_name);
                });
                return true;
            }
            BreakpointResolution::Abort { .. } => {
                let _ = dest_sink.lock().await.send(WsMessage::Close(None)).await;
                let _ = peer_sink.lock().await.send(WsMessage::Close(None)).await;
                return false;
            }
            _ => {}
        }
    }

    let size_bytes = payload.len();
    let (opcode, preview, out_msg) = if final_binary {
        (
            "binary".to_owned(),
            format!("<binary {size_bytes} bytes>"),
            WsMessage::Binary(payload.into()),
        )
    } else {
        let text = String::from_utf8_lossy(&payload).into_owned();
        let preview = if text.len() > 512 {
            format!("{}…", &text[..text.floor_char_boundary(512)])
        } else {
            text.clone()
        };
        ("text".to_owned(), preview, WsMessage::Text(text.into()))
    };

    inspector.push_ws_frame(
        entry_id,
        WsFrameRecord {
            seq: frame_seq,
            direction,
            opcode,
            payload_preview: preview,
            size_bytes,
            timestamp_unix_ms: now_unix_ms(),
        },
    );

    dest_sink.lock().await.send(out_msg).await.is_ok()
}

fn decode_ws_frame_preview(
    bytes: &[u8],
    direction: WsDirection,
    seq_counter: &std::sync::atomic::AtomicU64,
) -> Option<WsFrameRecord> {
    if bytes.len() < 2 {
        return None;
    }
    let opcode = match bytes[0] & 0x0f {
        0x1 => "text",
        0x2 => "binary",
        0x8 => "close",
        0x9 => "ping",
        0xA => "pong",
        _ => "continuation",
    };
    let masked = (bytes[1] & 0x80) != 0;
    let mut len = usize::from(bytes[1] & 0x7f);
    let mut offset = 2usize;
    if len == 126 {
        if bytes.len() < 4 {
            return None;
        }
        len = usize::from(u16::from_be_bytes([bytes[2], bytes[3]]));
        offset = 4;
    } else if len == 127 {
        if bytes.len() < 10 {
            return None;
        }
        len = usize::try_from(u64::from_be_bytes(bytes[2..10].try_into().ok()?)).unwrap_or(0);
        offset = 10;
    }
    let mask_key = if masked {
        if bytes.len() < offset + 4 {
            return None;
        }
        let k = [
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ];
        offset += 4;
        Some(k)
    } else {
        None
    };

    let avail = bytes.len().saturating_sub(offset).min(len).min(1024);
    let mut payload = bytes[offset..offset + avail].to_vec();
    if let Some(k) = mask_key {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= k[i % 4];
        }
    }

    let preview = if opcode == "text" {
        String::from_utf8_lossy(&payload).into_owned()
    } else {
        format!("<{opcode} {len} bytes>")
    };

    let seq = seq_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    Some(WsFrameRecord {
        seq,
        direction,
        opcode: opcode.to_owned(),
        payload_preview: preview,
        size_bytes: len,
        timestamp_unix_ms: now_unix_ms(),
    })
}

/// Convenience helper for converting a `SocketAddr` into a single-entry [`TunnelRoutingMap`].
#[must_use]
pub fn single_socket_routing(route_id: &str, target: SocketAddr) -> TunnelRoutingMap {
    let mut map = HashMap::new();
    if let Ok(lt) = LocalTarget::parse(&target.to_string(), false) {
        map.insert(
            route_id.to_owned(),
            TunnelRouteTable::single(route_id, Arc::new(lt)),
        );
    }
    map
}
