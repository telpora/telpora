//! Shared types, security-bounded I/O, symlink-safe directory scanning,
//! Nginx/Apache virtual-host parsers, and deduplication for all local dev
//! environment detectors.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde::{Deserialize, Serialize};

/// Hard cap (2 MiB) on any local configuration file read by detectors.
pub const MAX_CONFIG_BYTES: u64 = 2 * 1024 * 1024;

/// Hard cap (32 KiB) on any local favicon read for Desktop display.
pub const MAX_FAVICON_BYTES: u64 = 32 * 1024;

/// Supported local development environment / site manager providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalProvider {
    Lerd,
    Yerd,
    Herd,
    Valet,
    Flock,
    Ddev,
    Lando,
    #[serde(rename = "localwp")]
    LocalWp,
    #[serde(rename = "devkinsta")]
    DevKinsta,
    #[serde(rename = "servbay")]
    ServBay,
    Laragon,
    #[serde(rename = "flyenv")]
    FlyEnv,
    Mamp,
    Xampp,
    Homebrew,
    Warden,
    Caddy,
    #[serde(rename = "orbstack")]
    OrbStack,
}

impl LocalProvider {
    /// Machine-readable source identifier emitted in `DiscoveredService.source`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Lerd => "lerd",
            Self::Yerd => "yerd",
            Self::Herd => "herd",
            Self::Valet => "valet",
            Self::Flock => "flock",
            Self::Ddev => "ddev",
            Self::Lando => "lando",
            Self::LocalWp => "localwp",
            Self::DevKinsta => "devkinsta",
            Self::ServBay => "servbay",
            Self::Laragon => "laragon",
            Self::FlyEnv => "flyenv",
            Self::Mamp => "mamp",
            Self::Xampp => "xampp",
            Self::Homebrew => "homebrew",
            Self::Warden => "warden",
            Self::Caddy => "caddy",
            Self::OrbStack => "orbstack",
        }
    }

    /// Human-readable brand label for CLI output and Desktop UI hints.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Lerd => "Lerd",
            Self::Yerd => "Yerd",
            Self::Herd => "Herd",
            Self::Valet => "Valet",
            Self::Flock => "Flock",
            Self::Ddev => "DDEV",
            Self::Lando => "Lando",
            Self::LocalWp => "LocalWP",
            Self::DevKinsta => "DevKinsta",
            Self::ServBay => "ServBay",
            Self::Laragon => "Laragon",
            Self::FlyEnv => "FlyEnv",
            Self::Mamp => "MAMP",
            Self::Xampp => "XAMPP",
            Self::Homebrew => "Homebrew",
            Self::Warden => "Warden",
            Self::Caddy => "Caddy",
            Self::OrbStack => "OrbStack",
        }
    }
}

/// A local site discovered from a local development environment or web server config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalSite {
    pub provider: LocalProvider,
    pub site_name: String,
    pub domain: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_domains: Vec<String>,
    pub url: String,
    pub tls: bool,
    pub port: u16,
    pub path: PathBuf,
    #[serde(default)]
    pub paused: bool,
    /// `true` for explicitly registered/linked/configured sites; `false` for parked-dir scans.
    #[serde(default)]
    pub explicit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Reads a UTF-8 config file up to [`MAX_CONFIG_BYTES`] (2 MiB).
