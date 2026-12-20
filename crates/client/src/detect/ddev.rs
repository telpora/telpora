//! DDEV (`github.com/ddev/ddev`) local container development environment detector.
//!
//! Verified against official DDEV documentation (`ddev.com`):
//! - Global config: `~/.ddev/global_config.yaml` (`project_tld`, `router_http_port`, `router_https_port`)
//! - Global project registry: `~/.ddev/project_list.yaml` (`project_list: { <name>: { approot } }`)
//! - Project config: `<approot>/.ddev/config.yaml` (`name`, `type`, `project_tld`,
//!   `router_http_port`, `router_https_port`, `additional_hostnames`, `additional_fqdns`)
//! - Router TLS certs: `~/.ddev/traefik/certs/`

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, has_cert_in_dir, path_matches_project,
    qualify_domain, read_config_bounded, sanitize_host_for_cert,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum PortVal {
    Num(u16),
    Str(String),
}

impl PortVal {
    fn as_u16(&self) -> Option<u16> {
        match self {
            Self::Num(n) if *n > 0 => Some(*n),
            Self::Str(s) => s.trim().parse::<u16>().ok().filter(|&n| n > 0),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct DdevGlobalConfig {
    #[serde(default)]
    project_tld: Option<String>,
    #[serde(default)]
    router_http_port: Option<PortVal>,
    #[serde(default)]
    router_https_port: Option<PortVal>,
}

impl DdevGlobalConfig {
    fn tld(&self) -> String {
        self.project_tld
            .as_deref()
            .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "ddev.site".to_owned())
    }

    fn http_port(&self) -> u16 {
        self.router_http_port
            .as_ref()
            .and_then(PortVal::as_u16)
            .unwrap_or(80)
    }

    fn https_port(&self) -> u16 {
        self.router_https_port
            .as_ref()
            .and_then(PortVal::as_u16)
            .unwrap_or(443)
    }
}

#[derive(Debug, Default, Deserialize)]
struct DdevProjectListFile {
    #[serde(default)]
    project_list: HashMap<String, DdevProjectListEntry>,
}

#[derive(Debug, Default, Deserialize)]
struct DdevProjectListEntry {
    #[serde(default)]
    approot: PathBuf,
}

#[derive(Debug, Default, Deserialize)]
struct DdevProjectConfig {
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "type", default)]
    project_type: Option<String>,
    #[serde(default)]
    project_tld: Option<String>,
    #[serde(default)]
    router_http_port: Option<PortVal>,
    #[serde(default)]
    router_https_port: Option<PortVal>,
    #[serde(default)]
    additional_hostnames: Vec<String>,
    #[serde(default)]
    additional_fqdns: Vec<String>,
}

fn default_ddev_dir() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join(".ddev"))
}

fn load_global_config(ddev_dir: &Path) -> DdevGlobalConfig {
    read_config_bounded(&ddev_dir.join("global_config.yaml"))
        .and_then(|raw| serde_saphyr::from_str::<DdevGlobalConfig>(&raw).ok())
        .unwrap_or_default()
}

fn load_project_list(ddev_dir: &Path) -> HashMap<String, DdevProjectListEntry> {
    let Some(raw) = read_config_bounded(&ddev_dir.join("project_list.yaml")) else {
        return HashMap::new();
    };
    if let Ok(wrapped) = serde_saphyr::from_str::<DdevProjectListFile>(&raw)
        && !wrapped.project_list.is_empty()
    {
        return wrapped.project_list;
    }
    serde_saphyr::from_str::<HashMap<String, DdevProjectListEntry>>(&raw).unwrap_or_default()
}

