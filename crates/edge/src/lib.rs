//! Library-first edge proxy building blocks (`Pool`, `Proxy`, `Tcp`)
//! with minimal `Store`, `Client`, and `Fallback` traits.

pub use telpora_protocol as protocol;

/// Version of the wire protocol supported by this edge library.
#[must_use]
pub const fn protocol_version() -> u16 {
    protocol::VERSION
}