/// Returns `None` if missing, unreadable, non-UTF-8, or larger than the safety cap.
#[must_use]
pub fn read_config_bounded(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CONFIG_BYTES {
        return None;
    }
    let file = File::open(path).ok()?;
    let mut buf = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    let n = file.take(MAX_CONFIG_BYTES + 1).read_to_end(&mut buf).ok()?;
    if (n as u64) > MAX_CONFIG_BYTES {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// Normalizes and validates a hostname before joining it into any certificate directory path.
/// Rejects path traversal (`..`, `/`, `\`), NUL bytes, whitespace, wildcards, and ports.
#[must_use]
pub fn sanitize_host_for_cert(host: &str) -> Option<String> {
    let clean = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if clean.is_empty()
        || clean.len() > 253
        || clean.contains('/')
        || clean.contains('\\')
        || clean.contains("..")
        || clean.contains('\0')
        || clean.contains(':')
        || clean.contains('*')
        || clean.chars().any(char::is_whitespace)
    {
        return None;
    }
    Some(clean)
}

/// Checks whether `certs_dir` contains a local TLS certificate file for `host`.
#[must_use]
pub fn has_cert_in_dir(certs_dir: &Path, host: &str) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    certs_dir.join(format!("{clean}.crt")).is_file()
        || certs_dir.join(format!("{clean}.pem")).is_file()
        || certs_dir.join(format!("{clean}.crt.pem")).is_file()
}

/// Builds `(url, effective_port)` for a domain, omitting default ports (`80` / `443`).
#[must_use]
pub fn build_site_url(domain: &str, tls: bool, http_port: u16, https_port: u16) -> (String, u16) {
    let clean_domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    let (scheme, port, default_port) = if tls {
        ("https", if https_port == 0 { 443 } else { https_port }, 443)
    } else {
        ("http", if http_port == 0 { 80 } else { http_port }, 80)
    };
    let url = if port == default_port {
        format!("{scheme}://{clean_domain}")
    } else {
        format!("{scheme}://{clean_domain}:{port}")
    };
    (url, port)
}

/// Normalizes a domain name (adds `.tld` if the raw string has no dot and isn't `localhost`).
#[must_use]
pub fn qualify_domain(raw: &str, default_tld: &str) -> Option<String> {
    let cleaned = raw
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if cleaned.is_empty() || cleaned.contains('*') || cleaned.chars().any(char::is_whitespace) {
        return None;
    }
    if cleaned.contains('.') || cleaned == "localhost" {
        Some(cleaned)
    } else {
        let tld = default_tld.trim().trim_start_matches('.');
        if tld.is_empty() {
            Some(cleaned)
        } else {
            Some(format!("{cleaned}.{tld}"))
        }
    }
}

/// Extracts the short site name from a domain (first label before `.`).
#[must_use]
pub fn site_name_from_domain(domain: &str) -> String {
    domain
        .split('.')
        .next()
        .unwrap_or(domain)
        .to_ascii_lowercase()
}

/// Scans immediate child project directories of a parked root safely:
/// - Canonicalizes `parked_dir`
/// - Depth = 1 (direct children only)
/// - Skips hidden dotfiles
/// - Never follows symlinks that escape `parked_canon`
#[must_use]
pub fn scan_parked_subdirs(parked_dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(parked_canon) = fs::canonicalize(parked_dir) else {
        return Vec::new();
    };
    let parked_clean = crate::clean_canonical(parked_canon);
    let Ok(entries) = fs::read_dir(&parked_clean) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            let Ok(target) = fs::canonicalize(&path) else {
                continue;
            };
            let target_clean = crate::clean_canonical(target);
            if !target_clean.starts_with(&parked_clean) || !target_clean.is_dir() {
                continue;
            }
            out.push((name.to_ascii_lowercase(), target_clean));
        } else if ft.is_dir() {
            out.push((name.to_ascii_lowercase(), crate::clean_canonical(path)));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Checks whether `cwd_canon` is a direct child of `parked_dir` without following symlinks
/// outside `parked_dir`, returning `(site_name, canonical_path)`.
#[must_use]
pub fn match_parked_cwd(cwd_canon: &Path, parked_dir: &Path) -> Option<(String, PathBuf)> {
    let parked_canon = crate::clean_canonical(fs::canonicalize(parked_dir).ok()?);
    if cwd_canon.parent() != Some(parked_canon.as_path()) {
        return None;
    }
    if !cwd_canon.starts_with(&parked_canon) {
        return None;
    }
    let dir_name = cwd_canon.file_name()?.to_str()?;
    if dir_name.starts_with('.') {
        return None;
    }
    Some((dir_name.to_ascii_lowercase(), cwd_canon.to_path_buf()))
}

const COMMON_WEBROOTS: &[&str] = &["public", "web", "app/public", "htdocs", "www", "dist"];

/// Returns `true` if `cwd_canon` matches `configured_path` either directly or via a common
/// document-root relationship (e.g. vhost root is `<project>/public` while `cwd` is `<project>`,
/// or LocalWP site root is `<site>` while `cwd` is `<site>/app/public`).
#[must_use]
pub fn path_matches_project(cwd_canon: &Path, configured_path: &Path) -> bool {
    let cfg_canon = crate::clean_canonical(configured_path.to_path_buf());
    if cwd_canon == cfg_canon {
        return true;
    }
    for sub in COMMON_WEBROOTS {
        if cwd_canon.join(sub) == cfg_canon {
            return true;
        }
        if cfg_canon.join(sub) == cwd_canon {
            return true;
        }
    }
    false
}

/// Parses a `.env` file into key/value pairs using bounded I/O.
#[must_use]
pub fn parse_dotenv_map(path: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(raw) = read_config_bounded(path) else {
        return map;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let line_clean = trimmed.strip_prefix("export ").unwrap_or(trimmed).trim();
        if let Some((k, v)) = line_clean.split_once('=') {
            let key = k.trim();
            if key.is_empty() {
                continue;
            }
            let val_raw = v.trim();
            let val = if (val_raw.starts_with('"') && val_raw.ends_with('"') && val_raw.len() >= 2)
                || (val_raw.starts_with('\'') && val_raw.ends_with('\'') && val_raw.len() >= 2)
            {
                val_raw[1..val_raw.len() - 1].to_owned()
            } else {
                val_raw
                    .split('#')
                    .next()
                    .unwrap_or(val_raw)
                    .trim()
                    .to_owned()
            };
            map.insert(key.to_owned(), val);
        }
    }
    map
}

/// Parsed virtual host entry shared by Nginx and Apache config parsers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedVhost {
    pub domains: Vec<String>,
    pub root: Option<PathBuf>,
    pub port: Option<u16>,
    pub tls: bool,
}

/// Parses Nginx `server { ... }` blocks into [`ParsedVhost`] entries.
#[must_use]
pub fn parse_nginx_vhosts(raw: &str) -> Vec<ParsedVhost> {
    let mut out = Vec::new();
    let mut in_server = false;
    let mut depth: usize = 0;
    let mut server_depth: usize = 0;
    let mut current = ParsedVhost {
        domains: Vec::new(),
        root: None,
        port: None,
        tls: false,
    };

    for raw_line in raw.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }

        let opens = line.chars().filter(|&c| c == '{').count();
        let closes = line.chars().filter(|&c| c == '}').count();

        if !in_server && (line == "server {" || line.starts_with("server ") && line.contains('{')) {
            in_server = true;
            server_depth = depth + 1;
            current = ParsedVhost {
                domains: Vec::new(),
                root: None,
                port: None,
                tls: false,
            };
        }

        if in_server && depth + opens >= server_depth {
            for stmt in line.split(';') {
                let s = stmt.trim().trim_start_matches('{').trim();
                if let Some(rest) = s
                    .strip_prefix("server_name")
                    .filter(|r| r.starts_with(char::is_whitespace))
                {
                    for token in rest.split_whitespace() {
                        let tok = token
                            .trim_matches('"')
                            .trim_matches('\'')
                            .to_ascii_lowercase();
                        if !tok.is_empty()
                            && tok != "_"
                            && tok != "localhost"
                            && !tok.starts_with('~')
                            && !tok.starts_with('*')
                            && !tok.contains('$')
                        {
                            current.domains.push(tok);
                        }
                    }
                } else if let Some(rest) = s
                    .strip_prefix("root")
                    .filter(|r| r.starts_with(char::is_whitespace))
                {
                    let root_str = rest.trim().trim_matches('"').trim_matches('\'');
                    if !root_str.is_empty() && !root_str.contains('$') {
                        current.root = Some(PathBuf::from(root_str));
                    }
                } else if let Some(rest) = s
                    .strip_prefix("listen")
                    .filter(|r| r.starts_with(char::is_whitespace))
                {
                    let tokens: Vec<&str> = rest.split_whitespace().collect();
                    let is_ssl = tokens.iter().any(|t| t.eq_ignore_ascii_case("ssl"));
                    if is_ssl {
                        current.tls = true;
                    }
                    if let Some(first) = tokens.first() {
                        let port_str = first.rsplit(':').next().unwrap_or(first);
                        if let Ok(p) = port_str.parse::<u16>() {
                            if is_ssl || p == 443 {
                                current.tls = true;
                                current.port = Some(p);
                            } else if current.port.is_none() {
                                current.port = Some(p);
                            }
                        }
                    }
                } else if s.eq_ignore_ascii_case("ssl on") {
                    current.tls = true;
                }
            }
        }

        depth = (depth + opens).saturating_sub(closes);
        if in_server && depth < server_depth {
            in_server = false;
            if !current.domains.is_empty() {
                out.push(current.clone());
            }
        }
    }

    out
}

