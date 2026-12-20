//! Lando (`github.com/lando/lando`, `docs.lando.dev`) local Docker development environment detector.
//!
//! Verified against official Lando documentation:
//! - Project config: `.lando.yml` + `.lando.local.yml` (`name`, `recipe`, `proxy`)
//! - Global config: `~/.lando/config.yml` (`domain`, default `"lndo.site"`)
//! - Global cache registry: `~/.lando/cache/registry` (JSON array of `{ name, dir }`)
//! - Certs directory: `~/.lando/certs/`

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value as JsonValue;

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, has_cert_in_dir, path_matches_project,
    qualify_domain, read_config_bounded, sanitize_host_for_cert, site_name_from_domain,
};

#[derive(Debug, Default, Deserialize)]
struct LandoGlobalConfig {
    #[serde(default)]
    domain: Option<String>,
}

impl LandoGlobalConfig {
    fn tld(&self) -> String {
        self.domain
            .as_deref()
            .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "lndo.site".to_owned())
    }
}

#[derive(Debug, Default, Deserialize)]
struct LandoProjectYaml {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    recipe: Option<String>,
    #[serde(default)]
    proxy: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone)]
struct LandoRegistryEntry {
    name: String,
    dir: PathBuf,
}

fn default_lando_dir() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join(".lando"))
}

fn load_global_config(lando_dir: &Path) -> LandoGlobalConfig {
    read_config_bounded(&lando_dir.join("config.yml"))
        .and_then(|raw| serde_saphyr::from_str::<LandoGlobalConfig>(&raw).ok())
        .unwrap_or_default()
}

fn load_registry(lando_dir: &Path) -> Vec<LandoRegistryEntry> {
    let Some(raw) = read_config_bounded(&lando_dir.join("cache/registry")) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<JsonValue>(&raw) else {
        return Vec::new();
    };
    let arr = val
        .as_array()
        .or_else(|| val.get("apps").and_then(JsonValue::as_array));
    let Some(items) = arr else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let name = item.get("name").and_then(JsonValue::as_str)?.trim();
            let dir = item.get("dir").and_then(JsonValue::as_str)?.trim();
            if name.is_empty() || dir.is_empty() {
                return None;
            }
            Some(LandoRegistryEntry {
                name: name.to_ascii_lowercase(),
                dir: PathBuf::from(dir),
            })
        })
        .collect()
}

fn load_project_yaml(dir: &Path) -> Option<LandoProjectYaml> {
    let base = read_config_bounded(&dir.join(".lando.yml"))
        .and_then(|raw| serde_saphyr::from_str::<LandoProjectYaml>(&raw).ok());
    let local = read_config_bounded(&dir.join(".lando.local.yml"))
        .and_then(|raw| serde_saphyr::from_str::<LandoProjectYaml>(&raw).ok());

    match (base, local) {
        (None, None) => None,
        (Some(b), None) => Some(b),
        (None, Some(l)) => Some(l),
        (Some(mut b), Some(l)) => {
            if l.name.is_some() {
                b.name = l.name;
            }
            if l.recipe.is_some() {
                b.recipe = l.recipe;
            }
            for (k, v) in l.proxy {
                b.proxy.insert(k, v);
            }
            Some(b)
        }
    }
}

fn site_from_project_dir(
    project_dir: &Path,
    fallback_name: Option<&str>,
    tld: &str,
) -> Option<LocalSite> {
    let yaml = load_project_yaml(project_dir)?;
    let canon = crate::clean_canonical(project_dir.to_path_buf());
    let name = yaml
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(fallback_name)
        .map(str::to_ascii_lowercase)?;

    let mut domains = Vec::new();
    if let Some(default_domain) = qualify_domain(&name, tld) {
        domains.push(default_domain);
    }
    for host_list in yaml.proxy.values() {
        for raw_host in host_list {
            if let Some(q) = qualify_domain(raw_host, tld)
                && !domains.contains(&q)
            {
                domains.push(q);
            }
        }
    }
    if domains.is_empty() {
        return None;
    }

    let primary = domains.remove(0);
    let (url, port) = build_site_url(&primary, true, 80, 443);

    Some(LocalSite {
        provider: LocalProvider::Lando,
        site_name: site_name_from_domain(&primary),
        domain: primary,
        extra_domains: domains,
        url,
        tls: true,
        port,
        path: canon,
        paused: false,
        explicit: true,
        detail: yaml.recipe.filter(|r| !r.trim().is_empty()),
    })
}

/// Detects an explicit `.lando.yml` in `cwd`.
#[must_use]
pub fn detect_lando_project_marker(cwd: &Path) -> Option<LocalSite> {
    let lando_dir = default_lando_dir();
    detect_lando_project_marker_in(cwd, lando_dir.as_deref())
}

/// Testable variant of [`detect_lando_project_marker`].
#[must_use]
pub fn detect_lando_project_marker_in(cwd: &Path, lando_dir: Option<&Path>) -> Option<LocalSite> {
    let tld = lando_dir.map(load_global_config).unwrap_or_default().tld();
    site_from_project_dir(cwd, None, &tld)
}

/// Detects whether `cwd` is a Lando app (marker or global `~/.lando/cache/registry`).
#[must_use]
pub fn detect_lando(cwd: &Path) -> Option<LocalSite> {
    let lando_dir = default_lando_dir()?;
    detect_lando_in(cwd, &lando_dir)
}

