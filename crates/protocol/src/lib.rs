//! Telpora wire protocol, discovery contracts, grant/policy types, and framing.
//!
//! This crate intentionally has zero runtime/network dependencies (`tokio`, `axum`, `redis`,
//! `sqlx`) and carries cloud-only configuration strictly in opaque `extra` JSON fields.

pub mod auth;
pub mod discovery;
pub mod frame;
pub mod grant;

pub use auth::{extract_bearer, reject_query_token};
pub use discovery::{AuthMethod, Capabilities, Edition, TokenPrefix, Whoami};
pub use frame::{
    ControlFrame, MAX_FRAME_BYTES, StreamHeader, StreamKind, decode_control, decode_stream_header,
    encode_control, encode_stream_header,
};
pub use grant::{
    AuthRequest, BasicAuth, CloseReport, Grant, Hmac, HmacAlgorithm, Limits, Policy, Reject,
    RejectCode, Route, RouteKind, RouteLock, RouteRequest, RouteState, UpdateNotice, UsageDelta,
    UsageFlush, UsageFlushResponse,
};

/// Wire protocol version negotiated during session handshake.
pub const VERSION: u16 = 1;

/// Control WebSocket path on edge servers.
pub const CONNECT_PATH: &str = "/_telpora/connect";

/// Internal tunnel response header emitted by `telpora-client` on `502 Bad Gateway` when
/// the local upstream target is unreachable (e.g., connection refused), allowing an edge
/// `Fallback` handler to distinguish a down local target from an app-generated `502`.
pub const UPSTREAM_DOWN_HEADER: &str = "x-telpora-upstream-down";

/// Protocol encoding, decoding, and validation errors.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("frame length {size} exceeds maximum {max} bytes")]
    FrameTooLarge { size: usize, max: usize },
    #[error("truncated frame: expected {expected} bytes, got {actual}")]
    Truncated { expected: usize, actual: usize },
    #[error("binary codec error: {0}")]
    Codec(#[from] postcard::Error),
    #[error("json codec error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u16),
    #[error("invalid authentication header: {0}")]
    Auth(&'static str),
}
