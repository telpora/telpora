//! Tri-mode TLS (`auto`, `manual`, `proxy`), reusable ephemeral subdomain slots (`t1..tN`),
//! trusted-proxy `ClientIp` extraction, and `/internal/tls` authorization gate.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

use axum::http::HeaderMap;
use ipnet::IpNet;
use rustls::ServerConfig;
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls_acme::caches::DirCache;
use rustls_acme::{AcmeConfig, UseChallenge};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use uuid::Uuid;

use crate::Error;
use crate::auth::ct_eq_str;
use crate::config::Config;

/// Header used by reverse proxies (e.g. Caddy) to authenticate `/internal/tls` when not on loopback.
pub const INTERNAL_SECRET_HEADER: &str = "x-telpora-internal-secret";

/// Reusable ephemeral subdomain slot pool (`t1`, `t2`, ..., `tN`) so `auto` ACME mode
/// never exhausts Let's Encrypt's 50 certs/week per registered domain limit.
#[derive(Debug, Clone)]
pub struct EphemeralSlots {
    max_slots: Arc<AtomicU16>,
    assigned: Arc<Mutex<HashMap<u16, Uuid>>>,
}

impl EphemeralSlots {
    #[must_use]
    pub fn new(max_slots: u16) -> Self {
        Self {
            max_slots: Arc::new(AtomicU16::new(max_slots.max(1))),
            assigned: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    #[must_use]
    pub fn max_slots(&self) -> u16 {
        self.max_slots.load(Ordering::Relaxed)
    }

    /// Updates the live maximum slot limit (when changed via `/panel/api/settings`).
    pub fn set_max_slots(&self, max_slots: u16) {
        self.max_slots.store(max_slots.max(1), Ordering::Relaxed);
    }

    /// Allocates the lowest free slot (`t1`..`tN`) for `session_id`, returning its label (e.g. `"t1"`).
    pub fn acquire(&self, session_id: Uuid) -> Option<String> {
        let limit = self.max_slots();
        let mut guard = self.assigned.lock().expect("ephemeral slots lock poisoned");
        for slot in 1..=limit {
            if let std::collections::hash_map::Entry::Vacant(e) = guard.entry(slot) {
                e.insert(session_id);
                return Some(format!("t{slot}"));
            }
        }
        None
    }

    /// Releases all ephemeral slots owned by `session_id`.
    pub fn release(&self, session_id: Uuid) {
        let mut guard = self.assigned.lock().expect("ephemeral slots lock poisoned");
        guard.retain(|_, owner| *owner != session_id);
    }

    /// Returns `true` if `label` is a valid ephemeral slot name (`t1`..`tN`).
    #[must_use]
    pub fn is_valid_slot_label(&self, label: &str) -> bool {
        let Some(num_str) = label.strip_prefix('t') else {
            return false;
        };
        if num_str.starts_with('0') {
            return false;
        }
        let limit = self.max_slots();
        matches!(num_str.parse::<u16>(), Ok(n) if n >= 1 && n <= limit)
    }

    /// Lists all configured ephemeral slot FQDNs for `base_domain`.
    #[must_use]
    pub fn all_domains(&self, base_domain: &str) -> Vec<String> {
        (1..=self.max_slots())
            .map(|n| format!("t{n}.{base_domain}"))
            .collect()
    }
}

/// Hot-reloadable static certificate resolver for `tls_mode = "manual"`.
#[derive(Debug)]
pub struct ManualCertResolver {
    cert_path: PathBuf,
    key_path: PathBuf,
    current: RwLock<Arc<CertifiedKey>>,
    last_mtime: Mutex<Option<SystemTime>>,
}

impl ManualCertResolver {
    /// Loads initial `cert.pem` + `key.pem` from disk.
    pub fn load(cert_path: PathBuf, key_path: PathBuf) -> Result<Arc<Self>, Error> {
        let key = load_certified_key(&cert_path, &key_path)?;
        let mtime = max_mtime(file_mtime(&cert_path), file_mtime(&key_path));
        Ok(Arc::new(Self {
            cert_path,
            key_path,
            current: RwLock::new(Arc::new(key)),
            last_mtime: Mutex::new(mtime),
        }))
    }

    /// Reloads the certificate & private key from disk into the active TLS resolver.
    pub fn reload(&self) -> Result<(), Error> {
        let key = load_certified_key(&self.cert_path, &self.key_path)?;
        let mtime = max_mtime(file_mtime(&self.cert_path), file_mtime(&self.key_path));
        {
            let mut guard = self
                .current
                .write()
                .expect("manual cert resolver write lock poisoned");
            *guard = Arc::new(key);
        }
        if let Ok(mut mt) = self.last_mtime.lock() {
            *mt = mtime;
        }
        info!(cert = %self.cert_path.display(), "reloaded manual TLS certificate");
        Ok(())
    }

    /// Checks whether the certificate or key file mtime changed and reloads if so.
    pub fn reload_if_modified(&self) -> Result<bool, Error> {
        let latest = max_mtime(file_mtime(&self.cert_path), file_mtime(&self.key_path));
        let changed = {
            let guard = self.last_mtime.lock().expect("mtime lock poisoned");
            latest.is_some() && latest != *guard
        };
        if changed {
            self.reload()?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Builds a `rustls::ServerConfig` backed by this hot-reloadable resolver.
    pub fn build_server_config(self: &Arc<Self>) -> Result<Arc<ServerConfig>, Error> {
        let mut cfg = ServerConfig::builder()
            .with_no_client_auth()
            .with_cert_resolver(Arc::clone(self) as Arc<dyn ResolvesServerCert>);
        cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        Ok(Arc::new(cfg))
    }

    /// Spawns a background watcher polling file mtime every 15s for zero-downtime cert rotation.
    pub fn spawn_mtime_watcher(self: Arc<Self>, shutdown: CancellationToken) {
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(15));
            interval.tick().await;
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    _ = interval.tick() => {
                        if let Err(err) = self.reload_if_modified() {
                            warn!(error = %err, "manual TLS certificate reload failed");
                        }
                    }
                }
            }
        });
    }
}

