//! Daemon-owned persistent Saved Targets (`ADR D28`).
//!
//! Unifies detected local site customizations, remembered static folders, and custom
//! HTTP/TCP targets under a single `(profile, workspace_id, target_key)` scoped model:
//! - Non-secret configuration lives atomically in `telporad` `state.json` (`0o600`).
//! - Sensitive policy secrets (`basic_auth`, `bearer_token`, `verify_webhook`) live strictly
//!   in the isolated `TokenSlot::TargetSecrets` table of `0o600` `credentials.toml`,
//!   with manual redacted `Debug` implementations so secrets never appear in logs,
//!   `state.json`, or IPC responses.
//! - Canonical target keys normalize `localhost` -> `127.0.0.1` while keeping `[::1]`
//!   strictly distinct so IPv4 and IPv6 local services never collide or inherit each
//!   other's subdomain or authentication policies.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use telpora_protocol::Edition;
use url::Url;

use crate::tunnel::config::{TunnelPolicyConfig, parse_webhook_hmac};
use crate::tunnel::forwarder::{LocalTarget, parse_header_pair, parse_route_pair};

/// Protocol kind of a [`SavedTarget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Http,
    Static,
    Tcp,
}

impl TargetKind {
    /// Returns the lowercase wire label (`"http"`, `"static"`, `"tcp"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Static => "static",
            Self::Tcp => "tcp",
        }
    }
}

/// Safe non-secret metadata flags exposed in `state.json` and over IPC for stored secrets.
/// NEVER contains passwords, tokens, or HMAC secrets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSecretFlags {
    #[serde(default)]
    pub has_basic_auth: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basic_auth_username: Option<String>,
    #[serde(default)]
    pub has_bearer_token: bool,
    #[serde(default)]
    pub has_verify_webhook: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_webhook_provider: Option<String>,
}

impl SavedSecretFlags {
    /// Returns `true` when any secret is stored for this target.
    #[must_use]
    pub const fn any(&self) -> bool {
        self.has_basic_auth || self.has_bearer_token || self.has_verify_webhook
    }
}

/// Isolated secret payload stored strictly in `credentials.toml` `[target_secrets]`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTargetSecrets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basic_auth: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bearer_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_webhook: Option<String>,
}

impl SavedTargetSecrets {
    /// Returns `true` when all secret fields are `None` or empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.basic_auth
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
            && self
                .bearer_token
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            && self
                .verify_webhook
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
    }

    /// Derives safe non-secret display flags (username & webhook provider only).
    #[must_use]
    pub fn to_flags(&self) -> SavedSecretFlags {
        let (has_basic_auth, basic_auth_username) = match self
            .basic_auth
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => {
                let user = raw
                    .split_once(':')
                    .map(|(u, _)| u.trim().to_owned())
                    .filter(|u| !u.is_empty());
                (true, user)
            }
            None => (false, None),
        };

        let has_bearer_token = self
            .bearer_token
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());

        let (has_verify_webhook, verify_webhook_provider) = match self
            .verify_webhook
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => {
                let prov = raw
                    .split_once(':')
                    .map(|(p, _)| p.trim().to_ascii_lowercase())
                    .filter(|p| !p.is_empty());
                (true, prov)
            }
            None => (false, None),
        };

        SavedSecretFlags {
            has_basic_auth,
            basic_auth_username,
            has_bearer_token,
            has_verify_webhook,
            verify_webhook_provider,
        }
    }
}

impl fmt::Debug for SavedTargetSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedTargetSecrets")
            .field(
                "basic_auth",
                &self.basic_auth.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "bearer_token",
                &self.bearer_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "verify_webhook",
                &self.verify_webhook.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

/// Tri-state secret update directive sent when saving/updating a [`SavedTarget`].
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", content = "value", rename_all = "snake_case")]
pub enum SecretUpdate {
    /// Keep the existing stored secret untouched (default when password field is left blank).
    #[default]
    Keep,
    /// Set or replace the stored secret with a new plaintext value.
    Set(String),
    /// Explicitly clear/delete the stored secret.
    Clear,
}

impl fmt::Debug for SecretUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Keep => f.write_str("SecretUpdate::Keep"),
            Self::Set(_) => f.write_str("SecretUpdate::Set([REDACTED])"),
            Self::Clear => f.write_str("SecretUpdate::Clear"),
        }
    }
}

