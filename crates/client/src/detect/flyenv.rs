//! FlyEnv (formerly PhpWebStudy, `github.com/xpf0000/FlyEnv`) local dev environment detector.
//!
//! Verified against FlyEnv / PhpWebStudy data paths and host schema:
//! - macOS: `~/Library/PhpWebStudy/server/host.json`, `~/Library/Application Support/FlyEnv/server/host.json`
//! - Linux: `~/.config/PhpWebStudy/server/host.json`, `~/.config/FlyEnv/server/host.json`
//! - Windows: `%USERPROFILE%\PhpWebStudy-Data\server\host.json`, `%USERPROFILE%\FlyEnv-Data\server\host.json`
//! - Schema: JSON array of `{ name, alias, root, useSSL, port }` (supports numeric `port`
//!   or `{ nginx, apache, caddy, nginx_ssl, apache_ssl, caddy_ssl }` port objects).

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, path_matches_project, qualify_domain,
    read_config_bounded, sanitize_host_for_cert, site_name_from_domain,
};

fn flyenv_host_json_paths(home: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(target_os = "macos")]
    {
        paths.push(home.join("Library/PhpWebStudy/server/host.json"));
        paths.push(home.join("Library/Application Support/FlyEnv/server/host.json"));
    }
    #[cfg(target_os = "windows")]
    {
        paths.push(home.join("FlyEnv-Data/server/host.json"));
        paths.push(home.join("PhpWebStudy-Data/server/host.json"));
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let cfg = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        paths.push(cfg.join("FlyEnv/server/host.json"));
        paths.push(cfg.join("PhpWebStudy/server/host.json"));
    }
    paths
}

fn parse_port_val(v: &Value) -> Option<u16> {
    v.as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u16>().ok()))
        .filter(|&p| p > 0)
}

fn extract_ports(entry: &Value) -> (u16, u16) {
    let Some(port_val) = entry.get("port") else {
        return (80, 443);
    };
    if let Some(p) = parse_port_val(port_val) {
        return (p, 443);
    }
    let http = port_val
        .get("nginx")
        .or_else(|| port_val.get("caddy"))
        .or_else(|| port_val.get("apache"))
        .and_then(parse_port_val)
        .unwrap_or(80);
    let https = port_val
        .get("nginx_ssl")
        .or_else(|| port_val.get("caddy_ssl"))
        .or_else(|| port_val.get("apache_ssl"))
        .and_then(parse_port_val)
        .unwrap_or(443);
    (http, https)
}

/// Lists all FlyEnv/PhpWebStudy sites from a specific `host.json`.
#[must_use]
pub fn list_flyenv_sites_in(host_json: &Path) -> Vec<LocalSite> {
    let Some(raw) = read_config_bounded(host_json) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for entry in arr {
        let Some(name_raw) = entry.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(domain) = qualify_domain(name_raw, "test") else {
            continue;
        };
        let root = entry
            .get("root")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| crate::clean_canonical(PathBuf::from(s)))
            .unwrap_or_default();

        let mut extra_domains = Vec::new();
        if let Some(alias_raw) = entry.get("alias").and_then(Value::as_str) {
            for tok in alias_raw.split([',', '\n', ' ']) {
                if let Some(q) = qualify_domain(tok, "test")
                    && q != domain
                    && !extra_domains.contains(&q)
                {
                    extra_domains.push(q);
                }
            }
        }

        let tls = entry
            .get("useSSL")
            .or_else(|| entry.get("ssl"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let (http_port, https_port) = extract_ports(entry);
        let (url, port) = build_site_url(&domain, tls, http_port, https_port);

        out.push(LocalSite {
            provider: LocalProvider::FlyEnv,
            site_name: site_name_from_domain(&domain),
            domain,
            extra_domains,
            url,
            tls,
            port,
            path: root,
            paused: false,
            explicit: true,
            detail: None,
        });
    }
    out
}

/// Detects whether `cwd` belongs to a FlyEnv site.
#[must_use]
pub fn detect_flyenv(cwd: &Path) -> Option<LocalSite> {
    let home = dirs::home_dir()?;
    for path in flyenv_host_json_paths(&home) {
        if let Some(site) = detect_flyenv_in(cwd, &path) {
            return Some(site);
        }
    }
    None
}

/// Testable variant of [`detect_flyenv`].
#[must_use]
pub fn detect_flyenv_in(cwd: &Path, host_json: &Path) -> Option<LocalSite> {
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    list_flyenv_sites_in(host_json)
        .into_iter()
        .find(|s| !s.path.as_os_str().is_empty() && path_matches_project(&cwd_canon, &s.path))
}

/// Lists all discovered FlyEnv sites.
#[must_use]
pub fn list_flyenv_sites() -> Vec<LocalSite> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for path in flyenv_host_json_paths(&home) {
        out.extend(list_flyenv_sites_in(&path));
    }
    out
}

/// Checks whether `host` has `useSSL: true` in FlyEnv `host.json`.
#[must_use]
pub fn has_flyenv_tls_cert(host: &str) -> bool {
    let Some(home) = dirs::home_dir() else {
        return false;
    };
    flyenv_host_json_paths(&home)
        .into_iter()
        .any(|p| has_flyenv_tls_cert_in(host, &p))
}

/// Testable variant of [`has_flyenv_tls_cert`].
#[must_use]
pub fn has_flyenv_tls_cert_in(host: &str, host_json: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    list_flyenv_sites_in(host_json).into_iter().any(|s| {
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
    fn flyenv_detects_host_json_ssl_aliases_and_public_docroot() {
        let tmp = tempfile::tempdir().unwrap();
        let host_json = tmp.path().join("host.json");
        let app = tmp.path().join("store");
        let pub_dir = app.join("public");
        fs::create_dir_all(&pub_dir).unwrap();

        fs::write(
            &host_json,
            serde_json::json!([
                {
                    "name": "store.test",
                    "alias": "www.store.test, admin.store.test",
                    "root": pub_dir.display().to_string(),
                    "useSSL": true,
                    "port": { "nginx": 80, "nginx_ssl": 443 }
                }
            ])
            .to_string(),
        )
        .unwrap();

        let hit = detect_flyenv_in(&app, &host_json).unwrap();
        assert_eq!(hit.provider, LocalProvider::FlyEnv);
        assert_eq!(hit.url, "https://store.test");
        assert!(hit.tls);
        assert_eq!(
            hit.extra_domains,
            vec!["www.store.test", "admin.store.test"]
        );

        assert!(has_flyenv_tls_cert_in("store.test", &host_json));
        assert!(has_flyenv_tls_cert_in("admin.store.test", &host_json));
        assert!(!has_flyenv_tls_cert_in("../escape", &host_json));
    }

    #[test]
    fn flyenv_degrades_on_malformed_json() {
        let tmp = tempfile::tempdir().unwrap();
        let host_json = tmp.path().join("host.json");
        fs::write(&host_json, "[broken").unwrap();
        assert!(list_flyenv_sites_in(&host_json).is_empty());
    }
}
