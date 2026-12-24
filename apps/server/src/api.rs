//! HTTP API handlers for CLI discovery (`/api/v1/*`), Caddy/internal TLS (`/internal/tls`),
//! and the embedded personal web panel (`/panel/api/*`).

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::header::{AUTHORIZATION, COOKIE, LOCATION, SET_COOKIE};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use telpora_edge::{Client, Memory, Pool};
use telpora_protocol::{
    AuthMethod, Capabilities, Edition, Policy, TokenPrefix, VERSION, Whoami, extract_bearer,
    reject_query_token,
};
use uuid::Uuid;

use crate::Error;
use crate::auth::{Auth, DEVICE_CODE_TTL_SECS, DEVICE_POLL_INTERVAL_SECS, SESSION_TTL_SECS};
use crate::bridge::Bridge;
use crate::config::{Config, TlsMode};
use crate::storage::{
    DeviceCodeRecord, DevicePollResult, DomainRecord, Storage, SubdomainRecord, TcpPortRecord,
    TokenRecord,
};
use crate::tls::is_internal_tls_authorized;

/// Short-lived (60s) single-use PKCE authorization code stored strictly in memory.
#[derive(Debug, Clone)]
pub struct PendingOauthCode {
    pub client_id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub device_name: Option<String>,
    pub scopes: Vec<String>,
    pub expires_at: Instant,
}

/// Shared application state injected into Axum handlers.
#[derive(Clone)]
pub struct ApiState {
    pub config: Arc<Config>,
    pub storage: Storage,
    pub auth: Auth,
    pub bridge: Arc<Bridge>,
    pub pool: Pool<Memory>,
    pub pending_oauth_codes: Arc<Mutex<HashMap<String, PendingOauthCode>>>,
}

impl ApiState {
    /// Builds canonical personal-server capabilities feature map.
    #[must_use]
    pub fn features_map() -> BTreeMap<String, bool> {
        let mut features = BTreeMap::new();
        features.insert("multi_region".into(), false);
        features.insert("workspaces".into(), false);
        features.insert("billing".into(), false);
        features.insert("inbox".into(), false);
        features.insert("fanout".into(), false);
        features.insert("previews".into(), false);
        features.insert("traces".into(), false);
        features.insert("mcp".into(), false);
        features.insert("ssh".into(), false);
        features.insert("custom_domains".into(), true);
        features.insert("tcp".into(), true);
        features
    }

    /// Returns `true` when session cookies should carry the `Secure` attribute.
    #[must_use]
    pub fn secure_cookies_for(&self, headers: &HeaderMap) -> bool {
        if self.config.tls_mode != TlsMode::Proxy {
            return true;
        }
        headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("https"))
    }

    fn extract_session_from_headers(headers: &HeaderMap) -> Option<&str> {
        for val in headers.get_all(COOKIE) {
            if let Ok(cookie_header) = val.to_str()
                && let Some(raw) = Auth::extract_session_cookie(cookie_header)
            {
                return Some(raw);
            }
        }
        None
    }

    async fn require_session(&self, headers: &HeaderMap) -> Result<(), Error> {
        let raw = Self::extract_session_from_headers(headers)
            .ok_or_else(|| Error::Unauthorized("missing session cookie".into()))?;
        let valid = self.storage.verify_session(raw, &self.auth).await?;
        if !valid {
            return Err(Error::Unauthorized("invalid or expired session".into()));
        }
        Ok(())
    }
}

// =============================================================================
// Public & CLI Discovery API (`/api/v1/*`)
// =============================================================================

const BUILD_VERSION: &str = match option_env!("TELPORA_BUILD_VERSION") {
    Some(v) if !v.is_empty() => v,
    _ => env!("CARGO_PKG_VERSION"),
};

pub async fn healthz() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "version": BUILD_VERSION,
    }))
}

