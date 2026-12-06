//! Shared Telpora tunnel client, multi-profile keychain, discovery, local inspector,
//! TOML webhook decoders, dev-server auto-detection, and MCP security guardrails.

pub mod decoder;
pub mod detect;
pub mod discovery;
pub mod inspector;
pub mod keychain;
pub mod mcp;
pub mod profile;
pub mod tunnel;

pub use telpora_protocol as protocol;

/// Version of the wire protocol spoken by this client library.
#[must_use]
pub const fn protocol_version() -> u16 {
    protocol::VERSION
}

/// Unified client library error type.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid URL: {0}")]
    InvalidUrl(String),

    #[error("profile '{0}' not found")]
    ProfileNotFound(String),

    #[error(
        "token host mismatch: profile is bound to '{expected}', refusing to send to '{actual}'"
    )]
    ServerMismatch { expected: String, actual: String },

    #[error("keychain error: {0}")]
    Keychain(String),

    #[error("token policy violation: {0}")]
    TokenPolicy(String),

    #[error("MCP security policy violation: {0}")]
    McpPolicy(String),

    #[error("discovery HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("unexpected server response (HTTP {status}): {body}")]
    ServerResponse { status: u16, body: String },

    #[error("device flow error: {0}")]
    DeviceFlow(String),

    #[error("tunnel connection error: {0}")]
    Tunnel(String),

    #[error("tunnel session rejected ({code:?}): {message}")]
    Rejected {
        code: telpora_protocol::RejectCode,
        message: String,
        retry_after_secs: Option<u32>,
    },

    #[error("inspector error: {0}")]
    Inspector(String),

    #[error("webhook decoder error: {0}")]
    Decoder(String),

    #[error("protocol error: {0}")]
    Protocol(#[from] telpora_protocol::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("toml serialization error: {0}")]
    TomlSer(#[from] toml::ser::Error),

    #[error("toml deserialization error: {0}")]
    TomlDe(#[from] toml::de::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Convenience result alias for `telpora-client`.
pub type Result<T> = std::result::Result<T, Error>;
