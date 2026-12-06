//! `Fallback` trait invoked when an incoming HTTP host has no active online session.

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, Response, StatusCode};

/// Reason the requested tunnel route could not be forwarded directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfflineReason {
    /// Host is unknown or not currently registered.
    NotFound,
    /// Tunnel disconnected recently and is inside its grace-hold window.
    GraceHold,
    /// Upstream session closed or failed while opening a data stream.
    UpstreamUnavailable,
}

/// Pluggable offline/missing route responder.
///
/// `apps/server` uses [`DefaultFallback`] (`404`/`502`).
/// `managed/apps/edge` injects Always-200 webhook `inbox` capture and branded offline pages.
#[async_trait]
pub trait Fallback: Send + Sync + 'static {
    async fn handle(&self, host: &str, req: Request<Body>, reason: OfflineReason)
    -> Response<Body>;
}

/// Lean default fallback returning plain `404` or `502` responses.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultFallback;

#[async_trait]
impl Fallback for DefaultFallback {
    async fn handle(
        &self,
        _host: &str,
        _req: Request<Body>,
        reason: OfflineReason,
    ) -> Response<Body> {
        let (status, msg) = match reason {
            OfflineReason::NotFound => (StatusCode::NOT_FOUND, "tunnel not found"),
            OfflineReason::GraceHold => (StatusCode::BAD_GATEWAY, "tunnel reconnecting"),
            OfflineReason::UpstreamUnavailable => (StatusCode::BAD_GATEWAY, "tunnel unavailable"),
        };

        Response::builder()
            .status(status)
            .header("content-type", "text/plain; charset=utf-8")
            .body(Body::from(msg))
            .expect("valid fallback response")
    }
}
