//! Server capability discovery, authenticated `whoami`, dynamic region probing (`region = "auto"`),
//! and RFC 8628 Device Authorization Flow client.

use std::time::{Duration, Instant};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use telpora_protocol::{Capabilities, Whoami};

use crate::profile::{Profile, normalize_server_url};
use crate::{Error, Result};

/// Dynamic region advertised by `GET /api/v1/regions` (never hardcoded enums).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionInfo {
    pub slug: String,
    pub name: String,
    pub ws_url: String,
    #[serde(default)]
    pub probe_url: String,
    #[serde(default = "default_true")]
    pub healthy: bool,
    /// Load weighting factor (`0.0` = idle, `1.0` = heavily loaded).
    #[serde(default)]
    pub load_factor: f64,
}

fn default_true() -> bool {
    true
}

/// Normalizes a region's advertised `ws_url` (or bare `https://` edge URL) into
/// a canonical WebSocket connect endpoint ending with `telpora_protocol::CONNECT_PATH`.
pub fn normalize_region_ws_url(raw: &str) -> std::result::Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("region ws_url is empty".to_owned());
    }
    let mut parsed =
        url::Url::parse(trimmed).map_err(|e| format!("invalid region ws_url '{trimmed}': {e}"))?;
    let ws_scheme = match parsed.scheme() {
        "wss" | "https" => "wss",
        "ws" | "http" => "ws",
        other => {
            return Err(format!("unsupported region ws_url scheme '{other}'"));
        }
    };
    parsed
        .set_scheme(ws_scheme)
        .map_err(|()| "failed converting region URL scheme to ws/wss".to_owned())?;
    if parsed.path().is_empty() || parsed.path() == "/" {
        parsed.set_path(telpora_protocol::CONNECT_PATH);
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    Ok(parsed.to_string())
}

fn derive_probe_url(ws_url: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(ws_url) {
        let scheme = match parsed.scheme() {
            "ws" | "http" => "http",
            _ => "https",
        };
        if parsed.set_scheme(scheme).is_ok() {
            parsed.set_path("/healthz");
            parsed.set_query(None);
            parsed.set_fragment(None);
            return parsed.to_string();
        }
    }
    ws_url.to_owned()
}

/// Result of probing a single region for `region = "auto"` selection.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionProbeResult {
    pub region: RegionInfo,
    pub rtt: Duration,
    /// Weighted selection score (`rtt_ms * (1.0 + load_factor.clamp(0.0, 2.0))`). Lower is better.
    pub score: f64,
}

/// Request payload for `POST /api/v1/auth/device/code`.
#[derive(Debug, Clone, Serialize)]
struct DeviceCodeRequest<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    client_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scopes: Option<Vec<String>>,
}

/// Response payload from `POST /api/v1/auth/device/code` (RFC 8628).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_uri_complete: Option<String>,
    pub expires_in: i64,
    pub interval: u64,
}

/// Approved token payload returned when the user approves a device login.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceApproved {
    pub access_token: String,
    pub token_type: String,
    #[serde(default)]
    pub scopes: Vec<String>,
}

/// Single poll response from `POST /api/v1/auth/device/poll`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePollStatus {
    Pending,
    SlowDown,
    Denied,
    Expired,
    Approved(DeviceApproved),
}

#[derive(Debug, Deserialize)]
struct DevicePollErrorBody {
    error: String,
}

#[derive(Debug, Serialize)]
struct DevicePollRequest<'a> {
    device_code: &'a str,
}

#[derive(Debug, Deserialize)]
struct RegionsEnvelope {
    regions: Vec<RegionInfo>,
}

/// HTTP client for pre-auth discovery, authenticated `whoami`, region probing, and device login.
#[derive(Debug, Clone)]
pub struct DiscoveryClient {
    http: reqwest::Client,
    probe_timeout: Duration,
}