/// Parses Apache `<VirtualHost ...> ... </VirtualHost>` blocks into [`ParsedVhost`] entries.
#[must_use]
pub fn parse_apache_vhosts(raw: &str) -> Vec<ParsedVhost> {
    let mut out = Vec::new();
    let mut in_vhost = false;
    let mut current = ParsedVhost {
        domains: Vec::new(),
        root: None,
        port: None,
        tls: false,
    };

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();

        if lower.starts_with("<virtualhost") {
            in_vhost = true;
            current = ParsedVhost {
                domains: Vec::new(),
                root: None,
                port: None,
                tls: false,
            };
            if let Some(inner) = trimmed
                .find(' ')
                .and_then(|i| trimmed[i..].split('>').next())
                && let Some((_, p_str)) = inner.trim().rsplit_once(':')
                && let Ok(p) = p_str.trim().parse::<u16>()
            {
                current.port = Some(p);
                if p == 443 {
                    current.tls = true;
                }
            }
            continue;
        }

        if lower.starts_with("</virtualhost>") {
            in_vhost = false;
            current.domains.retain(|d| {
                !d.starts_with("dummy-host") && d != "localhost" && !d.ends_with(".example.com")
            });
            if !current.domains.is_empty() {
                out.push(current.clone());
            }
            continue;
        }

        if !in_vhost {
            continue;
        }

        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let directive = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();

        if directive.eq_ignore_ascii_case("ServerName") {
            let host = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches('"')
                .trim_matches('\'')
                .split(':')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if !host.is_empty() && !host.contains('*') {
                current.domains.insert(0, host);
            }
        } else if directive.eq_ignore_ascii_case("ServerAlias") {
            for tok in rest.split_whitespace() {
                let host = tok
                    .trim_matches('"')
                    .trim_matches('\'')
                    .to_ascii_lowercase();
                if !host.is_empty() && !host.contains('*') {
                    current.domains.push(host);
                }
            }
        } else if directive.eq_ignore_ascii_case("DocumentRoot") {
            let doc = rest.trim_matches('"').trim_matches('\'').trim();
            if !doc.is_empty() {
                current.root = Some(PathBuf::from(doc));
            }
        } else if directive.eq_ignore_ascii_case("SSLEngine") && rest.eq_ignore_ascii_case("on") {
            current.tls = true;
        }
    }

    out
}

