//! Reusable local MCP security guardrails (`clients.md §4.1`):
//! - Strict `127.0.0.1` / `localhost` target allow-only (blocks LAN, RFC1918, link-local, metadata).
//! - Hard-blocked sensitive local ports (`22, 2375, 2376, 3306, 5432, 6379, 9200, 27017`).
//! - Non-self-service user-level port allowlist requiring explicit out-of-band human confirmation
//!   (editing a project's `telpora.toml` can NEVER unlock a blocked port).
//! - Local `tlp_mcp_` privilege ceiling enforcement + official MCP `ToolAnnotations`.

use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use telpora_protocol::{Edition, TokenPrefix};

use crate::profile::CONFIG_DIR_NAME;
use crate::{Error, Result};

/// Default auto-close TTL (30 minutes) for agent-opened tunnels.
pub const DEFAULT_MCP_TUNNEL_TTL_SECS: u64 = 1800;

/// Sensitive local ports hard-blocked by default for MCP `open_tunnel`.
pub const HARD_BLOCKED_PORTS: &[u16] = &[
    22,    // SSH
    2375,  // Docker daemon (unencrypted)
    2376,  // Docker daemon (TLS)
    3306,  // MySQL / MariaDB
    5432,  // PostgreSQL
    6379,  // Redis
    9200,  // Elasticsearch
    27017, // MongoDB
];

/// Maximum local privilege ceiling allowed for `telpora mcp` sessions across both `cloud` and
/// self-hosted `server` profiles.
pub const MCP_ALLOWED_SCOPES: &[&str] = &[
    "tunnel:http",
    "inspector:read",
    "inspector:replay",
    "tunnels:read",
    "inbox:read",
    "traces:read",
    "traces:share",
];

const ALLOWLIST_FILE_NAME: &str = "mcp-allowlist.toml";

/// Official MCP `ToolAnnotations` metadata declared on every Telpora MCP tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolAnnotations {
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub open_world_hint: bool,
}

/// Validates that an MCP `open_tunnel` target strictly points to `127.0.0.1` or `localhost`.
///
/// Explicitly rejects LAN/RFC1918 (`10/8`, `172.16/12`, `192.168/16`), link-local / cloud metadata
/// (`169.254/16`), wildcard (`0.0.0.0`), IPv6 non-loopback, public IPs, and non-localhost hostnames.
pub fn validate_mcp_target(target: &str) -> Result<SocketAddr> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err(Error::McpPolicy("target must not be empty".into()));
    }
    if trimmed.contains("://") || trimmed.contains('/') || trimmed.contains('@') {
        return Err(Error::McpPolicy(
            "MCP target must be '127.0.0.1:<port>' or 'localhost:<port>' (no URL scheme or path)"
                .into(),
        ));
    }

    // Reject bracketed IPv6 or arbitrary hostnames cleanly.
    let (host, port_str) = trimmed.rsplit_once(':').ok_or_else(|| {
        Error::McpPolicy(format!(
            "target '{trimmed}' must include an explicit :<port>"
        ))
    })?;

    if host.contains('[') || host.contains(']') {
        return Err(Error::McpPolicy(format!(
            "target host '{host}' is not permitted; only 127.0.0.1 or localhost is allowed"
        )));
    }

    let port: u16 = port_str
        .parse()
        .map_err(|_| Error::McpPolicy(format!("invalid port '{port_str}'")))?;
    if port == 0 {
        return Err(Error::McpPolicy("port 0 is not permitted".into()));
    }

    let host_lower = host.to_ascii_lowercase();
    if host_lower == "localhost" {
        return Ok(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
    }

    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if ip == IpAddr::V4(Ipv4Addr::LOCALHOST) {
            return Ok(SocketAddr::new(ip, port));
        }
        return Err(Error::McpPolicy(format!(
            "non-localhost IP '{ip}' is forbidden for MCP tunnels (only 127.0.0.1/localhost allowed)"
        )));
    }

    Err(Error::McpPolicy(format!(
        "target host '{host}' is forbidden for MCP tunnels (only 127.0.0.1/localhost allowed)"
    )))
}