pub async fn capabilities() -> Json<Capabilities> {
    Json(Capabilities {
        edition: Edition::Server,
        protocol_version: VERSION,
        minimum_client_version: env!("CARGO_PKG_VERSION").into(),
        recommended_client_version: BUILD_VERSION.into(),
        auth_methods: vec![AuthMethod::Password, AuthMethod::Oauth, AuthMethod::Device],
        features: ApiState::features_map(),
    })
}

pub async fn whoami(
    State(state): State<ApiState>,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Json<Whoami>, Error> {
    reject_query_token(uri.query())
        .map_err(|_| Error::Unauthorized("tokens are forbidden in query strings".into()))?;

    let auth_header = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| Error::Unauthorized("missing Authorization Bearer header".into()))?;

    let raw_token = extract_bearer(auth_header)
        .map_err(|_| Error::Unauthorized("invalid Authorization Bearer header".into()))?;

    let verified = state
        .storage
        .verify_api_token(raw_token, &state.auth)
        .await?
        .ok_or_else(|| Error::Unauthorized("invalid or revoked API token".into()))?;

    let owner_email = state
        .storage
        .get_owner()
        .await?
        .map_or_else(|| "owner@localhost".into(), |o| o.email);

    Ok(Json(Whoami {
        edition: Edition::Server,
        user_id: "owner".into(),
        email: owner_email,
        workspace_id: None,
        workspace_slug: None,
        plan: None,
        token_prefix: TokenPrefix::Server,
        scopes: verified.scopes,
        features: ApiState::features_map(),
        motd: None,
    }))
}

#[derive(Debug, Default, Deserialize)]
pub struct DeviceCodeRequest {
    #[serde(default)]
    pub client_name: Option<String>,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: i64,
    pub interval: u64,
}