/// Testable variant of [`detect_lando`].
#[must_use]
pub fn detect_lando_in(cwd: &Path, lando_dir: &Path) -> Option<LocalSite> {
    let tld = load_global_config(lando_dir).tld();
    if let Some(site) = site_from_project_dir(cwd, None, &tld) {
        return Some(site);
    }

    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    for entry in load_registry(lando_dir) {
        if path_matches_project(&cwd_canon, &entry.dir) {
            if let Some(site) = site_from_project_dir(&entry.dir, Some(&entry.name), &tld) {
                return Some(site);
            }
            let domain = qualify_domain(&entry.name, &tld)?;
            let (url, port) = build_site_url(&domain, true, 80, 443);
            return Some(LocalSite {
                provider: LocalProvider::Lando,
                site_name: entry.name,
                domain,
                extra_domains: Vec::new(),
                url,
                tls: true,
                port,
                path: crate::clean_canonical(entry.dir),
                paused: false,
                explicit: true,
                detail: None,
            });
        }
    }
    None
}

/// Lists all Lando apps recorded in `~/.lando/cache/registry`.
#[must_use]
pub fn list_lando_sites() -> Vec<LocalSite> {
    let Some(lando_dir) = default_lando_dir() else {
        return Vec::new();
    };
    list_lando_sites_in(&lando_dir)
}

/// Testable variant of [`list_lando_sites`].
#[must_use]
pub fn list_lando_sites_in(lando_dir: &Path) -> Vec<LocalSite> {
    let tld = load_global_config(lando_dir).tld();
    let mut out = Vec::new();

    for entry in load_registry(lando_dir) {
        if !entry.dir.is_dir() {
            continue;
        }
        if let Some(site) = site_from_project_dir(&entry.dir, Some(&entry.name), &tld) {
            out.push(site);
        } else if let Some(domain) = qualify_domain(&entry.name, &tld) {
            let (url, port) = build_site_url(&domain, true, 80, 443);
            out.push(LocalSite {
                provider: LocalProvider::Lando,
                site_name: entry.name,
                domain,
                extra_domains: Vec::new(),
                url,
                tls: true,
                port,
                path: crate::clean_canonical(entry.dir),
                paused: false,
                explicit: true,
                detail: None,
            });
        }
    }
    out
}

/// Checks whether `host` has a Lando TLS cert or matches a registered Lando app domain.
#[must_use]
pub fn has_lando_tls_cert(host: &str) -> bool {
    let Some(lando_dir) = default_lando_dir() else {
        return false;
    };
    has_lando_tls_cert_in(host, &lando_dir)
}

/// Testable variant of [`has_lando_tls_cert`].
#[must_use]
pub fn has_lando_tls_cert_in(host: &str, lando_dir: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    if has_cert_in_dir(&lando_dir.join("certs"), &clean) {
        return true;
    }
    list_lando_sites_in(lando_dir).into_iter().any(|s| {
        s.domain.eq_ignore_ascii_case(&clean)
            || s.extra_domains
                .iter()
                .any(|d| d.eq_ignore_ascii_case(&clean))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn lando_detects_yaml_local_override_registry_and_tls() {
        let tmp = tempfile::tempdir().unwrap();
        let lando_dir = tmp.path().join(".lando");
        let app = tmp.path().join("my-wp");
        fs::create_dir_all(lando_dir.join("cache")).unwrap();
        fs::create_dir_all(lando_dir.join("certs")).unwrap();
        fs::create_dir_all(&app).unwrap();

        fs::write(lando_dir.join("config.yml"), "domain: lndo.site\n").unwrap();
        fs::write(
            lando_dir.join("cache/registry"),
            serde_json::json!([
                { "name": "my-wp", "dir": app.display().to_string() }
            ])
            .to_string(),
        )
        .unwrap();
        fs::write(
            app.join(".lando.yml"),
            "name: my-wp\nrecipe: wordpress\nproxy:\n  appserver:\n    - wp.lndo.site\n",
        )
        .unwrap();

        let hit = detect_lando_in(&app, &lando_dir).unwrap();
        assert_eq!(hit.provider, LocalProvider::Lando);
        assert_eq!(hit.domain, "my-wp.lndo.site");
        assert_eq!(hit.url, "https://my-wp.lndo.site");
        assert_eq!(hit.detail.as_deref(), Some("wordpress"));
        assert!(hit.extra_domains.contains(&"wp.lndo.site".to_owned()));

        assert_eq!(list_lando_sites_in(&lando_dir).len(), 1);
        assert!(has_lando_tls_cert_in("my-wp.lndo.site", &lando_dir));
        assert!(!has_lando_tls_cert_in("../escape", &lando_dir));
    }

    #[test]
    fn lando_degrades_gracefully_on_malformed_files() {
        let tmp = tempfile::tempdir().unwrap();
        let lando_dir = tmp.path().join(".lando");
        let app = tmp.path().join("bad");
        fs::create_dir_all(lando_dir.join("cache")).unwrap();
        fs::create_dir_all(&app).unwrap();
        fs::write(lando_dir.join("cache/registry"), "{not json").unwrap();
        fs::write(app.join(".lando.yml"), ":::bad").unwrap();

        assert!(detect_lando_in(&app, &lando_dir).is_none());
        assert!(list_lando_sites_in(&lando_dir).is_empty());
    }
}
