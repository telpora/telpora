//! Raw TCP proxy over [`crate::Pool`] with pluggable [`TcpGuard`] (blocks SMTP ports by default).

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use telpora_protocol::{Route, StreamHeader, StreamKind};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::Error;
use crate::meter::Meter;
use crate::policy::check_ip_filter;
use crate::pool::Pool;
use crate::store::Store;

/// SMTP ports hard-blocked by default to prevent spam relay abuse (`D12`).
pub const BLOCKED_SMTP_PORTS: &[u16] = &[25, 465, 587];

/// Default idle timeout for raw TCP tunnel streams so zombie sockets cannot leak FDs.
const DEFAULT_TCP_IDLE_TIMEOUT: Duration = Duration::from_secs(300);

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
                    match accepted {
                        Ok((stream, peer)) => {
                            let tcp = self.clone();
                            tokio::spawn(async move {
                                tcp.handle_connection(stream, peer, public_port).await;
                            });
                        }
                        Err(err) => {
                            // Never kill the TCP listener on transient OS accept errors
                            // (EMFILE/ENFILE/ECONNRESET/ECONNABORTED).
                            warn!(port = public_port, error = %err, "transient tcp accept error; retrying");
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    }
                }
            }
        }
    }

    /// Forwards one accepted TCP socket through the active Yamux tunnel for `public_port`.
    pub async fn handle_connection(&self, visitor: TcpStream, peer: SocketAddr, public_port: u16) {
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
        let activity = Arc::new(AtomicU64::new(0));
        let mut metered_visitor = MeteredTcpStream {
            inner: visitor,
            meter,
            activity: Arc::clone(&activity),
        };

        let idle_watch = async move {
            let mut last_seen = 0u64;
            let mut idle_elapsed = Duration::ZERO;
            let step = Duration::from_secs(30);
            loop {
                tokio::time::sleep(step).await;
                let current = activity.load(Ordering::Relaxed);
                if current == last_seen {
                    idle_elapsed += step;
                    if idle_elapsed >= DEFAULT_TCP_IDLE_TIMEOUT {
                        break;
                    }
                } else {
                    last_seen = current;
                    idle_elapsed = Duration::ZERO;
                }
            }
        };

        tokio::select! {
            () = cancel.cancelled() => {}
            () = idle_watch => {
                debug!(port = public_port, ip = %peer.ip(), "tcp connection closed after idle timeout");
            }
            _ = tokio::io::copy_bidirectional(&mut metered_visitor, &mut upstream) => {}
        }
    }
}

/// Wraps a visitor `TcpStream` to meter `bytes_in` / `bytes_out` incrementally on every
/// read/write so traffic accounting is never lost on TCP RST or session cancellation.
struct MeteredTcpStream {
    inner: TcpStream,
    meter: Arc<Meter>,
    activity: Arc<AtomicU64>,
}

impl AsyncRead for MeteredTcpStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let res = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &res {
            let n = buf.filled().len().saturating_sub(before) as u64;
            if n > 0 {
                self.meter.add_in(n);
                self.activity.fetch_add(n, Ordering::Relaxed);
            }
        }
        res
    }
}

impl AsyncWrite for MeteredTcpStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let res = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &res
            && *n > 0
        {
            self.meter.add_out(*n as u64);
            self.activity.fetch_add(*n as u64, Ordering::Relaxed);
        }
        res
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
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
