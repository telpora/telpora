//! `telpora.toml` multi-stack project configuration schema, parser, validator, and formatter.
//!
//! Note: Per D14, editing `telpora.toml` can NEVER unlock a hard-blocked MCP sensitive port.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use telpora_protocol::{BasicAuth, Hmac, HmacAlgorithm, Policy};

/// Root `telpora.toml` multi-stack project configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Project-wide local proxy behavior defaults (`[proxy]`, D32).
    #[serde(default, skip_serializing_if = "ProxyConfig::is_default")]
    pub proxy: ProxyConfig,
    #[serde(default)]
    pub tunnels: BTreeMap<String, TunnelConfigEntry>,
}

/// Master proxy mode for local HTTP forwarding (`D32`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    /// Standard transparent proxy behavior with configurable rewrites & Inspector provenance.
    #[default]
    Smart,
    /// Forward HTTP requests/responses verbatim without injecting or rewriting headers/bodies.
    Passthrough,
}

impl ProxyMode {
    /// Parses CLI/config string (`"smart"` | `"passthrough"`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "smart" => Ok(Self::Smart),
            "passthrough" => Ok(Self::Passthrough),
            other => Err(format!(
                "invalid proxy.mode '{other}'; expected 'smart' or 'passthrough'"
            )),
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Smart => "smart",
            Self::Passthrough => "passthrough",
        }
    }
}

/// Local upstream HTTPS resolution mode for bare hostnames (`D32`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalHttpsMode {
    /// Upgrade bare hostnames to `https://` only when cert + `:443` + TLS/CA probe succeed.
    /// Explicit `http://` targets are never overridden.
    #[default]
    Auto,
    /// Always prefer `https://` for bare hostnames (explicit `http://` is still respected).
    Always,
    /// Never auto-upgrade bare hostnames to `https://`.
    Never,
}

impl LocalHttpsMode {
    /// Parses CLI/config string (`"auto"` | `"always"` | `"never"`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "always" => Ok(Self::Always),
            "never" => Ok(Self::Never),
            other => Err(format!(
                "invalid proxy.local_https '{other}'; expected 'auto', 'always', or 'never'"
            )),
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Always => "always",
            Self::Never => "never",
        }
    }
}

/// Resolved local proxy behavior configuration (`[proxy]`, D32).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyConfig {
    /// Master switch: `"smart"` (default) or `"passthrough"`.
    #[serde(default)]
    pub mode: ProxyMode,
    /// Local HTTPS detection for bare hostnames: `"auto"` (default) | `"always"` | `"never"`.
    #[serde(default)]
    pub local_https: LocalHttpsMode,
    /// Upgrade same-host `Location`/`Link` headers to `https://` and add `Set-Cookie: Secure`.
    #[serde(default = "default_true")]
    pub rewrite_headers: bool,
    /// Opt-in same-host `http://`/`ws://` HTML body rewrite (may break signed URLs & OAuth).
    #[serde(default)]
    pub rewrite_html: bool,
    /// Opt-in `Content-Security-Policy: upgrade-insecure-requests` injection when upstream omits CSP.
    #[serde(default)]
    pub upgrade_insecure: bool,
    /// Emit once-per-project dismissible mixed-content fix warnings.
    #[serde(default = "default_true")]
    pub warnings: bool,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            mode: ProxyMode::Smart,
            local_https: LocalHttpsMode::Auto,
            rewrite_headers: true,
            rewrite_html: false,
            upgrade_insecure: false,
            warnings: true,
        }
    }
}

impl ProxyConfig {
    /// Returns `true` when all fields match [`Self::default()`].
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Merges a partial [`ProxyConfigOverride`] on top of `self`.
    #[must_use]
    pub fn apply_override(&self, ov: &ProxyConfigOverride) -> Self {
        Self {
            mode: ov.mode.unwrap_or(self.mode),
            local_https: ov.local_https.unwrap_or(self.local_https),
            rewrite_headers: ov.rewrite_headers.unwrap_or(self.rewrite_headers),
            rewrite_html: ov.rewrite_html.unwrap_or(self.rewrite_html),
            upgrade_insecure: ov.upgrade_insecure.unwrap_or(self.upgrade_insecure),
            warnings: ov.warnings.unwrap_or(self.warnings),
        }
    }

