//! Session authorization grants, routes, basic public policies, limits, and reporting payloads.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::Edition;

/// Default grace-hold duration in seconds on transient disconnect.
pub const DEFAULT_GRACE_HOLD_SECS: u32 = 15;

/// Tunnel route protocol kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RouteKind {
    Http,
    Tcp,
}

/// Basic HTTP Auth policy (`username` + hex-encoded SHA-256 of password).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasicAuth {
    pub username: String,
    pub password_sha256: String,
}

/// Supported HMAC digest algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HmacAlgorithm {
    Sha256,
}

/// Webhook HMAC signature verification policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hmac {
    pub header: String,
    pub secret: String,
    pub algorithm: HmacAlgorithm,
    #[serde(default)]
    pub prefix: Option<String>,
}

/// Lean public edge policy attached to a route.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    #[serde(default)]
    pub basic_auth: Option<BasicAuth>,
    #[serde(default)]
    pub bearer_token: Option<String>,
    #[serde(default)]
    pub ip_allow: Vec<String>,
    #[serde(default)]
    pub ip_deny: Vec<String>,
    #[serde(default)]
    pub hmac: Option<Hmac>,
}

impl Policy {
    /// Returns `true` when no policy rules are configured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.basic_auth.is_none()
            && self.bearer_token.is_none()
            && self.ip_allow.is_empty()
            && self.ip_deny.is_empty()
            && self.hmac.is_none()
    }
}

/// Optional non-blocking client version advisory returned on session grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateNotice {
    pub latest_version: String,
    pub download_url: String,
    #[serde(default)]
    pub mandatory: bool,
}

/// Route granted to a tunnel session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub id: String,
    pub kind: RouteKind,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    pub target: String,
    #[serde(default)]
    pub policy: Option<Policy>,
    /// Opaque JSON reserved for downstream deployments (e.g. cloud path routing / CORS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

/// Per-session traffic and lifetime limits (`None` = unlimited).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    #[serde(default)]
    pub max_bytes_per_sec: Option<u64>,
    #[serde(default)]
    pub max_requests_per_min: Option<u32>,
    #[serde(default)]
    pub max_payload_bytes: Option<u64>,
    #[serde(default)]
    pub max_session_seconds: Option<u64>,
}

fn default_grace_hold_secs() -> u32 {
    DEFAULT_GRACE_HOLD_SECS
}

/// Authorization grant issued by a control plane to an edge node.
///
/// Cloud-only configuration travels strictly in `extra` without leaking into public `protocol`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub session_id: Uuid,
    pub edition: Edition,
    #[serde(default)]
    pub workspace_id: Option<Uuid>,
    pub reconnect_token: String,
    #[serde(default = "default_grace_hold_secs")]
    pub grace_hold_secs: u32,
    pub routes: Vec<Route>,
    pub limits: Limits,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_notice: Option<UpdateNotice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

/// Structured session rejection codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectCode {
    Unauthorized,
    ForbiddenScope,
    Suspended,
    QuotaExceeded,
    RouteTaken,
    RegionFull,
    ClientOutdated,
    RateLimited,
    InvalidRequest,
}

/// Structured rejection payload returned on denied tunnel authentication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reject {
    pub code: RejectCode,
    pub message: String,
    #[serde(default)]
    pub retry_after_secs: Option<u32>,
}

/// Requested route sent by a client during `Hello` / session auth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteRequest {
    pub id: String,
    pub kind: RouteKind,
    #[serde(default)]
    pub subdomain: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    pub target: String,
    #[serde(default)]
    pub policy: Option<Policy>,
    /// Opaque JSON-encoded string reserved for cloud-only per-route requests
    /// (stored as `String` so binary `postcard` framing roundtrips losslessly).
    #[serde(default)]
    pub extra: Option<String>,
}

impl RouteRequest {
    /// Parses the opaque JSON `extra` payload when present.
    pub fn parse_extra(&self) -> Result<Option<Value>, serde_json::Error> {
        match &self.extra {
            Some(raw) => Ok(Some(serde_json::from_str(raw)?)),
            None => Ok(None),
        }
    }
}

/// Session authentication request passed from edge to control plane `Client`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRequest {
    pub token: String,
    pub client_version: String,
    pub edge_id: String,
    #[serde(default)]
    pub requested_region: Option<String>,
    #[serde(default)]
    pub resume_session_id: Option<Uuid>,
    #[serde(default)]
    pub reconnect_token: Option<String>,
    pub routes: Vec<RouteRequest>,
    pub client_ip: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Uuid>,
}

/// Live route ownership state stored by `Store` (`Memory` or `Redis`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteState {
    Active,
    GraceHold,
}

/// Route lock metadata persisted in `Store`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteLock {
    pub edge_id: String,
    pub session_id: Uuid,
    pub route_id: String,
    #[serde(default)]
    pub workspace_id: Option<Uuid>,
    pub state: RouteState,
    #[serde(default)]
    pub expires_at_unix: Option<u64>,
}

/// Incremental usage counters flushed periodically from edge to control plane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDelta {
    pub session_id: Uuid,
    #[serde(default)]
    pub workspace_id: Option<Uuid>,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub requests: u64,
}

/// Batch usage flush payload (`POST /internal/v1/usage/flush`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageFlush {
    pub edge_id: String,
    pub deltas: Vec<UsageDelta>,
}

/// Response from usage flush telling edge which workspaces crossed hard stops.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageFlushResponse {
    #[serde(default)]
    pub disconnect_workspaces: Vec<Uuid>,
}

/// Final session close stats reported by edge (`POST /internal/v1/sessions/{id}/close`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseReport {
    pub session_id: Uuid,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub requests: u64,
    pub reason: String,
}
