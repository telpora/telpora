//! Pre-auth `/api/v1/capabilities` and authenticated `/api/v1/whoami` schemas.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Server edition advertised by `/api/v1/capabilities`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edition {
    Server,
    Cloud,
}

/// Supported authentication methods advertised by `/api/v1/capabilities`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthMethod {
    Password,
    Device,
    Oauth,
    Passkey,
    Sso,
}

/// Typed scoped API token prefixes (`D13`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TokenPrefix {
    #[serde(rename = "tlp_usr_")]
    User,
    #[serde(rename = "tlp_ci_")]
    Ci,
    #[serde(rename = "tlp_mcp_")]
    Mcp,
    #[serde(rename = "tlp_srv_")]
    Server,
}

impl TokenPrefix {
    /// Returns the literal prefix string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "tlp_usr_",
            Self::Ci => "tlp_ci_",
            Self::Mcp => "tlp_mcp_",
            Self::Server => "tlp_srv_",
        }
    }

    /// Detects the typed prefix from a raw plaintext token.
    #[must_use]
    pub fn detect(token: &str) -> Option<Self> {
        if token.starts_with("tlp_usr_") {
            Some(Self::User)
        } else if token.starts_with("tlp_ci_") {
            Some(Self::Ci)
        } else if token.starts_with("tlp_mcp_") {
            Some(Self::Mcp)
        } else if token.starts_with("tlp_srv_") {
            Some(Self::Server)
        } else {
            None
        }
    }
}

/// Response payload for pre-auth `GET /api/v1/capabilities`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub edition: Edition,
    pub protocol_version: u16,
    pub minimum_client_version: String,
    pub recommended_client_version: String,
    pub auth_methods: Vec<AuthMethod>,
    pub features: BTreeMap<String, bool>,
}

/// Response payload for authenticated `GET /api/v1/whoami`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Whoami {
    pub edition: Edition,
    #[serde(default, deserialize_with = "deserialize_null_string")]
    pub user_id: String,
    #[serde(default, deserialize_with = "deserialize_null_string")]
    pub email: String,
    #[serde(default)]
    pub workspace_id: Option<Uuid>,
    #[serde(default)]
    pub workspace_slug: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    pub token_prefix: TokenPrefix,
    pub scopes: Vec<String>,
    pub features: BTreeMap<String, bool>,
    #[serde(default)]
    pub motd: Option<String>,
}

fn deserialize_null_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_all_typed_token_prefixes() {
        assert_eq!(TokenPrefix::detect("tlp_usr_abc"), Some(TokenPrefix::User));
        assert_eq!(TokenPrefix::detect("tlp_ci_abc"), Some(TokenPrefix::Ci));
        assert_eq!(TokenPrefix::detect("tlp_mcp_abc"), Some(TokenPrefix::Mcp));
        assert_eq!(
            TokenPrefix::detect("tlp_srv_abc"),
            Some(TokenPrefix::Server)
        );
        assert_eq!(TokenPrefix::detect("unknown_abc"), None);
    }

    #[test]
    fn capabilities_and_whoami_json_roundtrip() {
        let mut features = BTreeMap::new();
        features.insert("custom_domains".into(), true);
        features.insert("tcp".into(), true);
        features.insert("billing".into(), false);

        let caps = Capabilities {
            edition: Edition::Server,
            protocol_version: crate::VERSION,
            minimum_client_version: "0.1.0".into(),
            recommended_client_version: "0.1.0".into(),
            auth_methods: vec![AuthMethod::Password, AuthMethod::Device],
            features: features.clone(),
        };
        let raw = serde_json::to_string(&caps).unwrap();
        let parsed: Capabilities = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed, caps);

        let whoami = Whoami {
            edition: Edition::Server,
            user_id: "owner".into(),
            email: "owner@example.com".into(),
            workspace_id: None,
            workspace_slug: None,
            plan: None,
            token_prefix: TokenPrefix::Server,
            scopes: vec!["tunnel:http".into(), "tunnel:tcp".into()],
            features,
            motd: None,
        };
        let raw = serde_json::to_string(&whoami).unwrap();
        let parsed: Whoami = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed, whoami);
    }
}