/// Deduplicates discovered local sites by normalized `(domain, port)`:
/// - Explicit entries (`explicit == true`) always beat parked guesses (`explicit == false`).
/// - Among equal explicitness, the first (higher-priority provider) wins.
/// - Result is sorted deterministically by `site_name`, then `domain`.
#[must_use]
pub fn dedupe_sites(sites: Vec<LocalSite>) -> Vec<LocalSite> {
    let mut by_key: HashMap<(String, u16), LocalSite> = HashMap::new();
    for site in sites {
        let key = (site.domain.to_ascii_lowercase(), site.port);
        match by_key.get(&key) {
            Some(existing) => {
                if !existing.explicit && site.explicit {
                    by_key.insert(key, site);
                }
            }
            None => {
                by_key.insert(key, site);
            }
        }
    }
    let mut out: Vec<LocalSite> = by_key.into_values().collect();
    out.sort_by(|a, b| {
        a.site_name
            .cmp(&b.site_name)
            .then_with(|| a.domain.cmp(&b.domain))
            .then_with(|| a.port.cmp(&b.port))
    });
    out
}

/// Candidate file paths for local dev environment root CA certificates (PEM).
/// Merged into the local forwarder's TLS trust store alongside the OS native verifier
/// (`rustls-platform-verifier`) so un-elevated / WSL2 / mkcert / Yerd / Herd / Lerd /
/// Lando / ServBay / Laragon / Warden local HTTPS targets verify cleanly with zero bypass.
#[must_use]
pub fn local_dev_ca_cert_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = dirs::home_dir() {
        let data_root = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"));

        // Lerd & mkcert
        paths.push(data_root.join("lerd/certs/rootCA.pem"));
        paths.push(data_root.join("mkcert/rootCA.pem"));
        paths.push(home.join("Library/Application Support/mkcert/rootCA.pem"));

        // Yerd
        paths.push(home.join("Library/Application Support/io.yerd.Yerd/ca/ca.cert.pem"));
        paths.push(data_root.join("yerd/ca/ca.cert.pem"));

        // Laravel Herd & Valet
        paths.push(
            home.join(
                "Library/Application Support/Herd/config/valet/CA/LaravelValetCASelfSigned.pem",
            ),
        );
        paths.push(home.join(".config/herd/config/valet/CA/LaravelValetCASelfSigned.pem"));
        paths.push(home.join(".config/valet/CA/LaravelValetCASelfSigned.pem"));
        paths.push(home.join(".valet/CA/LaravelValetCASelfSigned.pem"));

        // Lando & Warden
        paths.push(home.join(".lando/certs/lndo.site.pem"));
        paths.push(home.join(".warden/ssl/rootca/certs/ca.cert.pem"));
    }

    #[cfg(target_os = "macos")]
    {
        paths.push(PathBuf::from(
            "/Applications/ServBay/ssl/private/servbay-root-ca.crt",
        ));
    }
    #[cfg(target_os = "windows")]
    {
        paths.push(PathBuf::from(r"C:\laragon\etc\ssl\laragon.crt"));
        paths.push(PathBuf::from(r"C:\ServBay\ssl\private\servbay-root-ca.crt"));
    }

    paths
}

