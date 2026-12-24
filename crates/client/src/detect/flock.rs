//! Flock (`github.com/flock-php/flock`, `flockphp.com`) local PHP development environment detector.
//!
//! Verified from official Flock documentation:
//! - macOS: `~/Library/Application Support/Flock/config.json` (+ `~/.config/flock/config.json`)
//! - Windows: `%APPDATA%\Flock\config.json`
//! - Linux: `~/.local/share/flock/config.json` (+ `~/.config/flock/config.json`)
//! - Default TLD: `.test`
//!
//! Best-effort resilient JSON schema:
//! - Exact internal JSON key names inside Flock's daemon-managed `config.json` were not
//!   publicly documented verbatim; we parse common key variants (`parked`/`parked_paths`/
//!   `parked_directories`/`paths`, `sites`/`links`, `secured`/`https`/`tls`/`ssl`) safely.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, has_cert_in_dir, match_parked_cwd,
    path_matches_project, qualify_domain, read_config_bounded, sanitize_host_for_cert,
    scan_parked_subdirs, site_name_from_domain,
};

fn flock_config_paths(_home: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(target_os = "macos")]
    {
        paths.push(_home.join("Library/Application Support/Flock/config.json"));
        paths.push(_home.join(".config/flock/config.json"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            paths.push(PathBuf::from(appdata).join("Flock/config.json"));
        }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let data = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| _home.join(".local/share"));
        let cfg = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| _home.join(".config"));
        paths.push(data.join("flock/config.json"));
        paths.push(cfg.join("flock/config.json"));
    }
    paths
}

struct FlockParsed {
    tld: String,
    http_port: u16,
    https_port: u16,
    parked: Vec<PathBuf>,
    explicit_sites: Vec<LocalSite>,
}

fn parse_flock_config(config_path: &Path) -> Option<FlockParsed> {
    let raw = read_config_bounded(config_path)?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let certs_dir = config_path.parent().map(|p| p.join("certs"));

    let tld = val
        .get("tld")
        .and_then(Value::as_str)
        .unwrap_or("test")
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let tld = if tld.is_empty() {
        "test".to_owned()
    } else {
        tld
    };

    let http_port = val
        .get("http_port")
        .and_then(Value::as_u64)
        .and_then(|n| u16::try_from(n).ok())
        .unwrap_or(80);
    let https_port = val
        .get("https_port")
        .and_then(Value::as_u64)
        .and_then(|n| u16::try_from(n).ok())
        .unwrap_or(443);

    let mut parked = Vec::new();
    for key in ["parked", "parked_paths", "parked_directories", "paths"] {
        if let Some(arr) = val.get(key).and_then(Value::as_array) {
            for item in arr {
                if let Some(s) = item.as_str().filter(|s| !s.trim().is_empty()) {
                    parked.push(PathBuf::from(s));
                }
            }
        }
    }

    let mut explicit_sites = Vec::new();
    for key in ["sites", "links"] {
        if let Some(node) = val.get(key) {
            extract_flock_sites(
                node,
                &tld,
                http_port,
                https_port,
                certs_dir.as_deref(),
                &mut explicit_sites,
            );
        }
    }

    Some(FlockParsed {
        tld,
        http_port,
        https_port,
        parked,
        explicit_sites,
    })
}

fn extract_flock_sites(
    node: &Value,
    tld: &str,
    http_port: u16,
    https_port: u16,
    certs_dir: Option<&Path>,
    out: &mut Vec<LocalSite>,
) {
    let mut parse_one = |key_name: Option<&str>, item: &Value| {
        let Some(obj) = item.as_object() else {
            return;
        };
        let Some(path_str) = obj
            .get("path")
            .or_else(|| obj.get("dir"))
            .or_else(|| obj.get("root"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        let path = crate::clean_canonical(PathBuf::from(path_str));
        let mut domains = Vec::new();
        if let Some(d) = obj.get("domain").and_then(Value::as_str)
            && let Some(q) = qualify_domain(d, tld)
        {
            domains.push(q);
        }
        if let Some(arr) = obj.get("domains").and_then(Value::as_array) {
            for v in arr {
                if let Some(s) = v.as_str()
                    && let Some(q) = qualify_domain(s, tld)
                    && !domains.contains(&q)
                {
                    domains.push(q);
                }
            }
        }
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .or(key_name)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_ascii_lowercase)
            });
        if domains.is_empty()
            && let Some(ref n) = name
            && let Some(q) = qualify_domain(n, tld)
        {
            domains.push(q);
        }
        if domains.is_empty() {
            return;
        }
        let primary = domains.remove(0);
        let tls = obj
            .get("secured")
            .or_else(|| obj.get("https"))
            .or_else(|| obj.get("tls"))
            .or_else(|| obj.get("ssl"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || certs_dir.is_some_and(|dir| has_cert_in_dir(dir, &primary));
        let (url, port) = build_site_url(&primary, tls, http_port, https_port);
        out.push(LocalSite {
            provider: LocalProvider::Flock,
            site_name: name.unwrap_or_else(|| site_name_from_domain(&primary)),
            domain: primary,
            extra_domains: domains,
            url,
            tls,
            port,
            path,
            paused: false,
            explicit: true,
            detail: None,
        });
    };

    if let Some(arr) = node.as_array() {
        for item in arr {
            parse_one(None, item);
        }
    } else if let Some(map) = node.as_object() {
        for (k, v) in map {
            parse_one(Some(k), v);
        }
    }
}

/// Detects whether `cwd` is served by Flock.
#[must_use]
pub fn detect_flock(cwd: &Path) -> Option<LocalSite> {
    let home = dirs::home_dir()?;
    for cfg in flock_config_paths(&home) {
        if let Some(site) = detect_flock_in(cwd, &cfg) {
            return Some(site);
        }
    }
    None
}

/// Testable variant of [`detect_flock`].
#[must_use]
pub fn detect_flock_in(cwd: &Path, config_path: &Path) -> Option<LocalSite> {
    let parsed = parse_flock_config(config_path)?;
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    for site in parsed.explicit_sites {
        if path_matches_project(&cwd_canon, &site.path) {
            return Some(site);
        }
    }
    let certs_dir = config_path.parent().map(|p| p.join("certs"));
    for parked in &parsed.parked {
        if let Some((dir_name, path)) = match_parked_cwd(&cwd_canon, parked) {
            let domain = qualify_domain(&dir_name, &parsed.tld)?;
            let tls = certs_dir
                .as_deref()
                .is_some_and(|dir| has_cert_in_dir(dir, &domain));
            let (url, port) = build_site_url(&domain, tls, parsed.http_port, parsed.https_port);
            return Some(LocalSite {
                provider: LocalProvider::Flock,
                site_name: dir_name,
                domain,
                extra_domains: Vec::new(),
                url,
                tls,
                port,
                path,
                paused: false,
                explicit: false,
                detail: None,
            });
        }
    }
    None
}

/// Lists all discovered Flock sites.
#[must_use]
pub fn list_flock_sites() -> Vec<LocalSite> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for cfg in flock_config_paths(&home) {
        out.extend(list_flock_sites_in(&cfg));
    }
    out
}

