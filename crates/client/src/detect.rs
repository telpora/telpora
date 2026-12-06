//! Local dev server auto-detection probing common `127.0.0.1` development ports concurrently.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;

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

/// Probes [`DEFAULT_DEV_PORTS`] concurrently on `127.0.0.1` and returns responsive servers
/// sorted by port number.
pub async fn detect_local_servers(timeout: Duration) -> Vec<DetectedServer> {
    detect_ports(DEFAULT_DEV_PORTS, timeout).await
}

/// Probes a custom slice of localhost ports concurrently on `127.0.0.1`.
pub async fn detect_ports(ports: &[u16], timeout: Duration) -> Vec<DetectedServer> {
    let futures = ports.iter().copied().map(|port| async move {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        let started = Instant::now();
        match tokio::time::timeout(timeout, TcpStream::connect(addr)).await {
            Ok(Ok(_stream)) => {
                let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                Some(DetectedServer {
                    port,
                    addr,
                    hint: port_hint(port).map(str::to_owned),
                    latency_ms,
                })
            }
            _ => None,
        }
    });

    let mut found: Vec<DetectedServer> = join_all(futures).await.into_iter().flatten().collect();
    found.sort_by_key(|s| s.port);
    found
}

#[must_use]
fn port_hint(port: u16) -> Option<&'static str> {
    match port {
        3000 => Some("Node / Next.js / Rails"),
        4000 => Some("Phoenix / GraphQL"),
        4321 => Some("Astro"),
        5000 => Some("Flask / Python"),
        5173 | 5174 => Some("Vite"),
        8000 => Some("Laravel / Django / FastAPI"),
        8080 => Some("HTTP / Go / Spring"),
        _ => None,
    }
}
