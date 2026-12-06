//! Shared Telpora tunnel client, multi-profile keychain, and inspector engine.

pub use telpora_protocol as protocol;

/// Version of the wire protocol spoken by this client library.
#[must_use]
pub const fn protocol_version() -> u16 {
    protocol::VERSION
}