/// Loads all readable local dev root CA PEM files (each bounded to [`MAX_CONFIG_BYTES`]).
#[must_use]
pub fn load_local_dev_ca_pems() -> Vec<Vec<u8>> {
    local_dev_ca_cert_paths()
        .into_iter()
        .filter_map(|p| read_config_bounded(&p).map(String::into_bytes))
        .collect()
}

const FAVICON_CANDIDATES: &[&str] = &[
    "public/favicon.svg",
    "public/favicon.png",
    "public/favicon.ico",
    "public/icon.svg",
    "public/icon.png",
    "public/apple-touch-icon.png",
    "app/public/favicon.svg",
    "app/public/favicon.png",
    "app/public/favicon.ico",
    "web/favicon.svg",
    "web/favicon.png",
    "web/favicon.ico",
    "favicon.svg",
    "favicon.png",
    "favicon.ico",
];

/// Detects a local project's favicon on disk (max 32 KiB, magic-byte validated, symlink-safe)
/// and returns a ready-to-render `data:image/...;base64,...` URI.
#[must_use]
pub fn detect_project_favicon(project_dir: &Path) -> Option<String> {
    if project_dir.as_os_str().is_empty() || !project_dir.is_dir() {
        return None;
    }
    let root_canon = crate::clean_canonical(fs::canonicalize(project_dir).ok()?);
    for rel in FAVICON_CANDIDATES {
        let candidate = root_canon.join(rel);
        let Ok(canon) = fs::canonicalize(&candidate) else {
            continue;
        };
        let canon = crate::clean_canonical(canon);
        if !canon.starts_with(&root_canon) {
            continue;
        }
        let Ok(meta) = fs::metadata(&canon) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FAVICON_BYTES {
            continue;
        }
        let Ok(file) = File::open(&canon) else {
            continue;
        };
        let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
        let Ok(n) = file.take(MAX_FAVICON_BYTES + 1).read_to_end(&mut bytes) else {
            continue;
        };
        if (n as u64) > MAX_FAVICON_BYTES || bytes.is_empty() {
            continue;
        }
        let ext = canon
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mime = match ext.as_str() {
            "png" if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) => {
                "image/png"
            }
            "ico"
                if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00])
                    || bytes.starts_with(&[0x00, 0x00, 0x02, 0x00]) =>
            {
                "image/x-icon"
            }
            "svg" => {
                let Ok(text) = std::str::from_utf8(&bytes) else {
                    continue;
                };
                let lower = text.to_ascii_lowercase();
                if !lower.contains("<svg") || lower.contains("<script") {
                    continue;
                }
                "image/svg+xml"
            }
            _ => continue,
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        return Some(format!("data:{mime};base64,{b64}"));
    }
    None
}