/// Bundle of tri-state secret updates for a [`SavedTarget`].
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetSecretUpdates {
    #[serde(default)]
    pub basic_auth: SecretUpdate,
    #[serde(default)]
    pub bearer_token: SecretUpdate,
    #[serde(default)]
    pub verify_webhook: SecretUpdate,
}

impl fmt::Debug for TargetSecretUpdates {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TargetSecretUpdates")
            .field("basic_auth", &self.basic_auth)
            .field("bearer_token", &self.bearer_token)
            .field("verify_webhook", &self.verify_webhook)
            .finish()
    }
}

/// Non-secret policy fields stored in `state.json` inside [`SavedTarget`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTargetPolicy {
    #[serde(default)]
    pub allow_cidrs: Vec<String>,
    #[serde(default)]
    pub deny_cidrs: Vec<String>,
    #[serde(default)]
    pub allow_presets: Vec<String>,
    #[serde(default)]
    pub email_auth: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit_rpm: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_payload_bytes: Option<u64>,
}

impl SavedTargetPolicy {
    /// Hydrates a full [`TunnelPolicyConfig`] by combining non-secret rules with isolated secrets.
    #[must_use]
    pub fn to_policy_config(&self, secrets: &SavedTargetSecrets) -> TunnelPolicyConfig {
        TunnelPolicyConfig {
            allow_cidrs: self.allow_cidrs.clone(),
            deny_cidrs: self.deny_cidrs.clone(),
            allow_presets: self.allow_presets.clone(),
            basic_auth: secrets.basic_auth.clone(),
            bearer_token: secrets.bearer_token.clone(),
            email_auth: self.email_auth.clone(),
            verify_webhook: secrets.verify_webhook.clone(),
            rate_limit_rpm: self.rate_limit_rpm,
            max_payload_bytes: self.max_payload_bytes,
        }
    }

    /// Extracts only the non-secret fields from a [`TunnelPolicyConfig`].
    #[must_use]
    pub fn from_policy_config(policy: &TunnelPolicyConfig) -> Self {
        Self {
            allow_cidrs: policy.allow_cidrs.clone(),
            deny_cidrs: policy.deny_cidrs.clone(),
            allow_presets: policy.allow_presets.clone(),
            email_auth: policy.email_auth.clone(),
            rate_limit_rpm: policy.rate_limit_rpm,
            max_payload_bytes: policy.max_payload_bytes,
        }
    }
}

/// Persistent tunnel customization stored in `telporad` `state.json` (`0o600`),
/// uniquely scoped by `(profile, workspace_id, target_key)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTarget {
    pub id: String,
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    pub kind: TargetKind,
    /// Canonical deduplication key (e.g. `https://app.telpora.test`, `http://127.0.0.1:3000`,
    /// `http://[::1]:3000`, `static:/abs/path`, `tcp://127.0.0.1:5432`).
    pub target_key: String,
    /// Display target string (URL, `host:port`, or absolute folder path).
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdomain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_port: Option<u16>,
    // HTTP forwarding options
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_header: Option<String>,
    #[serde(default)]
    pub routes: Vec<String>,
    #[serde(default)]
    pub request_headers: Vec<String>,
    #[serde(default)]
    pub response_headers: Vec<String>,
    #[serde(default)]
    pub prevent_cors: bool,
    #[serde(default)]
    pub no_vite: bool,
    #[serde(default)]
    pub no_inbox_replay: bool,
    // Static folder options
    #[serde(default)]
    pub spa: bool,
    #[serde(default)]
    pub dir_listing: bool,
    // Non-secret policies + safe secret presence flags
    #[serde(default)]
    pub policy: SavedTargetPolicy,
    #[serde(default)]
    pub secrets: SavedSecretFlags,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at_ms: Option<i64>,
}

