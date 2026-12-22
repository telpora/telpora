//! Profile-aware REST client for interacting with Telpora Cloud Console or self-hosted
//! `telpora-server` resource APIs (subdomains, custom domains, TCP ports, Cloud Webhook Inbox).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::keychain::{Keychain, TokenSlot};
use crate::profile::Profile;
use crate::stacks::{PresetCatalogPayload, StackPresetRecord};

/// Summary of a Telpora Cloud workspace returned by `GET /api/v1/workspaces`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSummary {
    pub id: String,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub plan: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub personal: bool,
}

/// Response payload returned by `POST /api/v1/tokens/mcp`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvisionMcpTokenResponse {
    pub id: String,
    pub name: String,
    pub token: String,
    pub prefix: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub workspace_id: Option<String>,
}

/// Outcome of fetching `GET /api/v1/presets` with conditional `If-None-Match` ETag support.
#[derive(Debug, Clone)]
pub enum PresetCatalogFetch {
    NotModified,
    Updated {
        etag: Option<String>,
        presets: Vec<StackPresetRecord>,
    },
}

/// Authenticated REST API client bound strictly to a single [`Profile`]'s `server_url`.
#[derive(Clone)]
pub struct ControlPlaneApi {
    base_url: String,
    token: String,
    workspace_id: Option<Uuid>,
    http: reqwest::Client,
}

fn extract_json_error_message(val: &Value) -> Option<String> {
    if let Some(obj) = val.as_object() {
        // Laravel validation shape: { "message": "...", "errors": { "field": ["First error"] } }
        if let Some(errors) = obj.get("errors").and_then(|v| v.as_object()) {
            for field_errs in errors.values() {
                if let Some(first) = field_errs
                    .as_array()
                    .and_then(|arr| arr.first())
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return Some(first.to_owned());
                }
                if let Some(msg) = field_errs.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    return Some(msg.to_owned());
                }
            }
        }
        for key in ["message", "error_description", "detail", "error"] {
            if let Some(msg) = obj
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(msg.to_owned());
            }
        }
    }
    None
}

fn format_http_error(status: reqwest::StatusCode, text: &str) -> String {
    let trimmed = text.trim();
    if let Ok(val) = serde_json::from_str::<Value>(trimmed)
        && let Some(msg) = extract_json_error_message(&val)
    {
        return format!("HTTP {}: {msg}", status.as_u16());
    }
    if trimmed.is_empty() {
        return format!(
            "HTTP {}: {}",
            status.as_u16(),
            status.canonical_reason().unwrap_or("request failed")
        );
    }
    if trimmed.starts_with("<!DOCTYPE") || trimmed.starts_with("<html") {
        return format!(
            "HTTP {}: {}",
            status.as_u16(),
            status
                .canonical_reason()
                .unwrap_or("server returned an HTML error")
        );
    }
    format!("HTTP {}: {trimmed}", status.as_u16())
}

