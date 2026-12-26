//! Library-first edge proxy building blocks (`Pool`, `Proxy`, `Tcp`)
//! with minimal `Store`, `Client`, and `Fallback` traits.

pub mod client;
pub mod fallback;
pub mod limits;
pub mod meter;
pub mod policy;
pub mod pool;
pub mod proxy;
pub mod store;
pub mod tcp;
pub mod throttle;
pub mod transport;

pub use client::Client;
pub use fallback::{DefaultFallback, Fallback, OfflineReason, UPSTREAM_DOWN_HEADER};
pub use limits::RuntimeLimits;
pub use meter::{Meter, MeterSnapshot};
pub use policy::PolicyDenied;
pub use pool::{
    Pool, ROUTE_LOCK_TTL, RouteBinding, SessionHandle, TunnelStream, client_yamux, server_yamux,
};
pub use proxy::{ClientIp, Proxy};
pub use store::{Memory, Store};
pub use tcp::{BLOCKED_SMTP_PORTS, DefaultTcpGuard, Tcp, TcpGuard};
pub use telpora_protocol as protocol;
pub use throttle::{BandwidthLimiter, MeteredIo, THROTTLE_CHUNK_BYTES};
pub use transport::{WsIo, read_control, write_control};

/// Version of the wire protocol supported by this edge library.
#[must_use]
pub const fn protocol_version() -> u16 {
    protocol::VERSION
}

/// Edge runtime errors.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("protocol error: {0}")]
    Protocol(#[from] telpora_protocol::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("yamux error: {0}")]
    Yamux(String),
    #[error("store error: {0}")]
    Store(String),
    #[error("control plane error: {0}")]
    Client(String),
    #[error("route already active: {0}")]
    RouteTaken(String),
    #[error("session closed")]
    SessionClosed,
}
