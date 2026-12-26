//! `Fallback` trait invoked when an incoming HTTP host has no active online session.

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, Response, StatusCode};

pub use telpora_protocol::UPSTREAM_DOWN_HEADER;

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

    /// Optional hook returning `Some(max_bytes)` when this fallback wants [`crate::Proxy`] to
    /// buffer small non-WebSocket request bodies (up to `max_bytes`) so it can invoke
    /// [`Fallback::handle`] with [`OfflineReason::UpstreamUnavailable`] if a connected tunnel
    /// reports that its local target is unreachable (`502` + `x-telpora-upstream-down: 1`).
    ///
    /// Defaults to `None` (zero buffering overhead).
    async fn upstream_down_buffer_limit(
        &self,
        _host: &str,
        _method: &Method,
        _headers: &HeaderMap,
    ) -> Option<usize> {
        None
    }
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
