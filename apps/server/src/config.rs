//! Configuration loading for `telpora-server` (`server.toml` + `TELPORA_*` env overrides).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use ipnet::IpNet;
use serde::{Deserialize, Serialize};

use crate::Error;

/// Supported TLS operating modes (`architecture/server.md` §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TlsMode {
    /// Built-in `rustls-acme` (HTTP-01 + TLS-ALPN-01) with local `DirCache` and reusable slots.
    #[default]
    Auto,
    /// Static `cert.pem` + `key.pem` with hot reload on `SIGHUP` or file mtime change.
    Manual,
    /// Plain HTTP behind a trusted reverse proxy (Caddy/Traefik/Nginx) + `/internal/tls`.
    Proxy,
}

impl TlsMode {
    pub fn parse(raw: &str) -> Result<Self, Error> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "manual" => Ok(Self::Manual),
            "proxy" => Ok(Self::Proxy),
            other => Err(Error::Config(format!(
                "invalid tls_mode '{other}': expected auto, manual, or proxy"
            ))),
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Manual => "manual",
            Self::Proxy => "proxy",
        }
    }
}

/// Raw TOML configuration schema.
#[derive(Debug, Default, Deserialize)]
struct RawConfig {
    base_domain: Option<String>,
    data_dir: Option<PathBuf>,
    tls_mode: Option<TlsMode>,
    bind: Option<String>,
    http_bind: Option<String>,
    ephemeral_slots: Option<u16>,
    acme_email: Option<String>,
    acme_production: Option<bool>,
    cert_path: Option<PathBuf>,
    key_path: Option<PathBuf>,
    proxy_cidrs: Option<Vec<String>>,
    internal_secret: Option<String>,
    token_pepper: Option<String>,
}

/// Validated runtime configuration for `telpora-server`.
#[derive(Debug, Clone)]
pub struct Config {
    pub base_domain: String,
    pub data_dir: PathBuf,
    pub tls_mode: TlsMode,
    pub bind: SocketAddr,
    pub http_bind: Option<SocketAddr>,
    pub ephemeral_slots: u16,
    pub acme_email: Option<String>,
    pub acme_production: bool,
    pub cert_path: Option<PathBuf>,
    pub key_path: Option<PathBuf>,
    pub proxy_cidrs: Vec<IpNet>,
    pub internal_secret: Option<String>,
    pub token_pepper: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_domain: "localhost".into(),
            data_dir: PathBuf::from("./data"),
            tls_mode: TlsMode::Auto,
            bind: SocketAddr::from(([0, 0, 0, 0], 443)),
            http_bind: Some(SocketAddr::from(([0, 0, 0, 0], 80))),
            ephemeral_slots: 32,
            acme_email: None,
            acme_production: false,
            cert_path: None,
            key_path: None,
            proxy_cidrs: vec![
                "127.0.0.1/32".parse().expect("valid loopback v4 CIDR"),
                "::1/128".parse().expect("valid loopback v6 CIDR"),
            ],
            internal_secret: None,
            token_pepper: None,
        }
    }
}

impl Config {
    /// Loads configuration from an optional TOML file and applies `TELPORA_*` env overrides.
    pub fn load(config_path: Option<&Path>) -> Result<Self, Error> {
        let toml_text = match config_path {
            Some(path) => Some(std::fs::read_to_string(path).map_err(|e| {
                Error::Config(format!("failed to read config '{}': {e}", path.display()))
            })?),
            None => None,
        };
        Self::from_toml_and_env(toml_text.as_deref(), |k| std::env::var(k).ok())
    }