/// Detects the primary web framework in `project_dir` via fast, bounded filesystem checks.
#[must_use]
pub fn detect_project_framework(project_dir: &Path) -> Option<String> {
    if project_dir.as_os_str().is_empty() || !project_dir.is_dir() {
        return None;
    }

    // If config pointed to `<project>/public`, inspect parent too.
    let base = if project_dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| matches!(n, "public" | "web" | "htdocs"))
    {
        project_dir.parent().unwrap_or(project_dir)
    } else {
        project_dir
    };

    if base.join("artisan").is_file() {
        return Some("laravel".to_owned());
    }
    if base.join("wp-config.php").is_file()
        || base.join("app/public/wp-config.php").is_file()
        || base.join("wp-includes/version.php").is_file()
    {
        return Some("wordpress".to_owned());
    }
    if let Some(raw) = read_config_bounded(&base.join("composer.json")) {
        if raw.contains("\"laravel/framework\"") {
            return Some("laravel".to_owned());
        }
        if raw.contains("\"symfony/framework-bundle\"") {
            return Some("symfony".to_owned());
        }
        if raw.contains("\"drupal/core\"") {
            return Some("drupal".to_owned());
        }
    }
    if let Some(raw) = read_config_bounded(&base.join("package.json"))
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
    {
        let has_dep = |name: &str| {
            val.get("dependencies").and_then(|d| d.get(name)).is_some()
                || val
                    .get("devDependencies")
                    .and_then(|d| d.get(name))
                    .is_some()
        };
        if has_dep("next") {
            return Some("nextjs".to_owned());
        }
        if has_dep("nuxt") {
            return Some("nuxt".to_owned());
        }
        if has_dep("astro") {
            return Some("astro".to_owned());
        }
        if has_dep("@sveltejs/kit") {
            return Some("sveltekit".to_owned());
        }
        if has_dep("vite") {
            return Some("vite".to_owned());
        }
        if has_dep("react") {
            return Some("react".to_owned());
        }
        if has_dep("vue") {
            return Some("vue".to_owned());
        }
    }
    if base.join("Cargo.toml").is_file() {
        return Some("rust".to_owned());
    }
    if base.join("go.mod").is_file() {
        return Some("go".to_owned());
    }
    if base.join("manage.py").is_file() {
        return Some("django".to_owned());
    }
    if base.join("Gemfile").is_file() && base.join("config/routes.rb").is_file() {
        return Some("rails".to_owned());
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_host_rejects_traversal_and_normalizes() {
        assert_eq!(
            sanitize_host_for_cert("Kitchen.Test.").as_deref(),
            Some("kitchen.test")
        );
        assert_eq!(sanitize_host_for_cert("../etc/passwd"), None);
        assert_eq!(sanitize_host_for_cert("foo/bar.test"), None);
        assert_eq!(sanitize_host_for_cert("foo\\bar.test"), None);
        assert_eq!(sanitize_host_for_cert("*.test"), None);
        assert_eq!(sanitize_host_for_cert("bad host.test"), None);
        assert_eq!(sanitize_host_for_cert("host:443"), None);
        assert_eq!(sanitize_host_for_cert(""), None);
    }

    #[test]
    fn build_site_url_omits_default_ports_and_keeps_custom_ports() {
        assert_eq!(
            build_site_url("kitchen.test", true, 80, 443),
            ("https://kitchen.test".to_owned(), 443)
        );
        assert_eq!(
            build_site_url("kitchen.test", false, 80, 443),
            ("http://kitchen.test".to_owned(), 80)
        );
        assert_eq!(
            build_site_url("kitchen.test", true, 8080, 8443),
            ("https://kitchen.test:8443".to_owned(), 8443)
        );
        assert_eq!(
            build_site_url("kitchen.test", false, 8080, 8443),
            ("http://kitchen.test:8080".to_owned(), 8080)
        );
    }

    #[test]
    fn read_config_bounded_enforces_2mib_cap() {
        let tmp = tempfile::tempdir().unwrap();
        let ok = tmp.path().join("ok.txt");
        fs::write(&ok, "hello").unwrap();
        assert_eq!(read_config_bounded(&ok).as_deref(), Some("hello"));

        let big = tmp.path().join("big.txt");
        let data = vec![b'a'; (MAX_CONFIG_BYTES as usize) + 16];
        fs::write(&big, data).unwrap();
        assert_eq!(read_config_bounded(&big), None);
    }

    #[cfg(unix)]
    #[test]
    fn scan_parked_subdirs_blocks_symlinks_escaping_root() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let parked = tmp.path().join("parked");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(parked.join("valid-app")).unwrap();
        fs::create_dir_all(parked.join(".hidden")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        symlink(&outside, parked.join("escape-link")).unwrap();
        symlink(parked.join("valid-app"), parked.join("internal-link")).unwrap();

        let dirs = scan_parked_subdirs(&parked);
        let names: Vec<&str> = dirs.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"valid-app"));
        assert!(names.contains(&"internal-link"));
        assert!(!names.contains(&"escape-link"));
        assert!(!names.contains(&".hidden"));
    }

    #[test]
    fn parse_nginx_and_apache_vhosts_extract_domains_roots_and_tls() {
        let nginx = r#"
# comment
server {
    listen 80;
    listen 443 ssl;
    server_name shop.test www.shop.test;
    root /var/www/shop/public;
}
server {
    listen 8080;
    server_name api.local;
    root "/Users/dev/api";
}
"#;
        let parsed = parse_nginx_vhosts(nginx);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].domains, vec!["shop.test", "www.shop.test"]);
        assert!(parsed[0].tls);
        assert_eq!(parsed[0].port, Some(443));
        assert_eq!(parsed[0].root, Some(PathBuf::from("/var/www/shop/public")));
        assert_eq!(parsed[1].domains, vec!["api.local"]);
        assert!(!parsed[1].tls);
        assert_eq!(parsed[1].port, Some(8080));

        let apache = r#"
