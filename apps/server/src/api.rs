//! HTTP API handlers for CLI discovery (`/api/v1/*`), Caddy/internal TLS (`/internal/tls`),
//! and the embedded personal web panel (`/panel/api/*`).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Json;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::header::{AUTHORIZATION, COOKIE, SET_COOKIE};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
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

/// Shared application state injected into Axum handlers.
#[derive(Clone)]
pub struct ApiState {
    pub config: Arc<Config>,
    pub storage: Storage,
    pub auth: Auth,
    pub bridge: Arc<Bridge>,
    pub pool: Pool<Memory>,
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
    pub fn secure_cookies(&self) -> bool {
        self.config.tls_mode != TlsMode::Proxy
    }

    async fn require_session(&self, headers: &HeaderMap) -> Result<(), Error> {
        let cookie_header = headers
            .get(COOKIE)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| Error::Unauthorized("missing session cookie".into()))?;
        let raw = Auth::extract_session_cookie(cookie_header)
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

pub async fn capabilities() -> Json<Capabilities> {
    Json(Capabilities {
        edition: Edition::Server,
        protocol_version: VERSION,
        min_cli_version: "0.1.0".into(),
        recommended_cli_version: "0.1.0".into(),
        auth_methods: vec![AuthMethod::Password, AuthMethod::Device],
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
    Json(req): Json<SetupRequest>,
) -> Result<Response, Error> {
    if state.storage.get_owner().await?.is_some() {
        return Err(Error::Conflict(
            "owner account is already initialized".into(),
        ));
    }
    let password_hash = Auth::hash_password(&req.password)?;
    let owner = state
        .storage
        .create_owner(&req.email, &password_hash)
        .await?;

    let (raw_session, session_hash) = state.auth.mint_session_token();
    state.storage.create_session(&session_hash).await?;

    let cookie = Auth::build_session_cookie(&raw_session, state.secure_cookies(), SESSION_TTL_SECS);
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
    Json(req): Json<LoginRequest>,
) -> Result<Response, Error> {
    let Some(owner) = state.storage.get_owner().await? else {
        return Err(Error::Unauthorized(
            "owner account is not initialized".into(),
        ));
    };

    let email_matches = owner.email.eq_ignore_ascii_case(req.email.trim());
    let password_ok = Auth::verify_password(&req.password, &owner.password_hash)?;
    if !email_matches || !password_ok {
        return Err(Error::Unauthorized("invalid email or password".into()));
    }

    let (raw_session, session_hash) = state.auth.mint_session_token();
    state.storage.create_session(&session_hash).await?;

    let cookie = Auth::build_session_cookie(&raw_session, state.secure_cookies(), SESSION_TTL_SECS);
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
    if let Some(cookie_header) = headers.get(COOKIE).and_then(|v| v.to_str().ok())
        && let Some(raw) = Auth::extract_session_cookie(cookie_header)
    {
        let _ = state.storage.delete_session(raw, &state.auth).await;
    }

    let clear = Auth::clear_session_cookie(state.secure_cookies());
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
        state
            .storage
            .set_setting("ephemeral_slots", &slots.max(1).to_string())
            .await?;
    }
    get_settings(State(state), headers).await
}