/// Testable variant of [`list_flock_sites`].
#[must_use]
pub fn list_flock_sites_in(config_path: &Path) -> Vec<LocalSite> {
    let Some(parsed) = parse_flock_config(config_path) else {
        return Vec::new();
    };
    let certs_dir = config_path.parent().map(|p| p.join("certs"));
    let mut out = parsed.explicit_sites;

    for parked in &parsed.parked {
        for (dir_name, path) in scan_parked_subdirs(parked) {
            if let Some(domain) = qualify_domain(&dir_name, &parsed.tld) {
                let tls = certs_dir
                    .as_deref()
                    .is_some_and(|dir| has_cert_in_dir(dir, &domain));
                let (url, port) = build_site_url(&domain, tls, parsed.http_port, parsed.https_port);
                out.push(LocalSite {
                    provider: LocalProvider::Flock,
                    site_name: dir_name,
                    domain,
                    extra_domains: Vec::new(),
                    url,
                    tls,
                    port,
                    path,
                    paused: false,
                    explicit: false,
                    detail: None,
                });
            }
        }
    }
    out
}

/// Checks whether `host` has a Flock TLS cert or is marked secured in `config.json`.
#[must_use]
pub fn has_flock_tls_cert(host: &str) -> bool {
    let Some(home) = dirs::home_dir() else {
        return false;
    };
    flock_config_paths(&home)
        .into_iter()
        .any(|cfg| has_flock_tls_cert_in(host, &cfg))
}

/// Testable variant of [`has_flock_tls_cert`].
#[must_use]
pub fn has_flock_tls_cert_in(host: &str, config_path: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    if let Some(certs_dir) = config_path.parent().map(|p| p.join("certs"))
        && has_cert_in_dir(&certs_dir, &clean)
    {
        return true;
    }
    let Some(parsed) = parse_flock_config(config_path) else {
        return false;
    };
    parsed.explicit_sites.into_iter().any(|s| {
        s.tls
            && (s.domain.eq_ignore_ascii_case(&clean)
                || s.extra_domains
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&clean)))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn flock_detects_linked_parked_and_tls() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("config.json");
        let parked = tmp.path().join("code");
        let blog = parked.join("blog");
        let api = tmp.path().join("api-srv");
        fs::create_dir_all(&blog).unwrap();
        fs::create_dir_all(&api).unwrap();

        fs::write(
            &cfg,
            serde_json::json!({
                "tld": "test",
                "parked": [parked.display().to_string()],
                "sites": [
                    { "name": "api", "path": api.display().to_string(), "secured": true }
                ]
            })
            .to_string(),
        )
        .unwrap();

        let hit_api = detect_flock_in(&api, &cfg).unwrap();
        assert_eq!(hit_api.provider, LocalProvider::Flock);
        assert_eq!(hit_api.url, "https://api.test");
        assert!(hit_api.tls);

        let hit_blog = detect_flock_in(&blog, &cfg).unwrap();
        assert_eq!(hit_blog.url, "http://blog.test");
        assert!(!hit_blog.explicit);

        assert_eq!(list_flock_sites_in(&cfg).len(), 2);
        assert!(has_flock_tls_cert_in("api.test", &cfg));
        assert!(!has_flock_tls_cert_in("../escape", &cfg));
    }

    #[test]
    fn flock_degrades_on_malformed_json() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("config.json");
        fs::write(&cfg, "{bad json").unwrap();
        assert!(list_flock_sites_in(&cfg).is_empty());
    }
}
