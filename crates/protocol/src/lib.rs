//! Telpora wire protocol, capability schemas, and policy types.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Wire protocol version negotiated during session handshake.
pub const VERSION: u16 = 1;

/// Server edition advertised by `GET /api/v1/capabilities`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edition {
    Server,
    Cloud,
}

/// Session authorization grant returned by a control plane.
///
/// `extra` holds opaque JSON owned by downstream deployments (such as managed cloud layers)
/// without exposing cloud-specific schemas in the public protocol crate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub session_id: uuid::Uuid,
    pub edition: Edition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_roundtrip_preserves_opaque_extra() {
        let grant = Grant {
            session_id: uuid::Uuid::new_v4(),
            edition: Edition::Cloud,
            extra: Some(serde_json::json!({ "fanout": true })),
        };

        let raw = serde_json::to_string(&grant).expect("serialize grant");
        let parsed: Grant = serde_json::from_str(&raw).expect("deserialize grant");
        assert_eq!(parsed, grant);
    }
}