impl ResolvesServerCert for ManualCertResolver {
    fn resolve(&self, _client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.current.read().ok().map(|g| Arc::clone(&g))
    }
}

/// Loads a PEM certificate chain and private key into a `rustls::sign::CertifiedKey`.
pub fn load_certified_key(cert_path: &Path, key_path: &Path) -> Result<CertifiedKey, Error> {
    let cert_file = File::open(cert_path).map_err(|e| {
        Error::Tls(format!(
            "failed to open cert file '{}': {e}",
            cert_path.display()
        ))
    })?;
    let mut cert_reader = BufReader::new(cert_file);
    let certs: Vec<_> = rustls_pemfile::certs(&mut cert_reader)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| Error::Tls(format!("failed to parse PEM certificates: {e}")))?;
    if certs.is_empty() {
        return Err(Error::Tls(format!(
            "no certificates found in '{}'",
            cert_path.display()
        )));
    }

    let key_file = File::open(key_path).map_err(|e| {
        Error::Tls(format!(
            "failed to open key file '{}': {e}",
            key_path.display()
        ))
    })?;
    let mut key_reader = BufReader::new(key_file);
    let key = rustls_pemfile::private_key(&mut key_reader)
        .map_err(|e| Error::Tls(format!("failed to parse PEM private key: {e}")))?
        .ok_or_else(|| Error::Tls(format!("no private key found in '{}'", key_path.display())))?;

    let provider = rustls::crypto::CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider()));

    let signing_key = provider
        .key_provider
        .load_private_key(key)
        .map_err(|e| Error::Tls(format!("failed to load private key: {e}")))?;

    Ok(CertifiedKey::new(certs, signing_key))
}

/// Builds the `rustls-acme` state for `tls_mode = "auto"`.
/// Uses `UseChallenge::Http01` when port 80 is bound, falling back to `UseChallenge::TlsAlpn01`.
pub fn build_acme_state(
    config: &Config,
    domains: Vec<String>,
    challenge_type: UseChallenge,
) -> Result<rustls_acme::AcmeState<std::io::Error, std::io::Error>, Error> {
    let cache_dir = config.acme_cache_dir();
    std::fs::create_dir_all(&cache_dir)?;

    let mut acme = AcmeConfig::new(domains)
        .cache(DirCache::new(cache_dir))
        .challenge_type(challenge_type)
        .directory_lets_encrypt(config.acme_production);

    if let Some(email) = &config.acme_email {
        acme = acme.contact_push(format!("mailto:{email}"));
    }

    Ok(acme.state())
}