impl SavedTarget {
    /// Returns a concise human-readable summary of applied customizations (for CLI notices).
    #[must_use]
    pub fn summary_tags(&self) -> Vec<String> {
        let mut tags = Vec::new();
        if let Some(ref d) = self.domain {
            tags.push(format!("domain={d}"));
        } else if let Some(ref s) = self.subdomain {
            tags.push(format!("subdomain={s}"));
        }
        if let Some(ref r) = self.region {
            tags.push(format!("region={r}"));
        }
        if let Some(p) = self.remote_port {
            tags.push(format!("remote_port={p}"));
        }
        if self.prevent_cors {
            tags.push("prevent_cors".to_owned());
        }
        if !self.routes.is_empty() {
            tags.push(format!("routes={}", self.routes.len()));
        }
        if !self.request_headers.is_empty() || !self.response_headers.is_empty() {
            tags.push(format!(
                "headers={}",
                self.request_headers.len() + self.response_headers.len()
            ));
        }
        if self.secrets.has_basic_auth {
            tags.push("basic_auth".to_owned());
        }
        if self.secrets.has_bearer_token {
            tags.push("bearer_token".to_owned());
        }
        if self.secrets.has_verify_webhook {
            tags.push("verify_webhook".to_owned());
        }
        if !self.policy.allow_cidrs.is_empty() {
            tags.push(format!("allow_cidrs={}", self.policy.allow_cidrs.len()));
        }
        if !self.policy.deny_cidrs.is_empty() {
            tags.push(format!("deny_cidrs={}", self.policy.deny_cidrs.len()));
        }
        if !self.policy.email_auth.is_empty() {
            tags.push("email_auth".to_owned());
        }
        if let Some(rpm) = self.policy.rate_limit_rpm {
            tags.push(format!("rate_limit={rpm}/m"));
        }
        if self.kind == TargetKind::Static {
            if self.spa {
                tags.push("spa".to_owned());
            }
            if self.dir_listing {
                tags.push("dir_listing".to_owned());
            }
        }
        tags
    }
}

/// Computes the canonical deduplication key for a target:
/// - **HTTP:** normalizes `localhost` -> `127.0.0.1` (and bare port `"3000"` -> `http://127.0.0.1:3000`),
///   keeps `[::1]` strictly distinct (`http://[::1]:3000`), lowercases scheme + host, omits default ports (`80`/`443`).
/// - **Static:** canonicalizes the directory path (`static:<canonical_path>`).
/// - **TCP:** normalizes `localhost` -> `127.0.0.1` (and bare port `"5432"` -> `tcp://127.0.0.1:5432`),
///   keeps `[::1]` strictly distinct (`tcp://[::1]:5432`).
pub fn canonical_target_key(kind: TargetKind, raw_target: &str) -> Result<String, String> {
    let trimmed = raw_target.trim();
    if trimmed.is_empty() {
        return Err("target must not be empty".to_owned());
    }

    match kind {
        TargetKind::Static => {
            let abs = crate::clean_canonical(PathBuf::from(trimmed));
            Ok(format!("static:{}", abs.display()))
        }
        TargetKind::Http => {
            if let Ok(port) = trimmed.parse::<u16>() {
                if port == 0 {
                    return Err("port must be >= 1".to_owned());
                }
                return Ok(format!("http://127.0.0.1:{port}"));
            }
            let parsed = LocalTarget::parse(trimmed, false)?;
            let host_lower = parsed
                .host
                .trim()
                .trim_end_matches('.')
                .to_ascii_lowercase();
            let normalized_host = if host_lower == "localhost" {
                "127.0.0.1".to_owned()
            } else {
                host_lower
            };
            let host_fmt = if normalized_host.contains(':') && !normalized_host.starts_with('[') {
                format!("[{normalized_host}]")
            } else {
                normalized_host
            };
            let default_port = if parsed.scheme == "https" { 443 } else { 80 };
            if parsed.port == default_port {
                Ok(format!("{}://{host_fmt}", parsed.scheme))
            } else {
                Ok(format!("{}://{host_fmt}:{}", parsed.scheme, parsed.port))
            }
        }
        TargetKind::Tcp => {
            if let Ok(port) = trimmed.parse::<u16>() {
                if port == 0 {
                    return Err("port must be >= 1".to_owned());
                }
                return Ok(format!("tcp://127.0.0.1:{port}"));
            }
            let stripped = trimmed.strip_prefix("tcp://").unwrap_or(trimmed);
            let parsed = Url::parse(&format!("tcp://{stripped}"))
                .map_err(|e| format!("invalid tcp target '{trimmed}': {e}"))?;
            let host = parsed
                .host_str()
                .ok_or_else(|| format!("tcp target '{trimmed}' is missing host"))?
                .trim_end_matches('.')
                .to_ascii_lowercase();
            let port = parsed
                .port()
                .ok_or_else(|| format!("tcp target '{trimmed}' is missing port"))?;
            let normalized_host = if host == "localhost" {
                "127.0.0.1".to_owned()
            } else {
                host
            };
            let host_fmt = if normalized_host.contains(':') && !normalized_host.starts_with('[') {
                format!("[{normalized_host}]")
            } else {
                normalized_host
            };
            Ok(format!("tcp://{host_fmt}:{port}"))
        }
    }
}

