//! Axum router assembly, trusted-proxy `ClientIp` middleware, host-aware tunnel dispatch,
//! and embedded React SPA serving via `rust-embed`.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::header::{CONTENT_TYPE, HOST};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use rust_embed::RustEmbed;
use telpora_edge::{ClientIp, DefaultFallback, Memory, Proxy};
use telpora_protocol::CONNECT_PATH;
use tower::ServiceExt;

use crate::api::{self, ApiState};
use crate::bridge::Bridge;
use crate::config::TlsMode;
use crate::tls::resolve_client_ip;

#[derive(RustEmbed)]
#[folder = "web/dist"]
#[allow_missing = true]
struct WebAssets;

const PLACEHOLDER_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>Telpora Personal Server</title>
</head>
<body style="font-family: system-ui, sans-serif; background: #101010; color: #f9f9f9; padding: 2rem;">
  <h1 style="color: #c4e58a;">Telpora Personal Server</h1>
  <p>The server API is running. Build <code>apps/server/web</code> to embed the full web dashboard.</p>
</body>
</html>
"#;

/// Composes the full `telpora-server` Axum router combining:
/// - `/_telpora/connect` WSS+Yamux control endpoint (`telpora_edge::Proxy`)
/// - `/api/v1/*` CLI & discovery API
/// - `/internal/tls` reverse-proxy On-Demand TLS permission check
/// - `/panel/api/*` single-owner dashboard JSON API
/// - `/panel` & `/panel/*` embedded SPA assets (`rust-embed`)
/// - Host-aware visitor tunnel forwarding (`telpora_edge::Proxy`)
pub fn build_router(state: ApiState, proxy: Proxy<Memory, Bridge, DefaultFallback>) -> Router {
    let proxy_router = proxy.clone().into_router();

    let server_api = Router::new()
        // Lightweight unauthenticated liveness/readiness probe
        .route("/healthz", get(api::healthz))
        // Public & CLI discovery
        .route("/api/v1/capabilities", get(api::capabilities))
        .route("/api/v1/whoami", get(api::whoami))
        .route("/api/v1/auth/device/code", post(api::device_code))
        .route("/api/v1/auth/device/poll", post(api::device_poll))
        // OAuth 2.1 + PKCE loopback auth for Desktop & CLI
        .route("/oauth/authorize", get(api::oauth_authorize_redirect))
        .route("/oauth/token", post(api::oauth_token))
        .route("/oauth/revoke", post(api::oauth_revoke))
        // Internal Caddy/reverse-proxy TLS check
        .route("/internal/tls", get(api::internal_tls))
        // Panel auth & status
        .route("/panel/api/status", get(api::panel_status))
        .route("/panel/api/setup", post(api::panel_setup))
        .route("/panel/api/login", post(api::panel_login))
        .route("/panel/api/logout", post(api::panel_logout))
        .route("/panel/api/me", get(api::panel_me))
        // Live tunnels
        .route("/panel/api/tunnels", get(api::list_tunnels))
        .route("/panel/api/tunnels/{id}", delete(api::disconnect_tunnel))
        // Reserved subdomains
        .route(
            "/panel/api/subdomains",
            get(api::list_subdomains).post(api::create_subdomain),
        )
        .route(
            "/panel/api/subdomains/{id}",
            put(api::update_subdomain).delete(api::delete_subdomain),
        )
        // Custom domains
        .route(
            "/panel/api/domains",
            get(api::list_domains).post(api::create_domain),
        )
        .route(
            "/panel/api/domains/{id}",
            put(api::update_domain).delete(api::delete_domain),
        )
        .route("/panel/api/domains/{id}/verify", post(api::verify_domain))
        // Static TCP ports
        .route(
            "/panel/api/tcp",
            get(api::list_tcp_ports).post(api::create_tcp_port),
        )
        .route(
            "/panel/api/tcp/{id}",
            put(api::update_tcp_port).delete(api::delete_tcp_port),
        )
        // Unified policies view
        .route("/panel/api/policies", get(api::list_policies))
        .route("/panel/api/policies/{kind}/{id}", put(api::update_policy))
        // Scoped API tokens
        .route(
            "/panel/api/tokens",
            get(api::list_tokens).post(api::create_token),
        )
        .route("/panel/api/tokens/{id}", delete(api::revoke_token))
        // Device code & OAuth PKCE approval
        .route("/panel/api/device", get(api::list_device_codes))
        .route("/panel/api/device/approve", post(api::approve_device))
        .route("/panel/api/device/deny", post(api::deny_device))
        .route("/panel/api/oauth/approve", post(api::approve_oauth))
        // Settings
        .route(
            "/panel/api/settings",
            get(api::get_settings).put(api::update_settings),
        )
        // Embedded SPA
        .route("/panel", get(serve_spa_index))
        .route("/panel/", get(serve_spa_index))
        .route("/panel/{*path}", get(serve_spa_asset))
        .with_state(state.clone())
        .layer(middleware::from_fn(panel_security_middleware))
        .fallback_service(proxy.clone());

    let dispatch_state = DispatchState {
        api_state: state.clone(),
        proxy,
        proxy_router,
        server_api,
    };

    Router::new()
        .fallback(dispatch_request)
        .with_state(dispatch_state)
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state.config),
            client_ip_middleware,
        ))
}