impl DiscoveryClient {
    /// Creates a new discovery client backed by `rustls`.
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(format!("telpora-client/{}", crate::BUILD_VERSION))
            .build()?;
        Ok(Self {
            http,
            probe_timeout: Duration::from_secs(3),
        })
    }

    /// Creates a discovery client with a custom region probe timeout.
    pub fn with_probe_timeout(mut self, timeout: Duration) -> Self {
        self.probe_timeout = timeout;
        self
    }

    /// Pre-auth `GET /api/v1/capabilities`.
    pub async fn capabilities(&self, server_url: &str) -> Result<Capabilities> {
        let base = normalize_server_url(server_url)?;
        let resp = self
            .http
            .get(format!("{base}/api/v1/capabilities"))
            .send()
            .await?;
        parse_json_response(resp).await
    }

    /// Authenticated `GET /api/v1/whoami` using strict `Authorization: Bearer <token>` header.
    ///
    /// Refuses to transmit the token if `target_url` does not match `profile.server_url`.
    /// When `profile.workspace_id` is set, sends `X-Telpora-Workspace` to select the Cloud workspace.
    pub async fn whoami(&self, profile: &Profile, token: &str) -> Result<Whoami> {
        let url = format!("{}/api/v1/whoami", profile.server_url);
        profile.validate_target_url(&url)?;
        let mut req = self.http.get(&url).bearer_auth(token);
        if let Some(ws_id) = profile.workspace_id {
            req = req.header("x-telpora-workspace", ws_id.to_string());
        }
        let resp = req.send().await?;
        parse_json_response(resp).await
    }

    /// Fetches dynamic edge regions from `GET /api/v1/regions` (supports bare array or `{ "regions": [...] }`).
    pub async fn regions(&self, server_url: &str, token: Option<&str>) -> Result<Vec<RegionInfo>> {
        let base = normalize_server_url(server_url)?;
        let mut req = self.http.get(format!("{base}/api/v1/regions"));
        if let Some(tok) = token {
            req = req.bearer_auth(tok);
        }
        let resp = req.send().await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            return Err(Error::ServerResponse {
                status: status.as_u16(),
                body,
            });
        }
        if let Ok(list) = serde_json::from_str::<Vec<RegionInfo>>(&body) {
            return Ok(list);
        }
        let envelope: RegionsEnvelope = serde_json::from_str(&body)?;
        Ok(envelope.regions)
    }

    /// Probes all healthy regions in parallel and selects the lowest-score region
    /// (`rtt_ms * (1.0 + load_factor.clamp(0.0, 2.0))`) for `region = "auto"`.
    pub async fn select_best_region(&self, regions: &[RegionInfo]) -> Option<RegionProbeResult> {
        let healthy: Vec<RegionInfo> = regions.iter().filter(|r| r.healthy).cloned().collect();
        if healthy.is_empty() {
            return None;
        }

        let probes = healthy.into_iter().map(|region| {
            let client = self.http.clone();
            let timeout = self.probe_timeout;
            let probe_target = if region.probe_url.trim().is_empty() {
                derive_probe_url(&region.ws_url)
            } else {
                region.probe_url.clone()
            };
            async move {
                let started = Instant::now();
                let res = tokio::time::timeout(timeout, client.get(&probe_target).send()).await;
                match res {
                    Ok(Ok(resp)) if resp.status().is_success() => {
                        let rtt = started.elapsed();
                        let rtt_ms = (rtt.as_secs_f64() * 1000.0).max(0.1);
                        let weight = 1.0 + region.load_factor.clamp(0.0, 2.0);
                        Some(RegionProbeResult {
                            region,
                            rtt,
                            score: rtt_ms * weight,
                        })
                    }
                    _ => None,
                }
            }
        });

        let mut results: Vec<RegionProbeResult> =
            join_all(probes).await.into_iter().flatten().collect();
        results.sort_by(|a, b| a.score.total_cmp(&b.score));
        results.into_iter().next()
    }

    /// Initiates RFC 8628 Device Authorization Flow (`POST /api/v1/auth/device/code`).
    pub async fn start_device_flow(
        &self,
        server_url: &str,
        client_name: Option<&str>,
        scopes: Option<Vec<String>>,
    ) -> Result<DeviceCodeResponse> {
        let base = normalize_server_url(server_url)?;
        let resp = self
            .http
            .post(format!("{base}/api/v1/auth/device/code"))
            .json(&DeviceCodeRequest {
                client_name,
                scopes,
            })
            .send()
            .await?;
        parse_json_response(resp).await
    }

    /// Polls `POST /api/v1/auth/device/poll` once for device authorization status.
    pub async fn poll_device_flow_once(
        &self,
        server_url: &str,
        device_code: &str,
    ) -> Result<DevicePollStatus> {
        let base = normalize_server_url(server_url)?;
        let resp = self
            .http
            .post(format!("{base}/api/v1/auth/device/poll"))
            .json(&DevicePollRequest { device_code })
            .send()
            .await?;
        let status = resp.status();
        let body = resp.text().await?;
        if status.is_success() {
            let approved: DeviceApproved = serde_json::from_str(&body)?;
            return Ok(DevicePollStatus::Approved(approved));
        }

        if let Ok(err_body) = serde_json::from_str::<DevicePollErrorBody>(&body) {
            return match err_body.error.as_str() {
                "authorization_pending" => Ok(DevicePollStatus::Pending),
                "slow_down" => Ok(DevicePollStatus::SlowDown),
                "access_denied" => Ok(DevicePollStatus::Denied),
                "expired_token" => Ok(DevicePollStatus::Expired),
                other => Err(Error::DeviceFlow(format!(
                    "unexpected device poll error: {other}"
                ))),
            };
        }

        Err(Error::ServerResponse {
            status: status.as_u16(),
            body,
        })
    }

    /// Polls `POST /api/v1/auth/device/poll` until approved, denied, expired, or timed out.
    pub async fn poll_device_flow(
        &self,
        server_url: &str,
        device_code: &str,
        mut interval: Duration,
        timeout: Duration,
    ) -> Result<DeviceApproved> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            match self.poll_device_flow_once(server_url, device_code).await? {
                DevicePollStatus::Approved(approved) => return Ok(approved),
                DevicePollStatus::Denied => {
                    return Err(Error::DeviceFlow("authorization denied by user".into()));
                }
                DevicePollStatus::Expired => {
                    return Err(Error::DeviceFlow("device code expired".into()));
                }
                DevicePollStatus::SlowDown => {
                    interval += Duration::from_secs(5);
                }
                DevicePollStatus::Pending => {}
            }

            if tokio::time::Instant::now() >= deadline {
                return Err(Error::DeviceFlow("device authorization timed out".into()));
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            tokio::time::sleep(interval.min(remaining)).await;
        }
    }
}

async fn parse_json_response<T: for<'de> Deserialize<'de>>(resp: reqwest::Response) -> Result<T> {
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(Error::ServerResponse {
            status: status.as_u16(),
            body,
        });
    }
    Ok(serde_json::from_str(&body)?)
}