fn site_from_project_dir(
    project_dir: &Path,
    fallback_name: Option<&str>,
    global: &DdevGlobalConfig,
) -> Option<LocalSite> {
    let raw = read_config_bounded(&project_dir.join(".ddev/config.yaml"))?;
    let cfg = serde_saphyr::from_str::<DdevProjectConfig>(&raw).ok()?;
    let canon = crate::clean_canonical(project_dir.to_path_buf());

    let name = cfg
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(fallback_name)
        .map(str::to_ascii_lowercase)
        .or_else(|| {
            canon
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_ascii_lowercase)
        })?;

    let tld = cfg
        .project_tld
        .as_deref()
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| global.tld());

    let http_port = cfg
        .router_http_port
        .as_ref()
        .and_then(PortVal::as_u16)
        .unwrap_or_else(|| global.http_port());
    let https_port = cfg
        .router_https_port
        .as_ref()
        .and_then(PortVal::as_u16)
        .unwrap_or_else(|| global.https_port());

    let domain = qualify_domain(&name, &tld)?;
    let mut extra_domains = Vec::new();
    for host in &cfg.additional_hostnames {
        if let Some(q) = qualify_domain(host, &tld)
            && q != domain
            && !extra_domains.contains(&q)
        {
            extra_domains.push(q);
        }
    }
    for fqdn in &cfg.additional_fqdns {
        if let Some(q) = qualify_domain(fqdn, &tld)
            && q != domain
            && !extra_domains.contains(&q)
        {
            extra_domains.push(q);
        }
    }

    // DDEV router serves HTTPS via mkcert by default.
    let tls = true;
    let (url, port) = build_site_url(&domain, tls, http_port, https_port);

    Some(LocalSite {
        provider: LocalProvider::Ddev,
        site_name: name,
        domain,
        extra_domains,
        url,
        tls,
        port,
        path: canon,
        paused: false,
        explicit: true,
        detail: cfg.project_type.filter(|t| !t.trim().is_empty()),
    })
}

/// Detects an explicit `.ddev/config.yaml` in `cwd`.
#[must_use]
pub fn detect_ddev_project_marker(cwd: &Path) -> Option<LocalSite> {
    let ddev_dir = default_ddev_dir();
    detect_ddev_project_marker_in(cwd, ddev_dir.as_deref())
}

/// Testable variant of [`detect_ddev_project_marker`].
#[must_use]
pub fn detect_ddev_project_marker_in(cwd: &Path, ddev_dir: Option<&Path>) -> Option<LocalSite> {
    let global = ddev_dir.map(load_global_config).unwrap_or_default();
    site_from_project_dir(cwd, None, &global)
}

/// Detects whether `cwd` is a DDEV project (marker or global `project_list.yaml`).
#[must_use]
pub fn detect_ddev(cwd: &Path) -> Option<LocalSite> {
    let ddev_dir = default_ddev_dir()?;
    detect_ddev_in(cwd, &ddev_dir)
}

/// Testable variant of [`detect_ddev`].
#[must_use]
pub fn detect_ddev_in(cwd: &Path, ddev_dir: &Path) -> Option<LocalSite> {
    let global = load_global_config(ddev_dir);
    if let Some(site) = site_from_project_dir(cwd, None, &global) {
        return Some(site);
    }

    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    for (name, entry) in load_project_list(ddev_dir) {
        if !entry.approot.as_os_str().is_empty() && path_matches_project(&cwd_canon, &entry.approot)
        {
            if let Some(site) = site_from_project_dir(&entry.approot, Some(&name), &global) {
                return Some(site);
            }
            let domain = qualify_domain(&name, &global.tld())?;
            let (url, port) =
                build_site_url(&domain, true, global.http_port(), global.https_port());
            return Some(LocalSite {
                provider: LocalProvider::Ddev,
                site_name: name.to_ascii_lowercase(),
                domain,
                extra_domains: Vec::new(),
                url,
                tls: true,
                port,
                path: crate::clean_canonical(entry.approot),
                paused: false,
                explicit: true,
                detail: None,
            });
        }
    }
    None
}

/// Lists all DDEV projects registered in `~/.ddev/project_list.yaml`.
#[must_use]
pub fn list_ddev_sites() -> Vec<LocalSite> {
    let Some(ddev_dir) = default_ddev_dir() else {
        return Vec::new();
    };
    list_ddev_sites_in(&ddev_dir)
}