pub async fn device_code(
    State(state): State<ApiState>,
    body: Option<Json<DeviceCodeRequest>>,
) -> Result<(StatusCode, Json<DeviceCodeResponse>), Error> {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let client_name = req
        .client_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "telpora-cli".into());
    let scopes = req
        .scopes
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| vec!["tunnel:http".into(), "tunnel:tcp".into()]);

    let (device_code, device_code_hash, user_code) = state.auth.mint_device_code();
    state
        .storage
        .create_device_code(&device_code_hash, &user_code, &client_name, &scopes)
        .await?;

    let base_domain = state.bridge.base_domain().await;
    let verification_uri = format!("https://{base_domain}/panel/device");

    Ok((
        StatusCode::OK,
        Json(DeviceCodeResponse {
            device_code,
            user_code,
            verification_uri,
            expires_in: DEVICE_CODE_TTL_SECS,
            interval: DEVICE_POLL_INTERVAL_SECS,
        }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct DevicePollRequest {
    pub device_code: String,
}

#[derive(Debug, Serialize)]
pub struct DevicePollApprovedResponse {
    pub access_token: String,
    pub token_type: &'static str,
    pub scopes: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DevicePollErrorResponse {
    pub error: &'static str,
}

pub async fn device_poll(
    State(state): State<ApiState>,
    Json(req): Json<DevicePollRequest>,
) -> Result<Response, Error> {
    match state
        .storage
        .poll_device_code(&req.device_code, &state.auth)
        .await?
    {
        DevicePollResult::Pending => Ok((
            StatusCode::BAD_REQUEST,
            Json(DevicePollErrorResponse {
                error: "authorization_pending",
            }),
        )
            .into_response()),
        DevicePollResult::Denied => Ok((
            StatusCode::BAD_REQUEST,
            Json(DevicePollErrorResponse {
                error: "access_denied",
            }),
        )
            .into_response()),
        DevicePollResult::Expired => Ok((
            StatusCode::BAD_REQUEST,
            Json(DevicePollErrorResponse {
                error: "expired_token",
            }),
        )
            .into_response()),
        DevicePollResult::Approved { token, scopes } => Ok((
            StatusCode::OK,
            Json(DevicePollApprovedResponse {
                access_token: token,
                token_type: "Bearer",
                scopes,
            }),
        )
            .into_response()),
    }
}

// =============================================================================
// Internal TLS Permission Endpoint (`GET /internal/tls?domain=<host>`)
// =============================================================================

#[derive(Debug, Deserialize)]
pub struct InternalTlsQuery {
    pub domain: Option<String>,
}

pub async fn internal_tls(
    State(state): State<ApiState>,
    extensions: Extensions,
    headers: HeaderMap,
    Query(query): Query<InternalTlsQuery>,
) -> Result<StatusCode, Error> {
    let peer_addr = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| *addr);
    if !is_internal_tls_authorized(peer_addr, &headers, state.config.internal_secret.as_deref()) {
        return Err(Error::Forbidden(
            "internal TLS endpoint requires loopback or valid X-Telpora-Internal-Secret".into(),
        ));
    }

    let Some(domain) = query.domain.filter(|d| !d.trim().is_empty()) else {
        return Ok(StatusCode::NOT_FOUND);
    };

    let allowed = state
        .bridge
        .can_issue_tls(&domain)
        .await
        .map_err(|e| Error::Internal(e.to_string()))?;

    if allowed {
        Ok(StatusCode::OK)
    } else {
        Ok(StatusCode::NOT_FOUND)
    }
}

// =============================================================================
// Panel Auth & Status (`/panel/api/*`)
// =============================================================================

#[derive(Debug, Serialize)]
pub struct PanelStatusResponse {
    pub initialized: bool,
    pub base_domain: String,
    pub tls_mode: TlsMode,
}

pub async fn panel_status(
    State(state): State<ApiState>,
) -> Result<Json<PanelStatusResponse>, Error> {
    let owner = state.storage.get_owner().await?;
    Ok(Json(PanelStatusResponse {
        initialized: owner.is_some(),
        base_domain: state.bridge.base_domain().await,
        tls_mode: state.config.tls_mode,
    }))
}

#[derive(Debug, Deserialize)]
pub struct SetupRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct OwnerResponse {
    pub email: String,
    pub created_at: i64,
}

pub async fn panel_setup(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<SetupRequest>,
) -> Result<Response, Error> {
    if state.storage.get_owner().await?.is_some() {
        return Err(Error::Conflict(
            "owner account is already initialized".into(),
        ));
    }
    let password = req.password.clone();
    let password_hash = tokio::task::spawn_blocking(move || Auth::hash_password(&password))
        .await
        .map_err(|e| Error::Internal(e.to_string()))??;
    let owner = state
        .storage
        .create_owner(&req.email, &password_hash)
        .await?;

    let (raw_session, session_hash) = state.auth.mint_session_token();
    state.storage.create_session(&session_hash).await?;

    let cookie = Auth::build_session_cookie(
        &raw_session,
        state.secure_cookies_for(&headers),
        SESSION_TTL_SECS,
    );
    let mut resp = (
        StatusCode::CREATED,
        Json(OwnerResponse {
            email: owner.email,
            created_at: owner.created_at,
        }),
    )
        .into_response();
    resp.headers_mut().insert(
        SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|e| Error::Internal(e.to_string()))?,
    );
    Ok(resp)
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

pub async fn panel_login(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Result<Response, Error> {
    let Some(owner) = state.storage.get_owner().await? else {
        return Err(Error::Unauthorized(
            "owner account is not initialized".into(),
        ));
    };

    let email_matches = owner.email.eq_ignore_ascii_case(req.email.trim());
    let password = req.password.clone();
    let stored_hash = owner.password_hash.clone();
    let password_ok =
        tokio::task::spawn_blocking(move || Auth::verify_password(&password, &stored_hash))
            .await
            .map_err(|e| Error::Internal(e.to_string()))??;
    if !email_matches || !password_ok {
        return Err(Error::Unauthorized("invalid email or password".into()));
    }

    let (raw_session, session_hash) = state.auth.mint_session_token();
    state.storage.create_session(&session_hash).await?;

    let cookie = Auth::build_session_cookie(
        &raw_session,
        state.secure_cookies_for(&headers),
        SESSION_TTL_SECS,
    );
    let mut resp = (
        StatusCode::OK,
        Json(OwnerResponse {
            email: owner.email,
            created_at: owner.created_at,
        }),
    )
        .into_response();
    resp.headers_mut().insert(
        SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|e| Error::Internal(e.to_string()))?,
    );
    Ok(resp)
}

pub async fn panel_logout(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Response, Error> {
    if let Some(raw) = ApiState::extract_session_from_headers(&headers) {
        let _ = state.storage.delete_session(raw, &state.auth).await;
    }

    let clear = Auth::clear_session_cookie(state.secure_cookies_for(&headers));
    let mut resp = StatusCode::NO_CONTENT.into_response();
    resp.headers_mut().insert(
        SET_COOKIE,
        HeaderValue::from_str(&clear).map_err(|e| Error::Internal(e.to_string()))?,
    );
    Ok(resp)
}

pub async fn panel_me(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<OwnerResponse>, Error> {
    state.require_session(&headers).await?;
    let owner = state
        .storage
        .get_owner()
        .await?
        .ok_or_else(|| Error::Unauthorized("owner account is not initialized".into()))?;
    Ok(Json(OwnerResponse {
        email: owner.email,
        created_at: owner.created_at,
    }))
}

// =============================================================================
// Live Tunnels (`/panel/api/tunnels`)
// =============================================================================

pub async fn list_tunnels(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<Vec<crate::bridge::TunnelInfo>>, Error> {
    state.require_session(&headers).await?;
    Ok(Json(state.bridge.list_tunnels(&state.pool).await))
}

pub async fn disconnect_tunnel(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(session_id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    state.require_session(&headers).await?;
    let existed = state.pool.force_disconnect(session_id).await.is_some();
    state.bridge.mark_disconnected(session_id).await;
    if existed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Error::NotFound("active tunnel session not found".into()))
    }
}

// =============================================================================
// Reserved Subdomains (`/panel/api/subdomains`)
// =============================================================================

#[derive(Debug, Deserialize)]
pub struct CreateSubdomainRequest {
    pub name: String,
    #[serde(default)]
    pub policy: Option<Policy>,
}

#[derive(Debug, Deserialize)]
pub struct UpdatePolicyRequest {
    #[serde(default)]
    pub policy: Option<Policy>,
}

pub async fn list_subdomains(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<Vec<SubdomainRecord>>, Error> {
    state.require_session(&headers).await?;
    Ok(Json(state.storage.list_subdomains().await?))
}

pub async fn create_subdomain(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<CreateSubdomainRequest>,
) -> Result<(StatusCode, Json<SubdomainRecord>), Error> {
    state.require_session(&headers).await?;
    let rec = state
        .storage
        .create_subdomain(&req.name, req.policy)
        .await?;
    Ok((StatusCode::CREATED, Json(rec)))
}

pub async fn update_subdomain(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdatePolicyRequest>,
) -> Result<Json<SubdomainRecord>, Error> {
    state.require_session(&headers).await?;
    let rec = state
        .storage
        .update_subdomain_policy(&id, req.policy)
        .await?;
    Ok(Json(rec))
}

pub async fn delete_subdomain(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    state.require_session(&headers).await?;
    if state.storage.delete_subdomain(&id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Error::NotFound("subdomain not found".into()))
    }
}

// =============================================================================
// Custom Domains (`/panel/api/domains`)
// =============================================================================

#[derive(Debug, Deserialize)]
pub struct CreateDomainRequest {
    pub host: String,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub policy: Option<Policy>,
}

pub async fn list_domains(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<Vec<DomainRecord>>, Error> {
    state.require_session(&headers).await?;
    Ok(Json(state.storage.list_domains().await?))
}

pub async fn create_domain(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<CreateDomainRequest>,
) -> Result<(StatusCode, Json<DomainRecord>), Error> {
    state.require_session(&headers).await?;
    let rec = state
        .storage
        .create_domain(&req.host, req.verified, req.policy)
        .await?;
    Ok((StatusCode::CREATED, Json(rec)))
}

pub async fn update_domain(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdatePolicyRequest>,
) -> Result<Json<DomainRecord>, Error> {
    state.require_session(&headers).await?;
    let rec = state.storage.update_domain_policy(&id, req.policy).await?;
    Ok(Json(rec))
}

pub async fn verify_domain(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<DomainRecord>, Error> {
    state.require_session(&headers).await?;
    let rec = state.storage.verify_domain(&id).await?;
    Ok(Json(rec))
}

pub async fn delete_domain(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    state.require_session(&headers).await?;
    if state.storage.delete_domain(&id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Error::NotFound("domain not found".into()))
    }
}

// =============================================================================
// Static TCP Ports (`/panel/api/tcp`)
// =============================================================================

#[derive(Debug, Deserialize)]
pub struct CreateTcpPortRequest {
    pub port: u16,
    #[serde(default)]
    pub policy: Option<Policy>,
}

pub async fn list_tcp_ports(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<Vec<TcpPortRecord>>, Error> {
    state.require_session(&headers).await?;
    Ok(Json(state.storage.list_tcp_ports().await?))
}

pub async fn create_tcp_port(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<CreateTcpPortRequest>,
) -> Result<(StatusCode, Json<TcpPortRecord>), Error> {
    state.require_session(&headers).await?;
    let rec = state.storage.create_tcp_port(req.port, req.policy).await?;
    Ok((StatusCode::CREATED, Json(rec)))
}

pub async fn update_tcp_port(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdatePolicyRequest>,
) -> Result<Json<TcpPortRecord>, Error> {
    state.require_session(&headers).await?;
    let rec = state
        .storage
        .update_tcp_port_policy(&id, req.policy)
        .await?;
    Ok(Json(rec))
}

pub async fn delete_tcp_port(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    state.require_session(&headers).await?;
    if state.storage.delete_tcp_port(&id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Error::NotFound("TCP port not found".into()))
    }
}

// =============================================================================
// Unified Policies View (`/panel/api/policies`)
// =============================================================================

#[derive(Debug, Serialize)]
pub struct PoliciesOverview {
    pub subdomains: Vec<SubdomainRecord>,
    pub domains: Vec<DomainRecord>,
    pub tcp_ports: Vec<TcpPortRecord>,
}

pub async fn list_policies(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<PoliciesOverview>, Error> {
    state.require_session(&headers).await?;
    Ok(Json(PoliciesOverview {
        subdomains: state.storage.list_subdomains().await?,
        domains: state.storage.list_domains().await?,
        tcp_ports: state.storage.list_tcp_ports().await?,
    }))
}

pub async fn update_policy(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
    Json(req): Json<UpdatePolicyRequest>,
) -> Result<Response, Error> {
    state.require_session(&headers).await?;
    match kind.as_str() {
        "subdomain" | "subdomains" => {
            let rec = state
                .storage
                .update_subdomain_policy(&id, req.policy)
                .await?;
            Ok(Json(rec).into_response())
        }
        "domain" | "domains" => {
            let rec = state.storage.update_domain_policy(&id, req.policy).await?;
            Ok(Json(rec).into_response())
        }
        "tcp" | "tcp_ports" => {
            let rec = state
                .storage
                .update_tcp_port_policy(&id, req.policy)
                .await?;
            Ok(Json(rec).into_response())
        }
        other => Err(Error::BadRequest(format!(
            "unknown policy target kind '{other}'"
        ))),
    }
}

// =============================================================================
// Personal API Tokens (`/panel/api/tokens`)
// =============================================================================

#[derive(Debug, Deserialize)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    #[serde(default)]
    pub expires_at: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct CreateTokenResponse {
    pub token: TokenRecord,
    pub plaintext: String,
}

pub async fn list_tokens(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<Vec<TokenRecord>>, Error> {
    state.require_session(&headers).await?;
    Ok(Json(state.storage.list_tokens().await?))
}

pub async fn create_token(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<CreateTokenRequest>,
) -> Result<(StatusCode, Json<CreateTokenResponse>), Error> {
    state.require_session(&headers).await?;
    let scopes = req
        .scopes
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| vec!["tunnel:http".into(), "tunnel:tcp".into()]);
    let (plaintext, token_hash) = state.auth.mint_server_token();
    let token = state
        .storage
        .create_token(&req.name, &token_hash, &scopes, req.expires_at)
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreateTokenResponse { token, plaintext }),
    ))
}

pub async fn revoke_token(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    state.require_session(&headers).await?;
    if state.storage.revoke_token(&id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Error::NotFound("token not found or already revoked".into()))
    }
}

// =============================================================================
// Device Approval (`/panel/api/device`)
// =============================================================================

#[derive(Debug, Deserialize)]
pub struct DeviceApproveRequest {
    pub user_code: String,
}

pub async fn list_device_codes(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<Vec<DeviceCodeRecord>>, Error> {
    state.require_session(&headers).await?;
    Ok(Json(state.storage.list_pending_device_codes().await?))
}

pub async fn approve_device(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<DeviceApproveRequest>,
) -> Result<Json<TokenRecord>, Error> {
    state.require_session(&headers).await?;
    let token = state
        .storage
        .approve_device_code(&req.user_code, &state.auth)
        .await?;
    Ok(Json(token))
}

pub async fn deny_device(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<DeviceApproveRequest>,
) -> Result<StatusCode, Error> {
    state.require_session(&headers).await?;
    if state.storage.deny_device_code(&req.user_code).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Error::NotFound("pending device code not found".into()))
    }
}

// =============================================================================
// Settings (`/panel/api/settings`)
// =============================================================================

#[derive(Debug, Serialize)]
pub struct SettingsResponse {
    pub base_domain: String,
    pub tls_mode: TlsMode,
    pub ephemeral_slots: u16,
    pub proxy_cidrs: Vec<String>,
    pub custom: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateSettingsRequest {
    #[serde(default)]
    pub base_domain: Option<String>,
    #[serde(default)]
    pub ephemeral_slots: Option<u16>,
}

pub async fn get_settings(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<SettingsResponse>, Error> {
    state.require_session(&headers).await?;
    let mut custom = state.storage.list_settings().await?;
    // Never expose internal secret material over the settings API.
    custom.remove("token_pepper");
    custom.remove("internal_secret");
    Ok(Json(SettingsResponse {
        base_domain: state.bridge.base_domain().await,
        tls_mode: state.config.tls_mode,
        ephemeral_slots: state.bridge.slots().max_slots(),
        proxy_cidrs: state
            .config
            .proxy_cidrs
            .iter()
            .map(ToString::to_string)
            .collect(),
        custom,
    }))
}

pub async fn update_settings(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<UpdateSettingsRequest>,
) -> Result<Json<SettingsResponse>, Error> {
    state.require_session(&headers).await?;
    if let Some(base_domain) = req.base_domain {
        let normalized = base_domain
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if normalized.is_empty() {
            return Err(Error::BadRequest("base_domain cannot be empty".into()));
        }
        state
            .storage
            .set_setting("base_domain", &normalized)
            .await?;
        state.bridge.set_base_domain(normalized).await;
    }
    if let Some(slots) = req.ephemeral_slots {
        let clamped = slots.max(1);
        state
            .storage
            .set_setting("ephemeral_slots", &clamped.to_string())
            .await?;
        state.bridge.slots().set_max_slots(clamped);
    }
    get_settings(State(state), headers).await
}

// =============================================================================
// OAuth 2.1 + PKCE (`S256`) Loopback Auth (`/oauth/authorize`, `/oauth/token`)
// =============================================================================

fn is_valid_loopback_redirect(uri: &str) -> bool {
    let trimmed = uri.trim();
    if trimmed.is_empty()
        || trimmed.contains('*')
        || trimmed.contains('#')
        || trimmed.contains('\\')
        || trimmed.chars().any(char::is_whitespace)
    {
        return false;
    }
    let Some(rest) = trimmed.strip_prefix("http://") else {
        return false;
    };
    let Some((authority, path)) = rest.split_once('/') else {
        return false;
    };
    if path != "callback" {
        return false;
    }
    if authority.contains('@') {
        return false;
    }
    let port_str = if let Some(after) = authority.strip_prefix("[::1]:") {
        after
    } else if let Some(after) = authority.strip_prefix("127.0.0.1:") {
        after
    } else {
        return false;
    };
    port_str.parse::<u16>().is_ok_and(|port| port >= 1024)
}

fn is_valid_pkce_challenge(challenge: &str) -> bool {
    let len = challenge.len();
    (43..=128).contains(&len)
        && challenge
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Redirects `GET /oauth/authorize?<query>` to the embedded SPA `/panel/oauth/authorize?<query>`
/// so the SPA preserves OAuth query parameters across `/panel/login` automatically.
pub async fn oauth_authorize_redirect(uri: Uri) -> Response {
    let target = match uri.query() {
        Some(q) if !q.is_empty() => format!("/panel/oauth/authorize?{q}"),
        _ => "/panel/oauth/authorize".to_owned(),
    };
    let mut resp = StatusCode::FOUND.into_response();
    if let Ok(val) = HeaderValue::from_str(&target) {
        resp.headers_mut().insert(LOCATION, val);
    }
    resp
}

#[derive(Debug, Deserialize)]
pub struct ApproveOauthRequest {
    pub client_id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    #[serde(default = "default_s256")]
    pub code_challenge_method: String,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
}

fn default_s256() -> String {
    "S256".to_owned()
}

#[derive(Debug, Serialize)]
pub struct ApproveOauthResponse {
    pub redirect_to: String,
}

/// Owner-authenticated approval (`POST /panel/api/oauth/approve`) issuing a 60s single-use
/// in-memory PKCE authorization code and returning the loopback `redirect_to` URL.
pub async fn approve_oauth(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<ApproveOauthRequest>,
) -> Result<Json<ApproveOauthResponse>, Error> {
    state.require_session(&headers).await?;

    if req.client_id != "telpora-desktop" && req.client_id != "telpora-cli" {
        return Err(Error::BadRequest("unsupported OAuth client_id".into()));
    }
    if !is_valid_loopback_redirect(&req.redirect_uri) {
        return Err(Error::BadRequest(
            "redirect_uri must be http://127.0.0.1:<port>/callback or http://[::1]:<port>/callback"
                .into(),
        ));
    }
    if req.code_challenge_method != "S256" || !is_valid_pkce_challenge(&req.code_challenge) {
        return Err(Error::BadRequest(
            "valid S256 PKCE code_challenge required".into(),
        ));
    }

    let scopes = req.scopes.filter(|s| !s.is_empty()).unwrap_or_else(|| {
        vec![
            "tunnel:http".into(),
            "tunnel:tcp".into(),
            "domains:write".into(),
        ]
    });

    let mut raw = [0u8; 32];
    rand::rng().fill_bytes(&mut raw);
    let code = format!("tlp_code_{}", URL_SAFE_NO_PAD.encode(raw));

    {
        let mut map = state
            .pending_oauth_codes
            .lock()
            .map_err(|_| Error::Internal("oauth code lock poisoned".into()))?;
        let now = Instant::now();
        map.retain(|_, v| v.expires_at > now);
        map.insert(
            code.clone(),
            PendingOauthCode {
                client_id: req.client_id,
                redirect_uri: req.redirect_uri.clone(),
                code_challenge: req.code_challenge,
                device_name: req.device_name,
                scopes,
                expires_at: now + Duration::from_secs(60),
            },
        );
    }

    let mut redirect_to = format!("{}?code={}", req.redirect_uri, code);
    if let Some(st) = req.state.filter(|s| !s.is_empty()) {
        redirect_to.push_str("&state=");
        for byte in st.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                redirect_to.push(byte as char);
            } else {
                use std::fmt::Write;
                let _ = write!(&mut redirect_to, "%{byte:02X}");
            }
        }
    }

    Ok(Json(ApproveOauthResponse { redirect_to }))
}

#[derive(Debug, Deserialize)]
pub struct OauthTokenRequest {
    pub grant_type: String,
    pub code: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub code_verifier: String,
}

#[derive(Debug, Serialize)]
pub struct OauthTokenResponse {
    pub access_token: String,
    pub token_type: String,
    pub scope: String,
    pub scopes: Vec<String>,
}

/// Public PKCE token exchange (`POST /oauth/token`) consuming the single-use 60s code
/// and minting a `kind = 'device'` `tlp_srv_` token in SQLite.
pub async fn oauth_token(
    State(state): State<ApiState>,
    Json(req): Json<OauthTokenRequest>,
) -> Result<Json<OauthTokenResponse>, Error> {
    if req.grant_type != "authorization_code" {
        return Err(Error::BadRequest("unsupported grant_type".into()));
    }

    let pending = {
        let mut map = state
            .pending_oauth_codes
            .lock()
            .map_err(|_| Error::Internal("oauth code lock poisoned".into()))?;
        let now = Instant::now();
        map.retain(|_, v| v.expires_at > now);
        map.remove(&req.code)
    };

    let Some(pending) = pending else {
        return Err(Error::Unauthorized(
            "invalid or expired authorization code".into(),
        ));
    };

    if pending.client_id != req.client_id || pending.redirect_uri != req.redirect_uri {
        return Err(Error::Unauthorized(
            "client_id or redirect_uri mismatch".into(),
        ));
    }

    if !(43..=128).contains(&req.code_verifier.len()) {
        return Err(Error::Unauthorized("invalid PKCE code_verifier".into()));
    }

    let computed = URL_SAFE_NO_PAD.encode(Sha256::digest(req.code_verifier.as_bytes()));
    if !bool::from(computed.as_bytes().ct_eq(pending.code_challenge.as_bytes())) {
        return Err(Error::Unauthorized("PKCE verification failed".into()));
    }

    let (plaintext, token_hash) = state.auth.mint_server_token();
    let label = pending
        .device_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if pending.client_id == "telpora-desktop" {
                "Telpora Desktop".to_owned()
            } else {
                "Telpora CLI".to_owned()
            }
        });

    state
        .storage
        .create_token_with_kind(
            &label,
            "device",
            Some(&label),
            &token_hash,
            &pending.scopes,
            None,
        )
        .await?;

    let scope = pending.scopes.join(" ");
    Ok(Json(OauthTokenResponse {
        access_token: plaintext,
        token_type: "Bearer".to_owned(),
        scope,
        scopes: pending.scopes,
    }))
}

#[derive(Debug, Deserialize)]
pub struct OauthRevokeRequest {
    #[serde(default)]
    pub token: Option<String>,
}

pub async fn oauth_revoke(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<OauthRevokeRequest>,
) -> Result<Json<serde_json::Value>, Error> {
    let raw: Option<String> = req
        .token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        });

    if let Some(tok) = raw
        && let Some(verified) = state.storage.verify_api_token(&tok, &state.auth).await?
    {
        let _ = state.storage.revoke_token(&verified.id).await?;
    }

    Ok(Json(serde_json::json!({ "revoked": true })))
}