/// Returns `true` if `port` is in the default sensitive hard-block list.
#[must_use]
pub fn is_hard_blocked_port(port: u16) -> bool {
    HARD_BLOCKED_PORTS.contains(&port)
}

/// A single out-of-band human-confirmed override for an otherwise hard-blocked local port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortAllowlistEntry {
    pub port: u16,
    pub reason: String,
    pub confirmed_by: String,
    pub confirmed_at_unix: i64,
    /// Hex-encoded SHA-256 confirmation digest bound to an out-of-band user secret
    /// (held outside project workspaces so editing files on disk cannot forge approval).
    pub confirmation_digest: String,
}

impl PortAllowlistEntry {
    /// Computes the canonical out-of-band confirmation digest for this override entry.
    #[must_use]
    pub fn compute_digest(
        port: u16,
        reason: &str,
        confirmed_by: &str,
        confirmed_at_unix: i64,
        out_of_band_secret: &[u8],
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"telpora-mcp-port-override-v1:");
        hasher.update(port.to_be_bytes());
        hasher.update(b":");
        hasher.update(reason.as_bytes());
        hasher.update(b":");
        hasher.update(confirmed_by.as_bytes());
        hasher.update(b":");
        hasher.update(confirmed_at_unix.to_be_bytes());
        hasher.update(b":");
        hasher.update(out_of_band_secret);
        hex::encode(hasher.finalize())
    }

    /// Creates a freshly human-confirmed port override entry.
    #[must_use]
    pub fn confirm(
        port: u16,
        reason: impl Into<String>,
        confirmed_by: impl Into<String>,
        confirmed_at_unix: i64,
        out_of_band_secret: &[u8],
    ) -> Self {
        let reason = reason.into();
        let confirmed_by = confirmed_by.into();
        let confirmation_digest = Self::compute_digest(
            port,
            &reason,
            &confirmed_by,
            confirmed_at_unix,
            out_of_band_secret,
        );
        Self {
            port,
            reason,
            confirmed_by,
            confirmed_at_unix,
            confirmation_digest,
        }
    }

    /// Verifies that this entry carries a valid out-of-band confirmation digest (constant-time).
    #[must_use]
    pub fn verify(&self, out_of_band_secret: &[u8]) -> bool {
        if out_of_band_secret.is_empty() || self.confirmed_by.trim().is_empty() {
            return false;
        }
        let expected = Self::compute_digest(
            self.port,
            &self.reason,
            &self.confirmed_by,
            self.confirmed_at_unix,
            out_of_band_secret,
        );
        constant_time_eq(expected.as_bytes(), self.confirmation_digest.as_bytes())
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct AllowlistFile {
    #[serde(default)]
    overrides: BTreeMap<String, PortAllowlistEntry>,
}

/// User-level non-self-service MCP port allowlist (`~/.config/telpora/mcp-allowlist.toml`).
///
/// Project-level `telpora.toml` files can NEVER unlock a hard-blocked port.
#[derive(Debug)]
pub struct McpPortPolicy {
    path: PathBuf,
    entries: BTreeMap<u16, PortAllowlistEntry>,
}

impl McpPortPolicy {
    /// Returns the default user-level allowlist path outside any project workspace.
    pub fn default_path() -> Result<PathBuf> {
        let base = dirs::config_dir()
            .ok_or_else(|| Error::Io(std::io::Error::other("could not resolve OS config dir")))?;
        Ok(base.join(CONFIG_DIR_NAME).join(ALLOWLIST_FILE_NAME))
    }

    /// Loads the user-level MCP allowlist from `path` (returns empty policy if absent).
    pub fn load(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        if !path.exists() {
            return Ok(Self {
                path,
                entries: BTreeMap::new(),
            });
        }
        let raw = fs::read_to_string(&path)?;
        let parsed: AllowlistFile = toml::from_str(&raw)?;
        let mut entries = BTreeMap::new();
        for entry in parsed.overrides.into_values() {
            entries.insert(entry.port, entry);
        }
        Ok(Self { path, entries })
    }

    /// Rejects loading an allowlist from a project workspace `telpora.toml`.
    pub fn reject_project_config(path: &Path) -> Result<()> {
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("telpora.toml"))
        {
            return Err(Error::McpPolicy(
                "project telpora.toml cannot grant MCP port overrides; human out-of-band confirmation in user config is required".into(),
            ));
        }
        Ok(())
    }

    /// Saves the user-level allowlist to disk.
    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut overrides = BTreeMap::new();
        for (port, entry) in &self.entries {
            overrides.insert(port.to_string(), entry.clone());
        }
        let encoded = toml::to_string_pretty(&AllowlistFile { overrides })?;
        fs::write(&self.path, encoded)?;
        Ok(())
    }

    /// Records a human-confirmed port override into the user-level allowlist.
    pub fn add_confirmed_override(&mut self, entry: PortAllowlistEntry) {
        self.entries.insert(entry.port, entry);
    }

    /// Validates both the target address (`127.0.0.1`/`localhost` only) AND port policy.
    ///
    /// Hard-blocked ports fail unless a verified out-of-band human-confirmed override exists.
    pub fn validate_target_and_port(
        &self,
        target: &str,
        out_of_band_secret: &[u8],
    ) -> Result<SocketAddr> {
        let addr = validate_mcp_target(target)?;
        self.check_port(addr.port(), out_of_band_secret)?;
        Ok(addr)
    }

    /// Checks whether `port` is permitted under this policy.
    pub fn check_port(&self, port: u16, out_of_band_secret: &[u8]) -> Result<()> {
        if !is_hard_blocked_port(port) {
            return Ok(());
        }
        match self.entries.get(&port) {
            Some(entry) if entry.verify(out_of_band_secret) => Ok(()),
            Some(_) => Err(Error::McpPolicy(format!(
                "port {port} override failed out-of-band confirmation verification (tampered or unconfirmed)"
            ))),
            None => Err(Error::McpPolicy(format!(
                "port {port} is hard-blocked for MCP tunnels; explicit out-of-band human confirmation is required"
            ))),
        }
    }
}

