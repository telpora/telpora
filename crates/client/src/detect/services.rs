//! Unified local service discovery combining live localhost TCP listeners,
//! all installed local dev environment sites (Lerd, Yerd, Herd, Valet, Flock,
//! DDEV, Lando, LocalWP, DevKinsta, ServBay, Laragon, FlyEnv, MAMP, XAMPP,
//! Homebrew), and Docker/Podman Compose manifests for Desktop Quick Share & MCP.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::detect::docker::detect_docker_compose_ports;
use crate::detect::site::{LocalSite, detect_project_favicon, detect_project_framework};
use crate::detect::{detect_local_servers, list_all_local_sites};
use crate::targets::{SavedTarget, TargetKind, canonical_target_key};

/// A locally running or configured development service that can be shared with 1 click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredService {
    pub id: String,
    pub name: String,
    pub source: String,
    pub target_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framework: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_target: Option<SavedTarget>,
}

/// Converts a discovered [`LocalSite`] into a [`DiscoveredService`] for Desktop / MCP.
#[must_use]
pub fn local_site_to_service(site: LocalSite) -> DiscoveredService {
    let framework = site
        .detail
        .clone()
        .or_else(|| detect_project_framework(&site.path));
    let favicon = detect_project_favicon(&site.path);

    let mut tags = Vec::new();
    if let Some(ref fw) = framework {
        tags.push(fw.clone());
    }
    if site.tls {
        tags.push("HTTPS".to_owned());
    }
    if site.paused {
        tags.push("Paused".to_owned());
    }
    let hint = if tags.is_empty() {
        site.provider.display_name().to_owned()
    } else {
        format!("{} ({})", site.provider.display_name(), tags.join(" · "))
    };

    let path = if site.path.as_os_str().is_empty() {
        None
    } else {
        Some(site.path.display().to_string())
    };

    let target_key = canonical_target_key(TargetKind::Http, &site.url).ok();

    DiscoveredService {
        id: format!("{}:{}:{}", site.provider.id(), site.domain, site.port),
        name: site.domain,
        source: site.provider.id().to_owned(),
        target_url: site.url,
        port: Some(site.port),
        hint: Some(hint),
        path,
        tls: Some(site.tls),
        paused: if site.paused { Some(true) } else { None },
        framework,
        favicon,
        target_key,
        saved_target: None,
    }
}

/// Discovers running localhost dev servers, all local dev environment sites,
/// and Docker/Podman Compose services.
pub async fn discover_local_services(extra_dirs: &[PathBuf]) -> Vec<DiscoveredService> {
    let mut out = Vec::new();

    for srv in detect_local_servers(Duration::from_millis(120)).await {
        let target_url = format!("http://{}", srv.addr);
        let target_key = canonical_target_key(TargetKind::Http, &target_url).ok();
        out.push(DiscoveredService {
            id: format!("port:{}", srv.port),
            name: srv
                .hint
                .clone()
                .unwrap_or_else(|| format!("Localhost :{}", srv.port)),
            source: "localhost".to_owned(),
            target_url,
            port: Some(srv.port),
            hint: srv.hint,
            path: None,
            tls: Some(false),
            paused: None,
            framework: None,
            favicon: None,
            target_key,
            saved_target: None,
        });
    }

    for site in list_all_local_sites() {
        out.push(local_site_to_service(site));
    }

    for dir in extra_dirs {
        let fw = detect_project_framework(dir);
        let fav = detect_project_favicon(dir);
        for dp in detect_docker_compose_ports(dir) {
            let target_url = format!("http://127.0.0.1:{}", dp.host_port);
            let target_key = canonical_target_key(TargetKind::Http, &target_url).ok();
            out.push(DiscoveredService {
                id: format!("docker:{}:{}", dp.service, dp.host_port),
                name: format!("{} (:{}->{})", dp.service, dp.host_port, dp.container_port),
                source: "docker_compose".to_owned(),
                target_url,
                port: Some(dp.host_port),
                hint: Some(format!("Docker Compose ({})", dir.display())),
                path: Some(dir.display().to_string()),
                tls: Some(false),
                paused: None,
                framework: fw.clone(),
                favicon: fav.clone(),
                target_key,
                saved_target: None,
            });
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::site::LocalProvider;

    #[test]
    fn paused_lerd_site_carries_paused_flag_and_hint() {
        let svc = local_site_to_service(LocalSite {
            provider: LocalProvider::Lerd,
            site_name: "sleeping".to_owned(),
            domain: "sleeping.test".to_owned(),
            extra_domains: Vec::new(),
            url: "https://sleeping.test".to_owned(),
            tls: true,
            port: 443,
            path: PathBuf::from("/tmp/sleeping"),
            paused: true,
            explicit: true,
            detail: Some("laravel".to_owned()),
        });
        assert_eq!(svc.source, "lerd");
        assert_eq!(svc.paused, Some(true));
        assert_eq!(svc.tls, Some(true));
        assert_eq!(svc.hint.as_deref(), Some("Lerd (laravel · HTTPS · Paused)"));
    }
}