/// Applies tri-state [`TargetSecretUpdates`] onto existing [`SavedTargetSecrets`],
/// validating the syntax of any newly set secrets before persisting.
pub fn apply_secret_updates(
    existing: &SavedTargetSecrets,
    updates: &TargetSecretUpdates,
) -> Result<SavedTargetSecrets, String> {
    let basic_auth = match &updates.basic_auth {
        SecretUpdate::Keep => existing.basic_auth.clone(),
        SecretUpdate::Clear => None,
        SecretUpdate::Set(val) => {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                None
            } else {
                let (user, pass) = trimmed
                    .split_once(':')
                    .ok_or_else(|| "basic_auth must use 'username:password' format".to_owned())?;
                if user.trim().is_empty() || pass.is_empty() {
                    return Err("basic_auth username and password must not be empty".to_owned());
                }
                Some(trimmed.to_owned())
            }
        }
    };

    let bearer_token = match &updates.bearer_token {
        SecretUpdate::Keep => existing.bearer_token.clone(),
        SecretUpdate::Clear => None,
        SecretUpdate::Set(val) => {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
    };

    let verify_webhook = match &updates.verify_webhook {
        SecretUpdate::Keep => existing.verify_webhook.clone(),
        SecretUpdate::Clear => None,
        SecretUpdate::Set(val) => {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                None
            } else {
                let _ = parse_webhook_hmac(trimmed)?;
                Some(trimmed.to_owned())
            }
        }
    };

    Ok(SavedTargetSecrets {
        basic_auth,
        bearer_token,
        verify_webhook,
    })
}

/// Validates structural invariants of a [`SavedTarget`] before persisting.
pub fn validate_saved_target(target: &SavedTarget) -> Result<(), String> {
    let _ = canonical_target_key(target.kind, &target.target)?;
    for route in &target.routes {
        let _ = parse_route_pair(route)?;
    }
    for hdr in &target.request_headers {
        let _ = parse_header_pair(hdr)?;
    }
    for hdr in &target.response_headers {
        let _ = parse_header_pair(hdr)?;
    }
    Ok(())
}

