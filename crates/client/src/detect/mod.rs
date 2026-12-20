//! Local dev environment auto-detection:
//! - `detect_local_servers` / `detect_ports` (concurrent 127.0.0.1 / ::1 probing)
//! - Unified local site detection across 16+ providers:
//!   Lerd, Yerd, Laravel Herd, Laravel Valet, Flock, DDEV, Lando, LocalWP,
//!   DevKinsta, ServBay, Laragon, FlyEnv, MAMP, XAMPP, Homebrew Nginx/Apache,
//!   Warden, project `Caddyfile`, and OrbStack Compose labels
//! - Docker / Podman Compose port discovery with `.env` interpolation (`docker`)
//! - Vite `public/hot` HMR watcher + crash-safe restore (`vite`)
//! - Unified local service discovery for Desktop Quick Share & MCP (`services`)

pub mod caddy;
pub mod ddev;
pub mod devkinsta;
pub mod docker;
pub mod flock;
pub mod flyenv;
pub mod herd;
pub mod homebrew;
pub mod lando;
pub mod laragon;
pub mod lerd;
pub mod localwp;
pub mod mamp;
pub mod servbay;
pub mod services;
pub mod site;
pub mod vite;
pub mod warden;
pub mod xampp;
pub mod yerd;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;

use crate::detect::docker::{detect_docker_compose_ports, detect_orbstack_compose_site};
use crate::detect::site::{LocalProvider, LocalSite, dedupe_sites};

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

/// A responsive local development server discovered on `127.0.0.1` or `[::1]`.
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
    LocalSite {
        provider: LocalProvider,
        site_name: String,
        domain: String,
        url: String,
        tls: bool,
        #[serde(default)]
        paused: bool,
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
            Self::LocalSite { url, .. } | Self::DockerCompose { url, .. } => url.clone(),
            Self::StaticDirectory { path } => path.display().to_string(),
        }
    }

    /// Returns a human-readable detection summary for CLI/Desktop output.
    #[must_use]
    pub fn summary(&self) -> String {
        match self {
            Self::LocalSite {
                provider,
                site_name,
                url,
                paused,
                ..
            } => {
                if *paused {
                    format!(
                        "{} site '{site_name}' ({url}) [Paused]",
                        provider.display_name()
                    )
                } else {
                    format!("{} site '{site_name}' ({url})", provider.display_name())
                }
            }
            Self::DockerCompose { service, url, .. } => {
                format!("Docker Compose service '{service}' ({url})")
            }
            Self::StaticDirectory { path } => format!("Static directory {}", path.display()),
        }
    }
}

/// Detects a local dev environment site owning `cwd`.
///
/// Precedence:
/// 1. Explicit project-local markers (`.lerd.yaml`, `.yerd.toml`, `herd.yml`,
///    `.ddev/config.yaml`, `.lando.yml`, Warden `.env`)
/// 2. Global registries & parked directories across installed local dev environments
/// 3. OrbStack Compose custom domain labels (`dev.orbstack.domains`)
/// 4. Project-level `Caddyfile` with concrete local address
#[must_use]
pub fn detect_local_site(cwd: &Path) -> Option<LocalSite> {
    // 1. Explicit project-local markers
    if let Some(site) = lerd::detect_lerd_project_marker(cwd)
        .or_else(|| yerd::detect_yerd_project_marker(cwd))
        .or_else(|| herd::detect_herd_project_marker(cwd))
        .or_else(|| ddev::detect_ddev_project_marker(cwd))
        .or_else(|| lando::detect_lando_project_marker(cwd))
        .or_else(|| warden::detect_warden_project_marker(cwd))
    {
        return Some(site);
    }

    // 2. Global site registries & parked directories
    if let Some(site) = lerd::detect_lerd(cwd)
        .or_else(|| yerd::detect_yerd(cwd))
        .or_else(|| herd::detect_herd_or_valet(cwd))
        .or_else(|| flock::detect_flock(cwd))
        .or_else(|| ddev::detect_ddev(cwd))
        .or_else(|| lando::detect_lando(cwd))
        .or_else(|| localwp::detect_localwp(cwd))
        .or_else(|| devkinsta::detect_devkinsta(cwd))
        .or_else(|| servbay::detect_servbay(cwd))
        .or_else(|| laragon::detect_laragon(cwd))
        .or_else(|| flyenv::detect_flyenv(cwd))
        .or_else(|| mamp::detect_mamp(cwd))
        .or_else(|| xampp::detect_xampp(cwd))
        .or_else(|| homebrew::detect_homebrew(cwd))
    {
        return Some(site);
    }

    // 3. OrbStack custom domains in Compose
    if let Some(site) = detect_orbstack_compose_site(cwd) {
        return Some(site);
    }

    // 4. Project-level Caddyfile
    caddy::detect_project_caddyfile(cwd)
}