/// Extracts the effective visitor IP, trusting `X-Forwarded-For` ONLY when `peer_ip`
/// belongs to one of `trusted_proxy_cidrs`.
#[must_use]
pub fn resolve_client_ip(
    peer_ip: IpAddr,
    headers: &HeaderMap,
    trusted_proxy_cidrs: &[IpNet],
) -> IpAddr {
    let is_trusted_proxy = trusted_proxy_cidrs.iter().any(|net| net.contains(&peer_ip));
    if !is_trusted_proxy {
        return peer_ip;
    }

    let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) else {
        return peer_ip;
    };

    // Walk right-to-left skipping trusted proxy hops to find the real client IP.
    let hops: Vec<IpAddr> = xff
        .split(',')
        .filter_map(|part| part.trim().parse::<IpAddr>().ok())
        .collect();

    for ip in hops.iter().rev() {
        if !trusted_proxy_cidrs.iter().any(|net| net.contains(ip)) {
            return *ip;
        }
    }

    hops.first().copied().unwrap_or(peer_ip)
}

/// Returns `true` if a request to `/internal/tls` is authorized:
/// - When `internal_secret` is configured (non-empty), strictly requires a constant-time
///   matching `X-Telpora-Internal-Secret` header (no blind loopback bypass behind proxies).
/// - When no `internal_secret` is configured, allows direct loopback peers ONLY when no
///   reverse-proxy forwarding headers (`X-Forwarded-For`, `Forwarded`, `X-Real-Ip`) are present.
#[must_use]
pub fn is_internal_tls_authorized(
    peer: Option<SocketAddr>,
    headers: &HeaderMap,
    internal_secret: Option<&str>,
) -> bool {
    if let Some(secret) = internal_secret.map(str::trim).filter(|s| !s.is_empty()) {
        return headers
            .get(INTERNAL_SECRET_HEADER)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|provided| ct_eq_str(provided.trim(), secret));
    }

    let has_forwarded_headers = headers.contains_key("x-forwarded-for")
        || headers.contains_key("forwarded")
        || headers.contains_key("x-real-ip");
    if has_forwarded_headers {
        return false;
    }

    peer.is_some_and(|addr| addr.ip().is_loopback())
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn max_mtime(a: Option<SystemTime>, b: Option<SystemTime>) -> Option<SystemTime> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn ephemeral_slots_allocate_reuse_and_validate() {
        let slots = EphemeralSlots::new(2);
        let s1 = Uuid::new_v4();
        let s2 = Uuid::new_v4();
        let s3 = Uuid::new_v4();

        assert_eq!(slots.acquire(s1).as_deref(), Some("t1"));
        assert_eq!(slots.acquire(s2).as_deref(), Some("t2"));
        assert_eq!(slots.acquire(s3), None);

        slots.release(s1);
        assert_eq!(slots.acquire(s3).as_deref(), Some("t1"));

        assert!(slots.is_valid_slot_label("t1"));
        assert!(slots.is_valid_slot_label("t2"));
        assert!(!slots.is_valid_slot_label("t0"));
        assert!(!slots.is_valid_slot_label("t01"));
        assert!(!slots.is_valid_slot_label("t3"));
        assert!(!slots.is_valid_slot_label("custom"));
    }

    #[test]
    fn resolves_client_ip_only_from_trusted_proxy_cidrs() {
        let cidrs: Vec<IpNet> = vec![
            "127.0.0.1/32".parse().unwrap(),
            "10.0.0.0/8".parse().unwrap(),
        ];
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.42, 10.0.0.5"),
        );

        // Trusted proxy -> extracts rightmost untrusted hop
        let ip = resolve_client_ip("127.0.0.1".parse().unwrap(), &headers, &cidrs);
        assert_eq!(ip, "203.0.113.42".parse::<IpAddr>().unwrap());

        // Untrusted peer -> ignores spoofed X-Forwarded-For
        let spoofed = resolve_client_ip("198.51.100.7".parse().unwrap(), &headers, &cidrs);
        assert_eq!(spoofed, "198.51.100.7".parse::<IpAddr>().unwrap());
    }
}