    /// Parses TOML text and applies environment overrides using `env_fn` (deterministic for tests).
    pub fn from_toml_and_env<F>(toml_text: Option<&str>, env_fn: F) -> Result<Self, Error>
    where
        F: Fn(&str) -> Option<String>,
    {
        let raw: RawConfig = match toml_text {
            Some(src) => toml::from_str(src)
                .map_err(|e| Error::Config(format!("invalid server.toml: {e}")))?,
            None => RawConfig::default(),
        };

        let mut cfg = Self::default();

        if let Some(base) = raw.base_domain {
            cfg.base_domain = normalize_domain(&base);
        }
        if let Some(dir) = raw.data_dir {
            cfg.data_dir = dir;
        }
        if let Some(mode) = raw.tls_mode {
            cfg.tls_mode = mode;
        }
        if let Some(slots) = raw.ephemeral_slots {
            cfg.ephemeral_slots = slots.max(1);
        }
        if let Some(email) = raw.acme_email {
            cfg.acme_email = Some(email);
        }
        if let Some(prod) = raw.acme_production {
            cfg.acme_production = prod;
        }
        if let Some(cert) = raw.cert_path {
            cfg.cert_path = Some(cert);
        }
        if let Some(key) = raw.key_path {
            cfg.key_path = Some(key);
        }
        if let Some(cidrs) = raw.proxy_cidrs {
            cfg.proxy_cidrs = parse_cidrs(&cidrs)?;
        }
        if let Some(secret) = raw.internal_secret {
            cfg.internal_secret = Some(secret);
        }
        if let Some(pepper) = raw.token_pepper {
            cfg.token_pepper = Some(pepper);
        }

        // Apply environment overrides.
        if let Some(mode) = non_empty(env_fn("TELPORA_TLS_MODE")) {
            cfg.tls_mode = TlsMode::parse(&mode)?;
        }
        if let Some(base) = non_empty(env_fn("TELPORA_BASE_DOMAIN")) {
            cfg.base_domain = normalize_domain(&base);
        }
        if let Some(dir) = non_empty(env_fn("TELPORA_DATA_DIR")) {
            cfg.data_dir = PathBuf::from(dir);
        }
        if let Some(cidrs) = non_empty(env_fn("TELPORA_PROXY_CIDRS")) {
            let list: Vec<String> = cidrs
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            cfg.proxy_cidrs = parse_cidrs(&list)?;
        }
        if let Some(secret) = non_empty(env_fn("TELPORA_INTERNAL_SECRET")) {
            cfg.internal_secret = Some(secret);
        }
        if let Some(pepper) = non_empty(env_fn("TELPORA_TOKEN_PEPPER")) {
            cfg.token_pepper = Some(pepper);
        }
        if let Some(email) = non_empty(env_fn("TELPORA_ACME_EMAIL")) {
            cfg.acme_email = Some(email);
        }
        if let Some(prod) = non_empty(env_fn("TELPORA_ACME_PRODUCTION")) {
            cfg.acme_production = matches!(
                prod.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            );
        }
        if let Some(cert) = non_empty(env_fn("TELPORA_CERT_PATH")) {
            cfg.cert_path = Some(PathBuf::from(cert));
        }
        if let Some(key) = non_empty(env_fn("TELPORA_KEY_PATH")) {
            cfg.key_path = Some(PathBuf::from(key));
        }
        if let Some(slots) = non_empty(env_fn("TELPORA_EPHEMERAL_SLOTS")) {
            cfg.ephemeral_slots = slots
                .parse::<u16>()
                .map_err(|e| Error::Config(format!("invalid TELPORA_EPHEMERAL_SLOTS: {e}")))?
                .max(1);
        }

        // Resolve bind addresses (mode-appropriate defaults if not explicitly set).
        let bind_raw = non_empty(env_fn("TELPORA_BIND")).or(raw.bind);
        cfg.bind = match bind_raw {
            Some(addr) => addr
                .parse()
                .map_err(|e| Error::Config(format!("invalid bind address '{addr}': {e}")))?,
            None => match cfg.tls_mode {
                TlsMode::Proxy => SocketAddr::from(([127, 0, 0, 1], 8080)),
                TlsMode::Auto | TlsMode::Manual => SocketAddr::from(([0, 0, 0, 0], 443)),
            },
        };

        let http_bind_raw = non_empty(env_fn("TELPORA_HTTP_BIND")).or(raw.http_bind);
        cfg.http_bind = match http_bind_raw {
            Some(addr) => Some(
                addr.parse()
                    .map_err(|e| Error::Config(format!("invalid http_bind '{addr}': {e}")))?,
            ),
            None => match cfg.tls_mode {
                TlsMode::Auto => Some(SocketAddr::from(([0, 0, 0, 0], 80))),
                TlsMode::Manual | TlsMode::Proxy => None,
            },
        };

        cfg.validate()?;
        Ok(cfg)
    }

    /// Validates cross-field invariants (e.g., manual mode requires cert & key paths).
    pub fn validate(&self) -> Result<(), Error> {
        if self.base_domain.is_empty() {
            return Err(Error::Config("base_domain cannot be empty".into()));
        }
        if self.tls_mode == TlsMode::Manual && (self.cert_path.is_none() || self.key_path.is_none())
        {
            return Err(Error::Config(
                "tls_mode = 'manual' requires both cert_path and key_path".into(),
            ));
        }
        Ok(())
    }

    /// Returns path to the SQLite database file inside `data_dir`.
    #[must_use]
    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join("telpora.db")
    }

    /// Returns path to the ACME `DirCache` directory inside `data_dir`.
    #[must_use]
    pub fn acme_cache_dir(&self) -> PathBuf {
        self.data_dir.join("acme")
    }
}

fn non_empty(val: Option<String>) -> Option<String> {
    val.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    })
}

fn normalize_domain(raw: &str) -> String {
    raw.trim().trim_end_matches('.').to_ascii_lowercase()
}

pub fn parse_cidrs(cidrs: &[String]) -> Result<Vec<IpNet>, Error> {
    let mut out = Vec::with_capacity(cidrs.len());
    for raw in cidrs {
        let net: IpNet = raw
            .trim()
            .parse()
            .map_err(|e| Error::Config(format!("invalid proxy CIDR '{raw}': {e}")))?;
        out.push(net);
    }
    Ok(out)
}