/// Testable variant of [`list_ddev_sites`].
#[must_use]
pub fn list_ddev_sites_in(ddev_dir: &Path) -> Vec<LocalSite> {
    let global = load_global_config(ddev_dir);
    let mut out = Vec::new();

    for (name, entry) in load_project_list(ddev_dir) {
        if entry.approot.as_os_str().is_empty() || !entry.approot.is_dir() {
            continue;
        }
        if let Some(site) = site_from_project_dir(&entry.approot, Some(&name), &global) {
            out.push(site);
        } else if let Some(domain) = qualify_domain(&name, &global.tld()) {
            let (url, port) =
                build_site_url(&domain, true, global.http_port(), global.https_port());
            out.push(LocalSite {
                provider: LocalProvider::Ddev,
                site_name: name.to_ascii_lowercase(),
                domain,
                extra_domains: Vec::new(),
                url,
                tls: true,
                port,
                path: crate::clean_canonical(entry.approot),
                paused: false,
                explicit: true,
                detail: None,
            });
        }
    }

    out
}

/// Checks whether `host` has a DDEV TLS cert or matches a registered DDEV project domain.
#[must_use]
pub fn has_ddev_tls_cert(host: &str) -> bool {
    let Some(ddev_dir) = default_ddev_dir() else {
        return false;
    };
    has_ddev_tls_cert_in(host, &ddev_dir)
}

/// Testable variant of [`has_ddev_tls_cert`].
#[must_use]
pub fn has_ddev_tls_cert_in(host: &str, ddev_dir: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    if has_cert_in_dir(&ddev_dir.join("traefik/certs"), &clean) {
        return true;
    }
    list_ddev_sites_in(ddev_dir).into_iter().any(|s| {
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
    fn ddev_detects_project_config_custom_port_and_global_registry() {
        let tmp = tempfile::tempdir().unwrap();
        let ddev_dir = tmp.path().join(".ddev");
        let certs = ddev_dir.join("traefik/certs");
        let app = tmp.path().join("drupal-shop");
        fs::create_dir_all(&certs).unwrap();
        fs::create_dir_all(app.join(".ddev")).unwrap();

        fs::write(
            ddev_dir.join("global_config.yaml"),
            "project_tld: ddev.site\nrouter_https_port: \"443\"\n",
        )
        .unwrap();
        fs::write(
            ddev_dir.join("project_list.yaml"),
            format!(
                "project_list:\n  drupal-shop:\n    approot: {}\n",
                app.display()
            ),
        )
        .unwrap();
        fs::write(
            app.join(".ddev/config.yaml"),
            "name: drupal-shop\ntype: drupal11\nrouter_https_port: \"8443\"\nadditional_hostnames:\n  - admin\nadditional_fqdns:\n  - shop.local\n",
        )
        .unwrap();

        let hit = detect_ddev_in(&app, &ddev_dir).unwrap();
        assert_eq!(hit.provider, LocalProvider::Ddev);
        assert_eq!(hit.domain, "drupal-shop.ddev.site");
        assert_eq!(hit.url, "https://drupal-shop.ddev.site:8443");
        assert_eq!(hit.port, 8443);
        assert_eq!(hit.detail.as_deref(), Some("drupal11"));
        assert!(hit.extra_domains.contains(&"admin.ddev.site".to_owned()));
        assert!(hit.extra_domains.contains(&"shop.local".to_owned()));

        let all = list_ddev_sites_in(&ddev_dir);
        assert_eq!(all.len(), 1);
        assert!(has_ddev_tls_cert_in("drupal-shop.ddev.site", &ddev_dir));
        assert!(has_ddev_tls_cert_in("shop.local", &ddev_dir));
        assert!(!has_ddev_tls_cert_in("../escape", &ddev_dir));
    }

    #[test]
    fn ddev_degrades_gracefully_on_malformed_yaml() {
        let tmp = tempfile::tempdir().unwrap();
        let ddev_dir = tmp.path().join(".ddev");
        let app = tmp.path().join("broken");
        fs::create_dir_all(&ddev_dir).unwrap();
        fs::create_dir_all(app.join(".ddev")).unwrap();
        fs::write(ddev_dir.join("project_list.yaml"), ":::bad").unwrap();
        fs::write(app.join(".ddev/config.yaml"), "{{{bad").unwrap();

        assert!(detect_ddev_in(&app, &ddev_dir).is_none());
        assert!(list_ddev_sites_in(&ddev_dir).is_empty());
    }
}
