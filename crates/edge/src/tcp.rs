//! Raw TCP proxy over [`crate::Pool`] with pluggable [`TcpGuard`] (blocks SMTP ports by default).

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use async_trait::async_trait;
use telpora_protocol::{Route, StreamHeader, StreamKind};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;
use tracing::debug;
use uuid::Uuid;

use crate::Error;
use crate::policy::check_ip_filter;
use crate::pool::Pool;
use crate::store::Store;

/// SMTP ports hard-blocked by default to prevent spam relay abuse (`D12`).
pub const BLOCKED_SMTP_PORTS: &[u16] = &[25, 465, 587];

/// Hook evaluated before accepting or forwarding a raw TCP visitor connection.
#[async_trait]
pub trait TcpGuard: Send + Sync + 'static {
    /// Returns `Ok(())` to permit the TCP connection, or `Err(reason)` to drop it immediately.
    async fn allow(
        &self,
        public_port: u16,
        client_ip: IpAddr,
        route: &Route,
    ) -> Result<(), &'static str>;
}

/// Default [`TcpGuard`] enforcing SMTP port hard-blocks and route `ip_allow` policies.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultTcpGuard;

#[async_trait]
impl TcpGuard for DefaultTcpGuard {
    async fn allow(
        &self,
        public_port: u16,
        client_ip: IpAddr,
        route: &Route,
    ) -> Result<(), &'static str> {
        if BLOCKED_SMTP_PORTS.contains(&public_port) {
            return Err("smtp port blocked");
        }
        if let Some(target_port) = route
            .target
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            && BLOCKED_SMTP_PORTS.contains(&target_port)
        {
            return Err("smtp target port blocked");
        }
        if let Some(pol) = &route.policy
            && check_ip_filter(client_ip, &pol.ip_allow, &pol.ip_deny).is_err()
        {
            return Err("client IP not allowed");
        }
        Ok(())
    }
}

/// Raw TCP proxy forwarding incoming sockets over multiplexed Yamux streams.
pub struct Tcp<S: Store, G: TcpGuard = DefaultTcpGuard> {
    pool: Pool<S>,
    guard: Arc<G>,
}

impl<S: Store, G: TcpGuard> Clone for Tcp<S, G> {
    fn clone(&self) -> Self {
        Self {
            pool: self.pool.clone(),
            guard: Arc::clone(&self.guard),
        }
    }
}

impl<S: Store, G: TcpGuard> Tcp<S, G> {
    #[must_use]
    pub fn new(pool: Pool<S>, guard: Arc<G>) -> Self {
        Self { pool, guard }
    }

    /// Runs a raw TCP accept loop on `listener` forwarding visitors for `public_port`
    /// until `shutdown` is cancelled.
    pub async fn serve(
        &self,
        listener: TcpListener,
        public_port: u16,
        shutdown: CancellationToken,
    ) -> Result<(), Error> {
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return Ok(()),
                accepted = listener.accept() => {
                    let (stream, peer) = accepted?;
                    let tcp = self.clone();
                    tokio::spawn(async move {
                        tcp.handle_connection(stream, peer, public_port).await;
                    });
                }
            }
        }
    }

    /// Forwards one accepted TCP socket through the active Yamux tunnel for `public_port`.
    pub async fn handle_connection(
        &self,
        mut visitor: TcpStream,
        peer: SocketAddr,
        public_port: u16,
    ) {
        let Some(binding) = self.pool.resolve_tcp(public_port).await else {
            return;
        };

        if let Err(reason) = self
            .guard
            .allow(public_port, peer.ip(), &binding.route)
            .await
        {
            debug!(port = public_port, ip = %peer.ip(), reason, "tcp connection denied by guard");
            return;
        }

        let header = StreamHeader {
            kind: StreamKind::Tcp,
            route_id: binding.route.id.clone(),
            client_ip: peer.ip().to_string(),
            host: None,
            tls_sni: None,
            trace_id: Uuid::new_v4(),
        };

        let Ok(mut upstream) = binding.session.open_stream(&header).await else {
            return;
        };

        binding.session.meter.inc_requests();
        let cancel = binding.session.cancel.clone();
        let meter = Arc::clone(&binding.session.meter);

        tokio::select! {
            () = cancel.cancelled() => {}
            res = tokio::io::copy_bidirectional(&mut visitor, &mut upstream) => {
                if let Ok((to_up, to_down)) = res {
                    meter.add_in(to_up);
                    meter.add_out(to_down);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use telpora_protocol::{Policy, RouteKind};

    #[tokio::test]
    async fn default_tcp_guard_blocks_smtp_ports_and_enforces_ip_allow() {
        let guard = DefaultTcpGuard;
        let ip: IpAddr = "203.0.113.5".parse().unwrap();

        let route = Route {
            id: "tcp1".into(),
            kind: RouteKind::Tcp,
            host: None,
            region: Some("local".into()),
            port: Some(5432),
            target: "127.0.0.1:5432".into(),
            policy: Some(Policy {
                ip_allow: vec!["203.0.113.0/24".into()],
                ..Policy::default()
            }),
            extra: None,
        };

        assert!(guard.allow(5432, ip, &route).await.is_ok());
        assert!(guard.allow(25, ip, &route).await.is_err());
        assert!(guard.allow(465, ip, &route).await.is_err());
        assert!(guard.allow(587, ip, &route).await.is_err());
        assert!(
            guard
                .allow(5432, "198.51.100.9".parse().unwrap(), &route)
                .await
                .is_err()
        );

        // Target port 25 blocked even on non-25 public port
        let smtp_target = Route {
            target: "127.0.0.1:25".into(),
            ..route
        };
        assert!(guard.allow(2525, ip, &smtp_target).await.is_err());
    }
}
