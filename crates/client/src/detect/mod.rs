//! Local dev environment auto-detection:
//! - `detect_local_servers` / `detect_ports` (concurrent 127.0.0.1 probing)
//! - Laravel Herd & Valet `.test` site detection (`herd`)
//! - Docker Compose port discovery (`docker`)
//! - Vite `public/hot` HMR watcher + crash-safe restore (`vite`)
//! - Unified local service discovery for Desktop Quick Share & MCP (`services`)

pub mod docker;
pub mod herd;
pub mod services;
pub mod vite;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;

use crate::detect::docker::detect_docker_compose_ports;
use crate::detect::herd::detect_herd_or_valet;

/// Common localhost development server ports probed by default.
pub const DEFAULT_DEV_PORTS: &[u16] = &[
    3000, // Next.js, Rails, Express, Node
    3001, // Secondary dev server
    4000, // Phoenix, GraphQL, Elixir
    4321, // Astro
    5000, // Flask, .NET, Python
    5173, // Vite
    5174, // Vite secondary
    8000, // Django, FastAPI, Laravel Artisan
    8080, // Go, Spring Boot, generic HTTP
    8888, // Jupyter / generic dev
    9000, // PHP-FPM / generic dev
];

/// A responsive local development server discovered on `127.0.0.1`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedServer {
    pub port: u16,
    pub addr: SocketAddr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    pub latency_ms: u64,
}

/// Auto-detected project target for zero-argument `telpora share`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DetectedTarget {
    HerdOrValet {
        site_name: String,
        url: String,
        tls: bool,
    },
    DockerCompose {
        service: String,
        port: u16,
        url: String,
    },
    StaticDirectory {
        path: PathBuf,
    },
}

impl DetectedTarget {
    /// Returns the resolved local target URL or directory path string.
    #[must_use]
    pub fn target_str(&self) -> String {
        match self {
            Self::HerdOrValet { url, .. } | Self::DockerCompose { url, .. } => url.clone(),
            Self::StaticDirectory { path } => path.display().to_string(),
        }
    }

    /// Returns a human-readable detection summary for CLI/Desktop output.
    #[must_use]
    pub fn summary(&self) -> String {
        match self {
            Self::HerdOrValet { site_name, url, .. } => {
                format!("Laravel Herd/Valet site '{site_name}' ({url})")
            }
            Self::DockerCompose { service, url, .. } => {
                format!("Docker Compose service '{service}' ({url})")
            }
            Self::StaticDirectory { path } => format!("Static directory {}", path.display()),
        }
    }
}

/// Runs the zero-arg CWD detection waterfall:
/// 1. Laravel Herd / Valet parked or linked `.test` site
/// 2. Docker Compose exposed HTTP port (`compose.yml` / `docker-compose.yml`)
/// 3. Current directory as a static site (when `index.html` is present)
#[must_use]
pub fn detect_cwd_target(cwd: &Path) -> Option<DetectedTarget> {
    if let Some(site) = detect_herd_or_valet(cwd) {
        return Some(DetectedTarget::HerdOrValet {
            site_name: site.site_name,
            url: site.url,
            tls: site.tls,
        });
    }

    if let Some(first) = detect_docker_compose_ports(cwd).into_iter().next() {
        return Some(DetectedTarget::DockerCompose {
            service: first.service,
            port: first.host_port,
            url: format!("http://127.0.0.1:{}", first.host_port),
        });
    }

    if cwd.join("index.html").is_file() {
        return Some(DetectedTarget::StaticDirectory {
            path: cwd.to_path_buf(),
        });
    }

    None
}

/// Probes [`DEFAULT_DEV_PORTS`] concurrently on `127.0.0.1` and returns responsive servers
/// sorted by port number.
pub async fn detect_local_servers(timeout: Duration) -> Vec<DetectedServer> {
    detect_ports(DEFAULT_DEV_PORTS, timeout).await
}

/// Probes a custom slice of localhost ports concurrently on `127.0.0.1` and `[::1]`.
pub async fn detect_ports(ports: &[u16], timeout: Duration) -> Vec<DetectedServer> {
    use std::net::Ipv6Addr;

    let futures = ports.iter().copied().map(|port| async move {
        let v4 = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        let v6 = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port);
        let started = Instant::now();
        let (r4, r6) = tokio::join!(
            tokio::time::timeout(timeout, TcpStream::connect(v4)),
            tokio::time::timeout(timeout, TcpStream::connect(v6)),
        );
        let winner = if matches!(r4, Ok(Ok(_))) {
            Some(v4)
        } else if matches!(r6, Ok(Ok(_))) {
            Some(v6)
        } else {
            None
        };
        winner.map(|addr| {
            let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            DetectedServer {
                port,
                addr,
                hint: port_hint(port).map(str::to_owned),
                latency_ms,
            }
        })
    });

    let mut found: Vec<DetectedServer> = join_all(futures).await.into_iter().flatten().collect();
    found.sort_by_key(|s| s.port);
    found
}

#[must_use]
pub(crate) fn port_hint(port: u16) -> Option<&'static str> {
    match port {
        3000 => Some("Node / Next.js / Rails"),
        3001 => Some("Secondary Dev Server"),
        4000 => Some("Phoenix / GraphQL"),
        4321 => Some("Astro"),
        5000 => Some("Flask / Python"),
        5173 | 5174 => Some("Vite"),
        8000 => Some("Laravel / Django / FastAPI"),
        8080 => Some("HTTP / Go / Spring"),
        8888 => Some("Jupyter / Dev"),
        9000 => Some("PHP-FPM / Dev"),
        _ => None,
    }
}
