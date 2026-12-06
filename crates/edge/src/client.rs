//! Control-plane `Client` trait implemented in-process by `apps/server`
//! and over private WireGuard HTTP `/internal/v1/*` by `managed/apps/edge`.

use async_trait::async_trait;
use telpora_protocol::{AuthRequest, CloseReport, Grant, Reject, UsageFlush, UsageFlushResponse};

use crate::Error;

/// Minimal boundary between edge runtime and control plane.
#[async_trait]
pub trait Client: Send + Sync + 'static {
    /// Authenticates a tunnel session and resolves its granted routes and limits.
    async fn authenticate(&self, req: AuthRequest) -> Result<Result<Grant, Reject>, Error>;

    /// Reports session termination and final traffic counters.
    async fn close(&self, report: CloseReport) -> Result<(), Error>;

    /// Flushes periodic usage deltas and returns any workspace IDs that hit hard stops.
    async fn flush(&self, batch: UsageFlush) -> Result<UsageFlushResponse, Error>;

    /// Returns whether Caddy/ACME is authorized to issue a TLS certificate for `domain`.
    async fn can_issue_tls(&self, domain: &str) -> Result<bool, Error>;
}
