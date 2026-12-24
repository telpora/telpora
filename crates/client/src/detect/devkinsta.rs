//! DevKinsta local WordPress development environment detector.
//!
//! Verified against official Kinsta documentation:
//! - macOS: `~/Library/Application Support/DevKinsta/config.json`
//! - Windows: `%APPDATA%\DevKinsta\config.json`
//! - Linux: `~/.config/DevKinsta/config.json`
//! - Schema: `sites[]` containing `siteName`, `domain`, `ssl`, optional `path`
//!   (default site folder `~/DevKinsta/public/<siteName>`).

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, path_matches_project, qualify_domain,
    read_config_bounded, sanitize_host_for_cert, site_name_from_domain,
};

fn devkinsta_config_path(_home: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        Some(_home.join("Library/Application Support/DevKinsta/config.json"))
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
        Some(PathBuf::from(appdata).join("DevKinsta/config.json"))
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let cfg = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| _home.join(".config"));
        Some(cfg.join("DevKinsta/config.json"))
    }
}

/// Lists all DevKinsta sites from a specific `config.json`.
#[must_use]
pub fn list_devkinsta_sites_in(config_path: &Path, home: Option<&Path>) -> Vec<LocalSite> {
    let Some(raw) = read_config_bounded(config_path) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(sites) = val.get("sites").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for entry in sites {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let site_name = obj
            .get("siteName")
            .or_else(|| obj.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let domain_raw = obj.get("domain").and_then(Value::as_str).or(site_name);
        let Some(domain) = domain_raw.and_then(|d| qualify_domain(d, "local")) else {
            continue;
        };
        let path = obj
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                let name = site_name?;
                Some(home?.join("DevKinsta/public").join(name))
            })
            .unwrap_or_default();

        let tls = obj
            .get("ssl")
            .or_else(|| obj.get("https"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let (url, port) = build_site_url(&domain, tls, 80, 443);

        out.push(LocalSite {
            provider: LocalProvider::DevKinsta,
            site_name: site_name
                .map(str::to_ascii_lowercase)
                .unwrap_or_else(|| site_name_from_domain(&domain)),
            domain,
            extra_domains: Vec::new(),
            url,
            tls,
            port,
            path: crate::clean_canonical(path),
            paused: false,
            explicit: true,
            detail: Some("wordpress".to_owned()),
        });
    }
    out
}

/// Detects whether `cwd` belongs to a DevKinsta site.
#[must_use]
pub fn detect_devkinsta(cwd: &Path) -> Option<LocalSite> {
    let home = dirs::home_dir()?;
    let cfg = devkinsta_config_path(&home)?;
    detect_devkinsta_in(cwd, &cfg, Some(&home))
}

/// Testable variant of [`detect_devkinsta`].
#[must_use]
pub fn detect_devkinsta_in(
    cwd: &Path,
    config_path: &Path,
    home: Option<&Path>,
) -> Option<LocalSite> {
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    list_devkinsta_sites_in(config_path, home)
        .into_iter()
        .find(|s| !s.path.as_os_str().is_empty() && path_matches_project(&cwd_canon, &s.path))
}

/// Lists all discovered DevKinsta sites.
#[must_use]
pub fn list_devkinsta_sites() -> Vec<LocalSite> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let Some(cfg) = devkinsta_config_path(&home) else {
        return Vec::new();
    };
    list_devkinsta_sites_in(&cfg, Some(&home))
}

/// Checks whether `host` has SSL enabled in DevKinsta `config.json`.
#[must_use]
pub fn has_devkinsta_tls_cert(host: &str) -> bool {
    let Some(home) = dirs::home_dir() else {
        return false;
    };
    let Some(cfg) = devkinsta_config_path(&home) else {
        return false;
    };
    has_devkinsta_tls_cert_in(host, &cfg)
}

/// Testable variant of [`has_devkinsta_tls_cert`].
#[must_use]
pub fn has_devkinsta_tls_cert_in(host: &str, config_path: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    list_devkinsta_sites_in(config_path, None)
        .into_iter()
        .any(|s| s.tls && s.domain.eq_ignore_ascii_case(&clean))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn devkinsta_detects_sites_default_path_and_ssl() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let cfg = tmp.path().join("config.json");
        let site_dir = home.join("DevKinsta/public/kinsta-shop");
        fs::create_dir_all(&site_dir).unwrap();

        fs::write(
            &cfg,
            serde_json::json!({
                "sites": [
                    { "siteName": "kinsta-shop", "domain": "kinsta-shop.local", "ssl": true }
                ]
            })
            .to_string(),
        )
        .unwrap();

        let hit = detect_devkinsta_in(&site_dir, &cfg, Some(&home)).unwrap();
        assert_eq!(hit.provider, LocalProvider::DevKinsta);
        assert_eq!(hit.url, "https://kinsta-shop.local");
        assert!(hit.tls);

        assert!(has_devkinsta_tls_cert_in("kinsta-shop.local", &cfg));
        assert!(!has_devkinsta_tls_cert_in("../escape", &cfg));
    }

    #[test]
    fn devkinsta_degrades_on_malformed_json() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("config.json");
        fs::write(&cfg, "not json").unwrap();
        assert!(list_devkinsta_sites_in(&cfg, None).is_empty());
    }
}