/// Fail-closed edition capability guard: if a saved target carries Cloud-only policies
/// or a pinned region while running against an `Edition::Server` profile, fail with an
/// explicit error instead of silently dropping protection and exposing the service.
pub fn validate_target_for_edition(
    edition: Edition,
    region: Option<&str>,
    policy: &TunnelPolicyConfig,
) -> Result<(), String> {
    if edition != Edition::Server {
        return Ok(());
    }
    if let Some(r) = region
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
    {
        return Err(format!(
            "saved target requires pinned region '{r}', which is not supported on self-hosted server profiles"
        ));
    }
    if !policy.email_auth.is_empty() {
        return Err(
            "saved target requires email_auth policy, which is not supported on self-hosted server profiles (refusing to start without protection)"
                .to_owned(),
        );
    }
    if !policy.allow_presets.is_empty() {
        return Err(
            "saved target requires allow_presets policy, which is not supported on self-hosted server profiles (refusing to start without protection)"
                .to_owned(),
        );
    }
    if policy.rate_limit_rpm.is_some() {
        return Err(
            "saved target requires rate_limit_rpm policy, which is not supported on self-hosted server profiles (refusing to start without protection)"
                .to_owned(),
        );
    }
    if policy.max_payload_bytes.is_some() {
        return Err(
            "saved target requires max_payload_bytes policy, which is not supported on self-hosted server profiles (refusing to start without protection)"
                .to_owned(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_key_normalizes_localhost_to_ipv4_and_keeps_ipv6_distinct() {
        assert_eq!(
            canonical_target_key(TargetKind::Http, "3000").unwrap(),
            "http://127.0.0.1:3000"
        );
        assert_eq!(
            canonical_target_key(TargetKind::Http, "http://localhost:3000/").unwrap(),
            "http://127.0.0.1:3000"
        );
        assert_eq!(
            canonical_target_key(TargetKind::Http, "127.0.0.1:3000").unwrap(),
            "http://127.0.0.1:3000"
        );
        // [::1] MUST stay strictly distinct from 127.0.0.1
        assert_eq!(
            canonical_target_key(TargetKind::Http, "http://[::1]:3000").unwrap(),
            "http://[::1]:3000"
        );
        assert_ne!(
            canonical_target_key(TargetKind::Http, "http://127.0.0.1:3000").unwrap(),
            canonical_target_key(TargetKind::Http, "http://[::1]:3000").unwrap()
        );
        assert_eq!(
            canonical_target_key(TargetKind::Http, "https://APP.TELPORA.TEST:443/").unwrap(),
            "https://app.telpora.test"
        );
        assert_eq!(
            canonical_target_key(TargetKind::Tcp, "5432").unwrap(),
            "tcp://127.0.0.1:5432"
        );
        assert_eq!(
            canonical_target_key(TargetKind::Tcp, "localhost:5432").unwrap(),
            "tcp://127.0.0.1:5432"
        );
        assert_eq!(
            canonical_target_key(TargetKind::Tcp, "[::1]:5432").unwrap(),
            "tcp://[::1]:5432"
        );
    }

    #[test]
    fn secret_structs_redact_plaintext_in_debug_and_extract_safe_flags() {
        let secrets = SavedTargetSecrets {
            basic_auth: Some("admin:super_secret_pw".to_owned()),
            bearer_token: Some("tok_live_secret_999".to_owned()),
            verify_webhook: Some("stripe:whsec_secret_123".to_owned()),
        };
        let dbg = format!("{secrets:?}");
        assert!(!dbg.contains("super_secret_pw"));
        assert!(!dbg.contains("tok_live_secret_999"));
        assert!(!dbg.contains("whsec_secret_123"));
        assert!(dbg.contains("[REDACTED]"));

        let flags = secrets.to_flags();
        assert!(flags.has_basic_auth);
        assert_eq!(flags.basic_auth_username.as_deref(), Some("admin"));
        assert!(flags.has_bearer_token);
        assert!(flags.has_verify_webhook);
        assert_eq!(flags.verify_webhook_provider.as_deref(), Some("stripe"));

        let updates = TargetSecretUpdates {
            basic_auth: SecretUpdate::Keep,
            bearer_token: SecretUpdate::Clear,
            verify_webhook: SecretUpdate::Set("github:gh_secret_456".to_owned()),
        };
        let upd_dbg = format!("{updates:?}");
        assert!(!upd_dbg.contains("gh_secret_456"));

        let next = apply_secret_updates(&secrets, &updates).unwrap();
        assert_eq!(next.basic_auth.as_deref(), Some("admin:super_secret_pw"));
        assert_eq!(next.bearer_token, None);
        assert_eq!(next.verify_webhook.as_deref(), Some("github:gh_secret_456"));
    }

    #[test]
    fn validate_target_for_edition_fails_closed_on_server_profiles() {
        let mut policy = TunnelPolicyConfig::default();
        assert!(validate_target_for_edition(Edition::Server, None, &policy).is_ok());

        policy.email_auth = vec!["@acme.com".to_owned()];
        assert!(validate_target_for_edition(Edition::Server, None, &policy).is_err());
        assert!(validate_target_for_edition(Edition::Cloud, None, &policy).is_ok());

        policy.email_auth.clear();
        policy.rate_limit_rpm = Some(60);
        assert!(validate_target_for_edition(Edition::Server, None, &policy).is_err());

        policy.rate_limit_rpm = None;
        assert!(validate_target_for_edition(Edition::Server, Some("us-east"), &policy).is_err());
        assert!(validate_target_for_edition(Edition::Server, Some("auto"), &policy).is_ok());
    }
}