/// Runs the zero-arg CWD detection waterfall:
/// 1. Local dev environment site (`detect_local_site`)
/// 2. Docker / Podman Compose exposed HTTP port (`compose.yml`, `docker-compose.yml`, `podman-compose.yml`)
/// 3. Current directory as a static site (when `index.html` is present)
#[must_use]
pub fn detect_cwd_target(cwd: &Path) -> Option<DetectedTarget> {
    if let Some(site) = detect_local_site(cwd) {
        return Some(DetectedTarget::LocalSite {
            provider: site.provider,
            site_name: site.site_name,
            domain: site.domain,
            url: site.url,
            tls: site.tls,
            paused: site.paused,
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

/// Aggregates and deduplicates all local sites registered across installed dev environments.
/// Explicit entries always beat parked-directory guesses for the same `(domain, port)`.
#[must_use]
pub fn list_all_local_sites() -> Vec<LocalSite> {
    let mut all = Vec::new();
    all.extend(lerd::list_lerd_sites());
    all.extend(yerd::list_yerd_sites());
    all.extend(herd::list_all_herd_valet_sites());
    all.extend(flock::list_flock_sites());
    all.extend(ddev::list_ddev_sites());
    all.extend(lando::list_lando_sites());
    all.extend(localwp::list_localwp_sites());
    all.extend(devkinsta::list_devkinsta_sites());
    all.extend(servbay::list_servbay_sites());
    all.extend(laragon::list_laragon_sites());
    all.extend(flyenv::list_flyenv_sites());
    all.extend(mamp::list_mamp_sites());
    all.extend(xampp::list_xampp_sites());
    all.extend(homebrew::list_homebrew_sites());
    dedupe_sites(all)
}

/// Checks whether `host` has a local TLS certificate or HTTPS configuration in any
/// supported local development environment on this machine.
#[must_use]
pub fn has_local_tls_cert(host: &str) -> bool {
    lerd::has_lerd_tls_cert(host)
        || yerd::has_yerd_tls_cert(host)
        || herd::has_local_tls_cert(host)
        || flock::has_flock_tls_cert(host)
        || ddev::has_ddev_tls_cert(host)
        || lando::has_lando_tls_cert(host)
        || localwp::has_localwp_tls_cert(host)
        || devkinsta::has_devkinsta_tls_cert(host)
        || servbay::has_servbay_tls_cert(host)
        || laragon::has_laragon_tls_cert(host)
        || flyenv::has_flyenv_tls_cert(host)
        || mamp::has_mamp_tls_cert(host)
        || xampp::has_xampp_tls_cert(host)
        || homebrew::has_homebrew_tls_cert(host)
        || warden::has_warden_tls_cert(host)
}

/// Probes [`DEFAULT_DEV_PORTS`] concurrently on `127.0.0.1` and `[::1]` and returns
/// responsive servers sorted by port number.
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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn waterfall_explicit_lerd_beats_compose_beats_static() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("my-project");
        fs::create_dir_all(&dir).unwrap();

        // 1. Static only -> StaticDirectory
        fs::write(dir.join("index.html"), "<h1>hi</h1>").unwrap();
        assert!(matches!(
            detect_cwd_target(&dir),
            Some(DetectedTarget::StaticDirectory { .. })
        ));

        // 2. Compose beats static
        fs::write(
            dir.join("compose.yml"),
            "services:\n  web:\n    ports:\n      - \"8080:80\"\n",
        )
        .unwrap();
        assert!(matches!(
            detect_cwd_target(&dir),
            Some(DetectedTarget::DockerCompose { port: 8080, .. })
        ));

        // 3. Project Caddyfile beats Compose
        fs::write(
            dir.join("Caddyfile"),
            "my-project.localhost {\n  reverse_proxy 127.0.0.1:8080\n}\n",
        )
        .unwrap();
        assert!(matches!(
            detect_cwd_target(&dir),
            Some(DetectedTarget::LocalSite {
                provider: LocalProvider::Caddy,
                ..
            })
        ));

        // 4. Explicit .lerd.yaml beats Caddyfile, Compose, and static
        fs::write(
            dir.join(".lerd.yaml"),
            "domains:\n  - my-project.test\nsecured: true\n",
        )
        .unwrap();
        let hit = detect_cwd_target(&dir).unwrap();
        assert!(matches!(
            hit,
            DetectedTarget::LocalSite {
                provider: LocalProvider::Lerd,
                tls: true,
                ..
            }
        ));
        assert_eq!(hit.target_str(), "https://my-project.test");
        assert!(hit.summary().contains("Lerd site"));
    }

    #[test]
    fn waterfall_yerd_ddev_lando_warden_markers_beat_compose() {
        let tmp = tempfile::tempdir().unwrap();

        let yerd_dir = tmp.path().join("yerd-app");
        fs::create_dir_all(&yerd_dir).unwrap();
        fs::write(
            yerd_dir.join("compose.yml"),
            "services:\n  web:\n    ports:\n      - \"3000:3000\"\n",
        )
        .unwrap();
        fs::write(
            yerd_dir.join(".yerd.toml"),
            "name = \"yerd-app\"\nhttps = true\n",
        )
        .unwrap();
        assert!(matches!(
            detect_cwd_target(&yerd_dir),
            Some(DetectedTarget::LocalSite {
                provider: LocalProvider::Yerd,
                ..
            })
        ));

        let ddev_dir = tmp.path().join("ddev-app");
        fs::create_dir_all(ddev_dir.join(".ddev")).unwrap();
        fs::write(ddev_dir.join("index.html"), "ok").unwrap();
        fs::write(ddev_dir.join(".ddev/config.yaml"), "name: ddev-app\n").unwrap();
        assert!(matches!(
            detect_cwd_target(&ddev_dir),
            Some(DetectedTarget::LocalSite {
                provider: LocalProvider::Ddev,
                ..
            })
        ));

        let lando_dir = tmp.path().join("lando-app");
        fs::create_dir_all(&lando_dir).unwrap();
        fs::write(lando_dir.join(".lando.yml"), "name: lando-app\n").unwrap();
        assert!(matches!(
            detect_cwd_target(&lando_dir),
            Some(DetectedTarget::LocalSite {
                provider: LocalProvider::Lando,
                ..
            })
        ));

        let warden_dir = tmp.path().join("warden-app");
        fs::create_dir_all(&warden_dir).unwrap();
        fs::write(
            warden_dir.join(".env"),
            "WARDEN_ENV_NAME=warden-app\nTRAEFIK_DOMAIN=warden-app.test\n",
        )
        .unwrap();
        assert!(matches!(
            detect_cwd_target(&warden_dir),
            Some(DetectedTarget::LocalSite {
                provider: LocalProvider::Warden,
                ..
            })
        ));
    }
}
