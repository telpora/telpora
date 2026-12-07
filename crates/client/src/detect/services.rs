//! Unified local service discovery combining live localhost TCP listeners, Laravel Herd/Valet
//! sites, and Docker Compose manifests for Desktop Quick Share and MCP `services_discover`.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::detect::detect_local_servers;
use crate::detect::docker::detect_docker_compose_ports;
use crate::detect::herd::list_all_herd_sites;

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
}

/// Discovers running localhost dev servers, Herd/Valet `.test` sites, and Docker Compose services.
pub async fn discover_local_services(extra_dirs: &[PathBuf]) -> Vec<DiscoveredService> {
    let mut out = Vec::new();

    for srv in detect_local_servers(Duration::from_millis(120)).await {
        out.push(DiscoveredService {
            id: format!("port:{}", srv.port),
            name: srv
                .hint
                .clone()
                .unwrap_or_else(|| format!("Localhost :{}", srv.port)),
            source: "localhost".to_owned(),
            target_url: format!("http://127.0.0.1:{}", srv.port),
            port: Some(srv.port),
            hint: srv.hint,
        });
    }

    for site in list_all_herd_sites() {
        out.push(DiscoveredService {
            id: format!("herd:{}", site.site_name),
            name: site.domain.clone(),
            source: "herd_valet".to_owned(),
            target_url: site.url,
            port: Some(if site.tls { 443 } else { 80 }),
            hint: Some(if site.tls {
                "Laravel Herd/Valet (HTTPS)".to_owned()
            } else {
                "Laravel Herd/Valet".to_owned()
            }),
        });
    }

    for dir in extra_dirs {
        for dp in detect_docker_compose_ports(dir) {
            out.push(DiscoveredService {
                id: format!("docker:{}:{}", dp.service, dp.host_port),
                name: format!("{} (:{}->{})", dp.service, dp.host_port, dp.container_port),
                source: "docker_compose".to_owned(),
                target_url: format!("http://127.0.0.1:{}", dp.host_port),
                port: Some(dp.host_port),
                hint: Some(format!("Docker Compose ({})", dir.display())),
            });
        }
    }

    out
}