    /// Resolves effective proxy config with strict precedence:
    /// `CLI overrides > tunnel [tunnels.<name>.proxy] > project [proxy] > defaults`.
    #[must_use]
    pub fn resolve(
        project: &Self,
        tunnel: Option<&ProxyConfigOverride>,
        cli: Option<&ProxyConfigOverride>,
    ) -> Self {
        let mut effective = project.clone();
        if let Some(t) = tunnel {
            effective = effective.apply_override(t);
        }
        if let Some(c) = cli {
            effective = effective.apply_override(c);
        }
        effective
    }
}

/// Strictly partial proxy override where every field is `Option<T>` (`[tunnels.<name>.proxy]` & CLI).
/// Setting a single field inherits all other fields from `[proxy]` without clobbering them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyConfigOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ProxyMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_https: Option<LocalHttpsMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewrite_headers: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewrite_html: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_insecure: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warnings: Option<bool>,
}

impl ProxyConfigOverride {
    /// Returns `true` when no override field is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mode.is_none()
            && self.local_https.is_none()
            && self.rewrite_headers.is_none()
            && self.rewrite_html.is_none()
            && self.upgrade_insecure.is_none()
            && self.warnings.is_none()
    }
}

/// A single tunnel entry inside `[tunnels.<key>]` in `telpora.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelConfigEntry {
    /// `"http"` (default) or `"tcp"`.
    #[serde(default = "default_kind")]
    pub kind: String,
    /// Local port, URL, hostname, or static directory path (e.g. `"3000"`, `"./dist"`, `"127.0.0.1:5432"`).
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdomain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Optional static remote TCP port (when `kind = "tcp"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Optional host header mode: `"rewrite"`, `"preserve"`, or custom hostname.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_header: Option<String>,
    /// Static directory SPA fallback (`index.html`).
    #[serde(default)]
    pub spa: bool,
    /// Static directory HTML listing when `index.html` is absent.
    #[serde(default)]
    pub dir_listing: bool,
    /// Add permissive CORS headers & handle preflight OPTIONS locally.
    #[serde(default)]
    pub prevent_cors: bool,
    /// Optional environment variable name used when exporting running stack URLs (`Copy .env`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_key: Option<String>,
    /// Auto-replay queued Cloud Webhook Inbox deliveries on connect (Cloud only).
    #[serde(default = "default_true")]
    pub replay_inbox: bool,
    /// Path-prefix route overrides (`[{ prefix = "/api", target = "127.0.0.1:8000" }]`).
    #[serde(default)]
    pub routes: Vec<PathRouteConfig>,
    /// Custom request/response headers injected by the local forwarder.
    #[serde(default)]
    pub headers: TunnelHeadersConfig,
    /// Edge policy configuration attached to this tunnel.
    #[serde(default)]
    pub policy: TunnelPolicyConfig,
    /// Optional per-tunnel partial proxy overrides (`[tunnels.<name>.proxy]`, D32).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxyConfigOverride>,
}

fn default_kind() -> String {
    "http".to_owned()
}

fn default_true() -> bool {
    true
}

/// Path-prefix route mapping inside a `telpora.toml` HTTP tunnel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathRouteConfig {
    pub prefix: String,
    pub target: String,
}

/// Custom request/response headers for a `telpora.toml` tunnel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelHeadersConfig {
    #[serde(default)]
    pub request_set: BTreeMap<String, String>,
    #[serde(default)]
    pub response_set: BTreeMap<String, String>,
}

/// Edge security policies configurable per tunnel in `telpora.toml` or CLI flags.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelPolicyConfig {
    #[serde(default)]
    pub allow_cidrs: Vec<String>,
    #[serde(default)]
    pub deny_cidrs: Vec<String>,
    #[serde(default)]
    pub allow_presets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basic_auth: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bearer_token: Option<String>,
    #[serde(default)]
    pub email_auth: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_webhook: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit_rpm: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_payload_bytes: Option<u64>,
}

impl std::fmt::Debug for TunnelPolicyConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TunnelPolicyConfig")
            .field("allow_cidrs", &self.allow_cidrs)
            .field("deny_cidrs", &self.deny_cidrs)
            .field("allow_presets", &self.allow_presets)
            .field(
                "basic_auth",
                &self.basic_auth.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "bearer_token",
                &self.bearer_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("email_auth", &self.email_auth)
            .field(
                "verify_webhook",
                &self.verify_webhook.as_ref().map(|_| "[REDACTED]"),
            )
            .field("rate_limit_rpm", &self.rate_limit_rpm)
            .field("max_payload_bytes", &self.max_payload_bytes)
            .finish()
    }
}

impl TunnelPolicyConfig {
    /// Returns `true` if any strictly Cloud-only policy option is configured.
    #[must_use]
    pub fn has_cloud_only_fields(&self) -> bool {
        !self.allow_presets.is_empty() || !self.email_auth.is_empty()
    }

    /// Converts public fields into a wire [`Policy`] (hashing Basic Auth password with SHA-256).
    pub fn to_public_policy(&self) -> Result<Option<Policy>, String> {
        let basic_auth = match &self.basic_auth {
            Some(raw) if !raw.trim().is_empty() => {
                let (user, pass) = raw
                    .split_once(':')
                    .ok_or_else(|| "basic_auth must use 'username:password' format".to_owned())?;
                if user.trim().is_empty() || pass.is_empty() {
                    return Err("basic_auth username and password must not be empty".to_owned());
                }
                Some(BasicAuth {
                    username: user.trim().to_owned(),
                    password_sha256: hex::encode(Sha256::digest(pass.as_bytes())),
                })
            }
            _ => None,
        };

        let bearer_token = self
            .bearer_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let hmac = match &self.verify_webhook {
            Some(raw) if !raw.trim().is_empty() => Some(parse_webhook_hmac(raw)?),
            _ => None,
        };

        let policy = Policy {
            basic_auth,
            bearer_token,
            ip_allow: self.allow_cidrs.clone(),
            ip_deny: self.deny_cidrs.clone(),
            hmac,
        };

        if policy.is_empty() {
            Ok(None)
        } else {
            Ok(Some(policy))
        }
    }

    /// Builds an optional opaque JSON string for Cloud-only route policy options.
    #[must_use]
    pub fn to_cloud_extra_json(&self, replay_inbox: bool) -> Option<String> {
        let mut obj = serde_json::Map::new();
        if !self.allow_presets.is_empty() {
            obj.insert(
                "allow_presets".to_owned(),
                serde_json::json!(self.allow_presets),
            );
        }
        if !self.email_auth.is_empty() {
            obj.insert("email_auth".to_owned(), serde_json::json!(self.email_auth));
        }
        if let Some(rpm) = self.rate_limit_rpm {
            obj.insert("rate_limit_rpm".to_owned(), serde_json::json!(rpm));
        }
        if let Some(max_bytes) = self.max_payload_bytes {
            obj.insert("max_payload_bytes".to_owned(), serde_json::json!(max_bytes));
        }
        if !replay_inbox {
            obj.insert("replay_inbox".to_owned(), serde_json::json!(false));
        }
        if obj.is_empty() {
            None
        } else {
            serde_json::to_string(&serde_json::Value::Object(obj)).ok()
        }
    }
}

/// Parses `--verify-webhook <provider>:<secret>` into a canonical [`Hmac`] policy.
pub fn parse_webhook_hmac(raw: &str) -> Result<Hmac, String> {
    let (provider, secret) = raw
        .split_once(':')
        .ok_or_else(|| "verify_webhook must use '<provider>:<secret>' format".to_owned())?;
    let secret = secret.trim();
    if secret.is_empty() {
        return Err("verify_webhook secret must not be empty".to_owned());
    }
    let provider_lower = provider.trim().to_ascii_lowercase();
    let (header, prefix) = match provider_lower.as_str() {
        "github" => ("x-hub-signature-256", Some("sha256=")),
        "stripe" => ("stripe-signature", None),
        "shopify" => ("x-shopify-hmac-sha256", None),
        "polar" => ("webhook-signature", None),
        "dodo" => ("dodo-signature", None),
        "slack" => ("x-slack-signature", Some("v0=")),
        "linear" => ("linear-signature", None),
        custom if !custom.is_empty() => (custom, None),
        _ => return Err("verify_webhook provider/header must not be empty".to_owned()),
    };
    Ok(Hmac {
        header: header.to_owned(),
        secret: secret.to_owned(),
        algorithm: HmacAlgorithm::Sha256,
        prefix: prefix.map(str::to_owned),
    })
}

impl ProjectConfig {
    /// Loads and validates a `telpora.toml` file from disk.
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed reading {}: {e}", path.display()))?;
        Self::parse_toml(&raw)
    }

    /// Parses and validates a raw `telpora.toml` string.
    pub fn parse_toml(raw: &str) -> Result<Self, String> {
        let cfg: Self = toml::from_str(raw).map_err(|e| format!("invalid telpora.toml: {e}"))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Serializes this configuration back into pretty TOML.
    pub fn to_toml_string(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|e| format!("failed formatting telpora.toml: {e}"))
    }

    /// Validates that a preset TOML parses cleanly and contains ZERO plaintext secrets in
    /// `basic_auth`, `bearer_token`, or `verify_webhook` (`${ENV_VAR}` placeholders only, D20).
    pub fn parse_preset_toml(raw: &str) -> Result<Self, String> {
        let cfg: Self = toml::from_str(raw).map_err(|e| format!("invalid telpora.toml: {e}"))?;
        cfg.validate_structure()?;
        for (key, t) in &cfg.tunnels {
            validate_policy_fields(&t.policy, Some(key), true)?;
        }
        Ok(cfg)
    }

    fn validate_structure(&self) -> Result<(), String> {
        if self.tunnels.is_empty() {
            return Err("telpora.toml must define at least one [tunnels.<name>] entry".to_owned());
        }
        for (key, t) in &self.tunnels {
            if key.trim().is_empty() {
                return Err("tunnel key must not be empty".to_owned());
            }
            if t.target.trim().is_empty() {
                return Err(format!("tunnels.{key}.target must not be empty"));
            }
            let kind = t.kind.trim().to_ascii_lowercase();
            if kind != "http" && kind != "tcp" {
                return Err(format!(
                    "tunnels.{key}.kind must be 'http' or 'tcp', got '{}'",
                    t.kind
                ));
            }
            for (idx, r) in t.routes.iter().enumerate() {
                if !r.prefix.trim().starts_with('/') {
                    return Err(format!(
                        "tunnels.{key}.routes[{idx}].prefix must start with '/'"
                    ));
                }
                if r.target.trim().is_empty() {
                    return Err(format!(
                        "tunnels.{key}.routes[{idx}].target must not be empty"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Validates all tunnel entries in this project configuration.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_structure()?;
        for (key, t) in &self.tunnels {
            validate_policy_fields(&t.policy, Some(key), false)?;
            let _ = t.policy.to_public_policy()?;
        }
        Ok(())
    }
}

/// Validates an IPv4/IPv6 CIDR or bare IP address, matching `telpora-edge` policy evaluation.
pub fn validate_cidr(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("CIDR/IP entry must not be empty".to_owned());
    }
    if let Some((ip_part, prefix_part)) = trimmed.split_once('/') {
        let ip: std::net::IpAddr = ip_part
            .parse()
            .map_err(|_| format!("invalid IP address in CIDR '{trimmed}'"))?;
        let prefix: u8 = prefix_part
            .parse()
            .map_err(|_| format!("invalid CIDR prefix length in '{trimmed}'"))?;
        let max_prefix = match ip {
            std::net::IpAddr::V4(_) => 32,
            std::net::IpAddr::V6(_) => 128,
        };
        if prefix > max_prefix {
            return Err(format!(
                "CIDR prefix '/{prefix}' exceeds maximum '/{max_prefix}' for '{trimmed}'"
            ));
        }
        Ok(())
    } else {
        trimmed
            .parse::<std::net::IpAddr>()
            .map(|_| ())
            .map_err(|_| format!("invalid IP or CIDR '{trimmed}' (expected e.g. '203.0.113.0/24')"))
    }
}

/// Returns `true` iff the entire value is a strict `${ENV_VAR}` placeholder (`[A-Z0-9_]+`).
#[must_use]
pub fn is_env_placeholder(raw: &str) -> bool {
    let Some(inner) = raw.strip_prefix("${").and_then(|s| s.strip_suffix('}')) else {
        return false;
    };
    !inner.is_empty()
        && inner
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Validates `basic_auth` (`username:password`, or `user:${ENV_VAR}` / `${ENV_VAR}` in preset mode).
/// Returns `Ok(Some(warning))` when a stack `telpora.toml` embeds a plaintext password.
pub fn validate_basic_auth_value(
    raw: &str,
    preset_mode: bool,
) -> Result<Option<&'static str>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if is_env_placeholder(trimmed) {
        return Ok(None);
    }
    let (user, pass) = trimmed
        .split_once(':')
        .ok_or_else(|| "basic_auth must use 'username:password' format".to_owned())?;
    if user.trim().is_empty() || pass.is_empty() {
        return Err("basic_auth username and password must not be empty".to_owned());
    }
    if is_env_placeholder(pass.trim()) {
        return Ok(None);
    }
    if preset_mode {
        return Err(
            "basic_auth contains a plaintext secret; presets must use user:${ENV_VAR} or ${ENV_VAR} placeholders"
                .to_owned(),
        );
    }
    Ok(Some(
        "basic_auth contains a plaintext password; consider using user:${ENV_VAR} if this file is committed to git",
    ))
}

/// Validates `bearer_token` (strict `${ENV_VAR}` in preset mode; warns on plaintext in stack mode).
pub fn validate_bearer_token_value(
    raw: &str,
    preset_mode: bool,
) -> Result<Option<&'static str>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if is_env_placeholder(trimmed) {
        return Ok(None);
    }
    if preset_mode {
        return Err(
            "bearer_token contains a plaintext secret; presets must use ${ENV_VAR} placeholders"
                .to_owned(),
        );
    }
    Ok(Some(
        "bearer_token contains a plaintext secret; consider using ${ENV_VAR} if this file is committed to git",
    ))
}

/// Validates `verify_webhook` (`<provider>:<secret>`, or `<provider>:${ENV_VAR}` in preset mode).
pub fn validate_verify_webhook_value(
    raw: &str,
    preset_mode: bool,
) -> Result<Option<&'static str>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let (prov, sec) = trimmed
        .split_once(':')
        .ok_or_else(|| "verify_webhook must use '<provider>:<secret>' format".to_owned())?;
    if prov.trim().is_empty() {
        return Err("verify_webhook provider/header must not be empty".to_owned());
    }
    if sec.trim().is_empty() {
        return Err("verify_webhook secret must not be empty".to_owned());
    }
    if is_env_placeholder(sec.trim()) {
        return Ok(None);
    }
    if preset_mode {
        return Err(
            "verify_webhook contains a plaintext secret; presets must use provider:${ENV_VAR} placeholders"
                .to_owned(),
        );
    }
    Ok(Some(
        "verify_webhook contains a plaintext secret; consider using provider:${ENV_VAR} if this file is committed to git",
    ))
}

/// Shared policy validator used by both runtime `ProjectConfig` loading and `toml_lint`.
pub fn validate_policy_fields(
    policy: &TunnelPolicyConfig,
    tunnel_key: Option<&str>,
    preset_mode: bool,
) -> Result<(), String> {
    let prefix = tunnel_key
        .map(|k| format!("tunnels.{k}.policy."))
        .unwrap_or_default();
    for cidr in &policy.allow_cidrs {
        validate_cidr(cidr).map_err(|e| format!("{prefix}allow_cidrs: {e}"))?;
    }
    for cidr in &policy.deny_cidrs {
        validate_cidr(cidr).map_err(|e| format!("{prefix}deny_cidrs: {e}"))?;
    }
    if let Some(rpm) = policy.rate_limit_rpm
        && rpm == 0
    {
        return Err(format!("{prefix}rate_limit_rpm must be >= 1"));
    }
    if let Some(max_bytes) = policy.max_payload_bytes
        && max_bytes == 0
    {
        return Err(format!("{prefix}max_payload_bytes must be >= 1"));
    }
    if let Some(raw) = policy.basic_auth.as_deref() {
        validate_basic_auth_value(raw, preset_mode)
            .map_err(|e| format!("{prefix}basic_auth: {e}"))?;
    }
    if let Some(raw) = policy.bearer_token.as_deref() {
        validate_bearer_token_value(raw, preset_mode)
            .map_err(|e| format!("{prefix}bearer_token: {e}"))?;
    }
    if let Some(raw) = policy.verify_webhook.as_deref() {
        validate_verify_webhook_value(raw, preset_mode)
            .map_err(|e| format!("{prefix}verify_webhook: {e}"))?;
    }
    Ok(())
}