<VirtualHost *:80>
    ServerName dummy-host.example.com
    DocumentRoot "/tmp/dummy"
</VirtualHost>
<VirtualHost *:443>
    ServerName blog.local
    ServerAlias www.blog.local
    DocumentRoot "/Users/dev/blog/public"
    SSLEngine on
</VirtualHost>
"#;
        let ap = parse_apache_vhosts(apache);
        assert_eq!(ap.len(), 1);
        assert_eq!(ap[0].domains, vec!["blog.local", "www.blog.local"]);
        assert!(ap[0].tls);
        assert_eq!(ap[0].port, Some(443));
        assert_eq!(ap[0].root, Some(PathBuf::from("/Users/dev/blog/public")));
    }

    #[test]
    fn dedupe_sites_prefers_explicit_over_parked() {
        let parked = LocalSite {
            provider: LocalProvider::Herd,
            site_name: "kitchen".to_owned(),
            domain: "kitchen.test".to_owned(),
            extra_domains: Vec::new(),
            url: "http://kitchen.test".to_owned(),
            tls: false,
            port: 80,
            path: PathBuf::from("/tmp/kitchen"),
            paused: false,
            explicit: false,
            detail: None,
        };
        let explicit = LocalSite {
            provider: LocalProvider::Lerd,
            site_name: "kitchen".to_owned(),
            domain: "kitchen.test".to_owned(),
            extra_domains: Vec::new(),
            url: "http://kitchen.test".to_owned(),
            tls: false,
            port: 80,
            path: PathBuf::from("/tmp/kitchen"),
            paused: false,
            explicit: true,
            detail: Some("laravel".to_owned()),
        };
        let deduped = dedupe_sites(vec![parked, explicit]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].provider, LocalProvider::Lerd);
        assert!(deduped[0].explicit);
    }

    #[test]
    fn detect_project_favicon_validates_magic_bytes_size_and_svg_safety() {
        let tmp = tempfile::tempdir().unwrap();
        let pub_dir = tmp.path().join("public");
        fs::create_dir_all(&pub_dir).unwrap();

        // Rejects SVG containing <script>
        fs::write(
            pub_dir.join("favicon.svg"),
            "<svg><script>alert(1)</script></svg>",
        )
        .unwrap();
        assert!(detect_project_favicon(tmp.path()).is_none());

        // Accepts clean SVG
        fs::write(
            pub_dir.join("favicon.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"></svg>",
        )
        .unwrap();
        let uri = detect_project_favicon(tmp.path()).unwrap();
        assert!(uri.starts_with("data:image/svg+xml;base64,"));

        // Accepts valid PNG magic bytes when SVG absent
        fs::remove_file(pub_dir.join("favicon.svg")).unwrap();
        fs::write(
            pub_dir.join("favicon.png"),
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00],
        )
        .unwrap();
        let png_uri = detect_project_favicon(tmp.path()).unwrap();
        assert!(png_uri.starts_with("data:image/png;base64,"));
    }

    #[test]
    fn detect_project_framework_identifies_laravel_and_nextjs() {
        let tmp = tempfile::tempdir().unwrap();
        let laravel = tmp.path().join("lar");
        fs::create_dir_all(laravel.join("public")).unwrap();
        fs::write(laravel.join("artisan"), "#!/usr/bin/env php").unwrap();
        assert_eq!(
            detect_project_framework(&laravel.join("public")).as_deref(),
            Some("laravel")
        );

        let next = tmp.path().join("nxt");
        fs::create_dir_all(&next).unwrap();
        fs::write(
            next.join("package.json"),
            r#"{"dependencies":{"next":"16"}}"#,
        )
        .unwrap();
        assert_eq!(detect_project_framework(&next).as_deref(), Some("nextjs"));
    }
}