/// Enforces the local `tlp_mcp_` privilege ceiling as defense-in-depth across both `cloud`
/// and self-hosted `server` profiles.
///
/// - On `Edition::Cloud`: token MUST have prefix `tlp_mcp_`.
/// - On `Edition::Server`: token MUST have prefix `tlp_mcp_` or `tlp_srv_` (never `tlp_usr_`).
/// - Every requested scope MUST lie within [`MCP_ALLOWED_SCOPES`].
pub fn enforce_mcp_privilege_ceiling(
    edition: Edition,
    token: &str,
    requested_scopes: &[String],
) -> Result<Vec<String>> {
    match (edition, TokenPrefix::detect(token)) {
        (Edition::Cloud, Some(TokenPrefix::Mcp)) => {}
        (Edition::Cloud, _) => {
            return Err(Error::McpPolicy(
                "local MCP on cloud profiles requires a dedicated 'tlp_mcp_' token".into(),
            ));
        }
        (Edition::Server, Some(TokenPrefix::Mcp | TokenPrefix::Server)) => {}
        (Edition::Server, _) => {
            return Err(Error::McpPolicy(
                "local MCP on server profiles requires a 'tlp_mcp_' or 'tlp_srv_' token".into(),
            ));
        }
    }

    let mut approved = Vec::with_capacity(requested_scopes.len());
    for scope in requested_scopes {
        if !MCP_ALLOWED_SCOPES.contains(&scope.as_str()) {
            return Err(Error::McpPolicy(format!(
                "scope '{scope}' exceeds the local tlp_mcp_ privilege ceiling"
            )));
        }
        approved.push(scope.clone());
    }
    Ok(approved)
}
