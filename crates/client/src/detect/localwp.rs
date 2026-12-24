//! LocalWP (Local by Flywheel) local WordPress development environment detector.
//!
//! Verified against official LocalWP (`localwp.com`) configuration layout:
//! - macOS: `~/Library/Application Support/Local/sites.json` (+ legacy `Local by Flywheel`)
//! - Windows: `%APPDATA%\Local\sites.json`
//! - Linux: `$XDG_CONFIG_HOME/Local/sites.json` / `~/.config/Local/sites.json`
//! - Certs: `<local_dir>/run/router/nginx/certs/<domain>.crt`

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, has_cert_in_dir, path_matches_project,
    qualify_domain, read_config_bounded, site_name_from_domain,
};

fn localwp_dirs(_home: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "macos")]
    {
        dirs.push(_home.join("Library/Application Support/Local"));
        dirs.push(_home.join("Library/Application Support/Local by Flywheel"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            let base = PathBuf::from(appdata);
            dirs.push(base.join("Local"));
            dirs.push(base.join("Local by Flywheel"));
        }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let cfg = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| _home.join(".config"));
        dirs.push(cfg.join("Local"));
        dirs.push(cfg.join("Local by Flywheel"));
    }
    dirs
}

fn expand_tilde(raw: &str, home: Option<&Path>) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"))
        && let Some(h) = home
    {
        return h.join(rest);
    }
    PathBuf::from(raw)
}

/// Lists all LocalWP sites from a specific Local app data directory.
#[must_use]
pub fn list_localwp_sites_in(local_dir: &Path, home: Option<&Path>) -> Vec<LocalSite> {
    let Some(raw) = read_config_bounded(&local_dir.join("sites.json")) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(obj) = val.as_object() else {
        return Vec::new();
    };

    let certs_dir = local_dir.join("run/router/nginx/certs");
    let mut out = Vec::new();

    for entry in obj.values() {
        let Some(domain_raw) = entry.get("domain").and_then(Value::as_str) else {
            continue;
        };
        let Some(domain) = qualify_domain(domain_raw, "local") else {
            continue;
        };
        let Some(path_raw) = entry.get("path").and_then(Value::as_str) else {
            continue;
        };
        let path = crate::clean_canonical(expand_tilde(path_raw.trim(), home));
        let tls = has_cert_in_dir(&certs_dir, &domain);
        let (url, port) = build_site_url(&domain, tls, 80, 443);
        let site_name = entry
            .get("name")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| site_name_from_domain(&domain));

        out.push(LocalSite {
            provider: LocalProvider::LocalWp,
            site_name,
            domain,
            extra_domains: Vec::new(),
            url,
            tls,
            port,
            path,
            paused: false,
            explicit: true,
            detail: Some("wordpress".to_owned()),
        });
    }

    out
}

/// Detects whether `cwd` belongs to a LocalWP site (site root or `app/public`).
#[must_use]
pub fn detect_localwp(cwd: &Path) -> Option<LocalSite> {
    let home = dirs::home_dir()?;
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    for dir in localwp_dirs(&home) {
        if let Some(site) = detect_localwp_in(&cwd_canon, &dir, Some(&home)) {
            return Some(site);
        }
    }
    None
}

/// Testable variant of [`detect_localwp`].
#[must_use]
pub fn detect_localwp_in(cwd: &Path, local_dir: &Path, home: Option<&Path>) -> Option<LocalSite> {
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    list_localwp_sites_in(local_dir, home)
        .into_iter()
        .find(|s| path_matches_project(&cwd_canon, &s.path))
}

/// Lists all discovered LocalWP sites across standard OS locations.
#[must_use]
pub fn list_localwp_sites() -> Vec<LocalSite> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dir in localwp_dirs(&home) {
        out.extend(list_localwp_sites_in(&dir, Some(&home)));
    }
    out
}

/// Checks whether `host` has a LocalWP router TLS certificate.
#[must_use]
pub fn has_localwp_tls_cert(host: &str) -> bool {
    let Some(home) = dirs::home_dir() else {
        return false;
    };
    localwp_dirs(&home)
        .into_iter()
        .any(|dir| has_cert_in_dir(&dir.join("run/router/nginx/certs"), host))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn localwp_detects_root_and_app_public_with_tilde_and_tls() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let local_dir = tmp.path().join("Local");
        let certs = local_dir.join("run/router/nginx/certs");
        let site_root = home.join("Local Sites/my-blog");
        let app_public = site_root.join("app/public");
        fs::create_dir_all(&certs).unwrap();
        fs::create_dir_all(&app_public).unwrap();
        fs::write(certs.join("my-blog.local.crt"), "cert").unwrap();

        fs::write(
            local_dir.join("sites.json"),
            serde_json::json!({
                "abc-123": {
                    "id": "abc-123",
                    "name": "My Blog",
                    "path": "~/Local Sites/my-blog",
                    "domain": "my-blog.local"
                }
            })
            .to_string(),
        )
        .unwrap();

        let hit_root = detect_localwp_in(&site_root, &local_dir, Some(&home)).unwrap();
        assert_eq!(hit_root.provider, LocalProvider::LocalWp);
        assert_eq!(hit_root.url, "https://my-blog.local");
        assert!(hit_root.tls);

        let hit_pub = detect_localwp_in(&app_public, &local_dir, Some(&home)).unwrap();
        assert_eq!(hit_pub.domain, "my-blog.local");

        assert!(has_cert_in_dir(&certs, "my-blog.local"));
        assert!(!has_cert_in_dir(&certs, "../escape.local"));
    }

    #[test]
    fn localwp_degrades_gracefully_on_malformed_json() {
        let tmp = tempfile::tempdir().unwrap();
        let local_dir = tmp.path().join("Local");
        fs::create_dir_all(&local_dir).unwrap();
        fs::write(local_dir.join("sites.json"), "{broken").unwrap();
        assert!(list_localwp_sites_in(&local_dir, None).is_empty());
    }
}