#[derive(Clone)]
struct DispatchState {
    api_state: ApiState,
    proxy: Proxy<Memory, Bridge, DefaultFallback>,
    proxy_router: Router,
    server_api: Router,
}

/// Dispatches `/_telpora/connect` to the edge WS handler, routes active tunnel hosts directly
/// to [`Proxy::handle_request`] (so tunneled apps with `/api/v1/*` or `/panel/*` work cleanly),
/// and serves server API + embedded SPA for all other requests.
async fn dispatch_request(State(state): State<DispatchState>, req: Request<Body>) -> Response {
    let path = req.uri().path();
    if path == CONNECT_PATH {
        return state
            .proxy_router
            .oneshot(req)
            .await
            .unwrap_or_else(|e| match e {});
    }

    if path != "/internal/tls"
        && let Some(host) = extract_request_host(&req)
        && state.api_state.pool.resolve_http(&host).await.is_some()
    {
        return state.proxy.handle_request(req).await;
    }

    state
        .server_api
        .oneshot(req)
        .await
        .unwrap_or_else(|e| match e {})
}

/// Inserts [`ClientIp`] request extension using `X-Forwarded-For` ONLY when running in
/// `tls_mode = "proxy"` and the peer IP matches `config.proxy_cidrs`.
async fn client_ip_middleware(
    State(config): State<Arc<crate::config::Config>>,
    mut req: Request<Body>,
    next: Next,
) -> Response {
    if let Some(ConnectInfo(peer)) = req.extensions().get::<ConnectInfo<SocketAddr>>().copied() {
        let effective = if config.tls_mode == TlsMode::Proxy {
            resolve_client_ip(peer.ip(), req.headers(), &config.proxy_cidrs)
        } else {
            peer.ip()
        };
        req.extensions_mut().insert(ClientIp(effective));
    }
    next.run(req).await
}

/// Enforces CSRF (`Origin` / `Sec-Fetch-Site`) protection on state-changing `/panel/api/*`
/// requests and adds clickjacking protection (`X-Frame-Options: DENY`) on `/panel*` responses.
async fn panel_security_middleware(req: Request<Body>, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let is_panel_api = path.starts_with("/panel/api/");
    let is_panel_ui = path == "/panel" || path.starts_with("/panel/");

    if is_panel_api
        && matches!(
            *req.method(),
            axum::http::Method::POST
                | axum::http::Method::PUT
                | axum::http::Method::PATCH
                | axum::http::Method::DELETE
        )
    {
        if let Some(fetch_site) = req
            .headers()
            .get("sec-fetch-site")
            .and_then(|v| v.to_str().ok())
            && fetch_site.eq_ignore_ascii_case("cross-site")
        {
            return (StatusCode::FORBIDDEN, "cross-site panel request rejected").into_response();
        }
        if let Some(origin) = req
            .headers()
            .get(axum::http::header::ORIGIN)
            .and_then(|v| v.to_str().ok())
        {
            let expected_host = extract_request_host(&req).unwrap_or_default();
            let origin_host = origin
                .trim()
                .parse::<axum::http::Uri>()
                .ok()
                .and_then(|u| u.host().map(str::to_ascii_lowercase))
                .map(|h| h.trim_matches(|c| c == '[' || c == ']').to_owned())
                .unwrap_or_default();
            if expected_host.is_empty() || origin_host != expected_host {
                return (StatusCode::FORBIDDEN, "cross-origin panel request rejected")
                    .into_response();
            }
        }
    }

    let mut resp = next.run(req).await;
    if is_panel_api || is_panel_ui {
        resp.headers_mut()
            .insert("x-frame-options", HeaderValue::from_static("DENY"));
        resp.headers_mut().insert(
            "x-content-type-options",
            HeaderValue::from_static("nosniff"),
        );
    }
    resp
}

fn extract_request_host(req: &Request<Body>) -> Option<String> {
    let raw = req
        .headers()
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| req.uri().host())?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_port = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or(trimmed)
    } else {
        trimmed.split(':').next().unwrap_or(trimmed)
    };
    Some(without_port.to_ascii_lowercase())
}

async fn serve_spa_index() -> Response {
    serve_embedded_or_index("index.html")
}

async fn serve_spa_asset(Path(path): Path<String>) -> Response {
    let clean = path.trim_start_matches('/');
    serve_embedded_or_index(clean)
}

fn serve_embedded_or_index(path: &str) -> Response {
    if let Some(file) = WebAssets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        let mut resp = (StatusCode::OK, file.data.into_owned()).into_response();
        if let Ok(ct) = HeaderValue::from_str(mime.as_ref()) {
            resp.headers_mut().insert(CONTENT_TYPE, ct);
        }
        return resp;
    }

    if let Some(index) = WebAssets::get("index.html") {
        let mut resp = (StatusCode::OK, index.data.into_owned()).into_response();
        resp.headers_mut().insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        return resp;
    }

    Html(PLACEHOLDER_HTML).into_response()
}