impl ControlPlaneApi {
    /// Constructs a new REST client for `base_url` authenticated with Bearer `token`.
    #[must_use]
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            token: token.into(),
            workspace_id: None,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(20))
                .build()
                .unwrap_or_default(),
        }
    }

    /// Attaches an optional Cloud workspace ID sent via `X-Telpora-Workspace`.
    #[must_use]
    pub fn with_workspace(mut self, workspace_id: Option<Uuid>) -> Self {
        self.workspace_id = workspace_id;
        self
    }

    /// Resolves credentials for `profile` (verifying host-binding) and builds a [`ControlPlaneApi`].
    pub fn from_profile(
        profile: &Profile,
        keychain: &Keychain,
        slot: TokenSlot,
    ) -> Result<Self, String> {
        let token = keychain
            .resolve_token(profile, slot, &profile.server_url)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| {
                format!(
                    "no API token stored for profile '{}'; run `telpora auth login`",
                    profile.name
                )
            })?;
        Ok(Self::new(&profile.server_url, token).with_workspace(profile.workspace_id))
    }

    fn apply_headers(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let req = req
            .bearer_auth(&self.token)
            .header("accept", "application/json");
        if let Some(ws) = self.workspace_id {
            req.header("x-telpora-workspace", ws.to_string())
        } else {
            req
        }
    }

    async fn get_json(&self, path: &str) -> Result<Value, String> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .apply_headers(self.http.get(&url))
            .send()
            .await
            .map_err(|e| format!("request failed ({url}): {e}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format_http_error(status, &text));
        }
        serde_json::from_str(&text).map_err(|e| format!("invalid JSON from {url}: {e}"))
    }

    async fn post_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .apply_headers(self.http.post(&url))
            .json(body)
            .send()
            .await
            .map_err(|e| format!("request failed ({url}): {e}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format_http_error(status, &text));
        }
        if text.trim().is_empty() {
            return Ok(serde_json::json!({ "ok": true }));
        }
        serde_json::from_str(&text).map_err(|e| format!("invalid JSON from {url}: {e}"))
    }

    async fn delete_json(&self, path: &str) -> Result<Value, String> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .apply_headers(self.http.delete(&url))
            .send()
            .await
            .map_err(|e| format!("request failed ({url}): {e}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format_http_error(status, &text));
        }
        if text.trim().is_empty() {
            return Ok(serde_json::json!({ "ok": true }));
        }
        serde_json::from_str(&text).map_err(|e| format!("invalid JSON from {url}: {e}"))
    }

    pub async fn whoami(&self) -> Result<Value, String> {
        self.get_json("/api/v1/whoami").await
    }

    pub async fn list_workspaces(&self) -> Result<Vec<WorkspaceSummary>, String> {
        let val = self.get_json("/api/v1/workspaces").await?;
        let list = val
            .get("workspaces")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([]));
        serde_json::from_value(list).map_err(|e| format!("invalid workspaces response: {e}"))
    }

    pub async fn provision_mcp_token(
        &self,
        device_name: Option<&str>,
    ) -> Result<ProvisionMcpTokenResponse, String> {
        let body = serde_json::json!({
            "name": device_name.unwrap_or("Local MCP"),
        });
        let val = self.post_json("/api/v1/tokens/mcp", &body).await?;
        serde_json::from_value(val).map_err(|e| format!("invalid MCP token response: {e}"))
    }

    pub async fn regions(&self) -> Result<Value, String> {
        self.get_json("/api/v1/regions").await
    }

    pub async fn list_subdomains(&self) -> Result<Value, String> {
        self.get_json("/api/v1/subdomains").await
    }

    pub async fn reserve_subdomain(&self, name: &str) -> Result<Value, String> {
        self.post_json("/api/v1/subdomains", &serde_json::json!({ "name": name }))
            .await
    }

    pub async fn delete_subdomain(&self, id: &str) -> Result<Value, String> {
        self.delete_json(&format!("/api/v1/subdomains/{id}")).await
    }

    pub async fn list_domains(&self) -> Result<Value, String> {
        self.get_json("/api/v1/domains").await
    }

    pub async fn add_domain(&self, host: &str) -> Result<Value, String> {
        self.post_json("/api/v1/domains", &serde_json::json!({ "host": host }))
            .await
    }

    pub async fn verify_domain(&self, id: &str) -> Result<Value, String> {
        self.post_json(
            &format!("/api/v1/domains/{id}/verify"),
            &serde_json::json!({}),
        )
        .await
    }

    pub async fn delete_domain(&self, id: &str) -> Result<Value, String> {
        self.delete_json(&format!("/api/v1/domains/{id}")).await
    }

    pub async fn list_tcp_ports(&self) -> Result<Value, String> {
        self.get_json("/api/v1/tcp-ports").await
    }

    pub async fn reserve_tcp_port(&self, port: Option<u16>) -> Result<Value, String> {
        self.post_json("/api/v1/tcp-ports", &serde_json::json!({ "port": port }))
            .await
    }

    pub async fn delete_tcp_port(&self, id: &str) -> Result<Value, String> {
        self.delete_json(&format!("/api/v1/tcp-ports/{id}")).await
    }

    pub async fn list_inbox(&self, limit: Option<usize>) -> Result<Value, String> {
        let q = limit.map_or_else(String::new, |l| format!("?limit={l}"));
        self.get_json(&format!("/api/v1/inbox{q}")).await
    }

    pub async fn replay_inbox(&self, delivery_id: &str) -> Result<Value, String> {
        if delivery_id.is_empty()
            || delivery_id.len() > 128
            || !delivery_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(
                "invalid delivery_id: must contain only ASCII letters, digits, '-' or '_'".into(),
            );
        }
        self.post_json(
            &format!("/api/v1/inbox/{delivery_id}/replay"),
            &serde_json::json!({}),
        )
        .await
    }

    /// Fetches `/api/v1/presets` with optional `If-None-Match` ETag header (authenticated).
    pub async fn fetch_presets(&self, etag: Option<&str>) -> Result<PresetCatalogFetch, String> {
        let url = format!("{}/api/v1/presets", self.base_url);
        let mut req = self.apply_headers(self.http.get(&url));
        if let Some(tag) = etag.filter(|t| !t.trim().is_empty()) {
            req = req.header("if-none-match", tag);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("request failed ({url}): {e}"))?;
        if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(PresetCatalogFetch::NotModified);
        }
        let status = resp.status();
        let next_etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format_http_error(status, &text));
        }
        let catalog: PresetCatalogPayload =
            serde_json::from_str(&text).map_err(|e| format!("invalid preset catalog JSON: {e}"))?;
        Ok(PresetCatalogFetch::Updated {
            etag: next_etag,
            presets: catalog.presets,
        })
    }

    /// Fetches published global `/api/v1/presets` without authentication (public catalog).
    pub async fn fetch_public_presets(
        base_url: &str,
        etag: Option<&str>,
    ) -> Result<PresetCatalogFetch, String> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .unwrap_or_default();
        let url = format!("{}/api/v1/presets", base_url.trim_end_matches('/'));
        let mut req = http.get(&url).header("accept", "application/json");
        if let Some(tag) = etag.filter(|t| !t.trim().is_empty()) {
            req = req.header("if-none-match", tag);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("request failed ({url}): {e}"))?;
        if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(PresetCatalogFetch::NotModified);
        }
        let status = resp.status();
        let next_etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format_http_error(status, &text));
        }
        let catalog: PresetCatalogPayload =
            serde_json::from_str(&text).map_err(|e| format!("invalid preset catalog JSON: {e}"))?;
        Ok(PresetCatalogFetch::Updated {
            etag: next_etag,
            presets: catalog.presets,
        })
    }

    /// Creates a team-shared Workspace preset on Telpora Cloud (`POST /api/v1/presets`).
    pub async fn create_workspace_preset(&self, body: &Value) -> Result<StackPresetRecord, String> {
        let val = self.post_json("/api/v1/presets", body).await?;
        let preset_val = val.get("preset").cloned().unwrap_or(val);
        serde_json::from_value(preset_val).map_err(|e| format!("invalid preset response: {e}"))
    }

    /// Updates a team-shared Workspace preset on Telpora Cloud (`PATCH /api/v1/presets/{id}`).
    pub async fn update_workspace_preset(
        &self,
        id: &str,
        body: &Value,
    ) -> Result<StackPresetRecord, String> {
        let url = format!("{}/api/v1/presets/{id}", self.base_url);
        let resp = self
            .apply_headers(self.http.patch(&url))
            .json(body)
            .send()
            .await
            .map_err(|e| format!("request failed ({url}): {e}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format_http_error(status, &text));
        }
        let val: Value =
            serde_json::from_str(&text).map_err(|e| format!("invalid JSON from {url}: {e}"))?;
        let preset_val = val.get("preset").cloned().unwrap_or(val);
        serde_json::from_value(preset_val).map_err(|e| format!("invalid preset response: {e}"))
    }

    /// Deletes a team-shared Workspace preset on Telpora Cloud (`DELETE /api/v1/presets/{id}`).
    pub async fn delete_workspace_preset(&self, id: &str) -> Result<Value, String> {
        self.delete_json(&format!("/api/v1/presets/{id}")).await
    }
}

#[cfg(test)]
mod tests {
    use super::format_http_error;
    use reqwest::StatusCode;

    #[test]
    fn formats_json_api_errors_into_clean_messages() {
        let msg = format_http_error(
            StatusCode::FORBIDDEN,
            r#"{"message":"Custom domains require a Pro or higher plan."}"#,
        );
        assert_eq!(
            msg,
            "HTTP 403: Custom domains require a Pro or higher plan."
        );

        let validation = format_http_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            r#"{"message":"The given data was invalid.","errors":{"host":["The host has already been taken."]}}"#,
        );
        assert_eq!(validation, "HTTP 422: The host has already been taken.");

        let oauth = format_http_error(
            StatusCode::BAD_REQUEST,
            r#"{"error":"invalid_grant","error_description":"Device code expired."}"#,
        );
        assert_eq!(oauth, "HTTP 400: Device code expired.");
    }
}
