//! Multi-profile manager (`~/.config/telpora/profiles.toml`) binding each profile's token
//! strictly to its normalized `server_url`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use telpora_protocol::Edition;
use url::Url;
use uuid::Uuid;

use crate::{Error, Result};

/// Default profile directory name under the OS config directory.
pub const CONFIG_DIR_NAME: &str = "telpora";
/// Default profiles filename.
pub const PROFILES_FILE_NAME: &str = "profiles.toml";

/// A single named Telpora connection profile (personal `server` or `cloud` workspace).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub server_url: String,
    pub edition: Edition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_region: Option<String>,
    pub token_ref: String,
}

impl Profile {
    /// Creates a new profile with a normalized `server_url` and deterministic `token_ref`.
    pub fn new(
        name: impl Into<String>,
        server_url: &str,
        edition: Edition,
        workspace_id: Option<Uuid>,
        default_region: Option<String>,
    ) -> Result<Self> {
        let name = name.into();
        validate_profile_name(&name)?;
        let normalized = normalize_server_url(server_url)?;
        let token_ref = format!("profile:{name}");
        Ok(Self {
            name,
            server_url: normalized,
            edition,
            workspace_id,
            default_region,
            token_ref,
        })
    }

    /// Returns `true` if `target_url` shares the exact same scheme, host, and effective port
    /// as this profile's `server_url`.
    ///
    /// Supports both `http`/`https` and `ws`/`wss` targets bound to the same origin:
    /// - `https` matches `https` and `wss`
    /// - `http` matches `http` and `ws`
    pub fn matches_server_url(&self, target_url: &str) -> Result<bool> {
        let expected = Url::parse(&self.server_url)
            .map_err(|e| Error::InvalidUrl(format!("{}: {e}", self.server_url)))?;
        let actual =
            Url::parse(target_url).map_err(|e| Error::InvalidUrl(format!("{target_url}: {e}")))?;

        let scheme_ok = matches!(
            (expected.scheme(), actual.scheme()),
            ("https", "https" | "wss") | ("http", "http" | "ws")
        );
        if !scheme_ok {
            return Ok(false);
        }

        let expected_host = expected.host_str().map(str::to_ascii_lowercase);
        let actual_host = actual.host_str().map(str::to_ascii_lowercase);
        if expected_host.is_none() || expected_host != actual_host {
            return Ok(false);
        }

        Ok(expected.port_or_known_default() == actual.port_or_known_default())
    }

    /// Ensures `target_url` matches this profile's bound `server_url`, returning
    /// [`Error::ServerMismatch`] if a token would otherwise be sent to a different host.
    pub fn validate_target_url(&self, target_url: &str) -> Result<()> {
        if !self.matches_server_url(target_url)? {
            return Err(Error::ServerMismatch {
                expected: self.server_url.clone(),
                actual: target_url.to_owned(),
            });
        }
        Ok(())
    }

    /// Builds the WebSocket tunnel endpoint URL (`/_telpora/connect`) for this profile.
    pub fn websocket_connect_url(&self) -> Result<String> {
        let mut parsed = Url::parse(&self.server_url)
            .map_err(|e| Error::InvalidUrl(format!("{}: {e}", self.server_url)))?;
        let ws_scheme = match parsed.scheme() {
            "https" => "wss",
            "http" => "ws",
            other => {
                return Err(Error::InvalidUrl(format!(
                    "unsupported server scheme: {other}"
                )));
            }
        };
        parsed
            .set_scheme(ws_scheme)
            .map_err(|()| Error::InvalidUrl("failed to convert scheme to ws/wss".into()))?;
        parsed.set_path(telpora_protocol::CONNECT_PATH);
        parsed.set_query(None);
        parsed.set_fragment(None);
        Ok(parsed.to_string())
    }
}

/// Validates and normalizes a profile's base `server_url` (`scheme://host[:port]`).
pub fn normalize_server_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).map_err(|e| Error::InvalidUrl(format!("{trimmed}: {e}")))?;

    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Error::InvalidUrl(format!(
            "server_url must use http or https scheme: {trimmed}"
        )));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::InvalidUrl(
            "server_url must not contain embedded credentials".into(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(Error::InvalidUrl(
            "server_url must not contain query parameters or fragments".into(),
        ));
    }
    let Some(host) = parsed.host_str() else {
        return Err(Error::InvalidUrl("server_url is missing host".into()));
    };

    let host_lower = host.to_ascii_lowercase();
    let port_suffix = match parsed.port() {
        Some(p) => format!(":{p}"),
        None => String::new(),
    };
    Ok(format!("{}://{host_lower}{port_suffix}", parsed.scheme()))
}

fn validate_profile_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 64 {
        return Err(Error::InvalidUrl(
            "profile name must be 1..=64 characters".into(),
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(Error::InvalidUrl(
            "profile name may only contain ASCII letters, digits, '-' and '_'".into(),
        ));
    }
    Ok(())
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProfilesFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<String>,
    #[serde(default)]
    profiles: BTreeMap<String, Profile>,
}

/// Persistent multi-profile store backed by `~/.config/telpora/profiles.toml`.
#[derive(Debug)]
pub struct ProfileStore {
    path: PathBuf,
    data: ProfilesFile,
}

impl ProfileStore {
    /// Returns the default OS config path (`~/.config/telpora/profiles.toml`,
    /// respecting `TELPORA_CONFIG_DIR` when set).
    pub fn default_path() -> Result<PathBuf> {
        if let Ok(override_dir) = std::env::var("TELPORA_CONFIG_DIR")
            && !override_dir.trim().is_empty()
        {
            return Ok(PathBuf::from(override_dir).join(PROFILES_FILE_NAME));
        }
        let base = dirs::config_dir()
            .ok_or_else(|| Error::Io(std::io::Error::other("could not resolve OS config dir")))?;
        Ok(base.join(CONFIG_DIR_NAME).join(PROFILES_FILE_NAME))
    }

    /// Loads the profile store from the default OS path.
    pub fn load_default() -> Result<Self> {
        let path = Self::default_path()?;
        Self::load(path)
    }

    /// Loads the profile store from an explicit path (creates an empty in-memory store if absent).
    pub fn load(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        if !path.exists() {
            return Ok(Self {
                path,
                data: ProfilesFile::default(),
            });
        }
        let raw = fs::read_to_string(&path)?;
        let data: ProfilesFile = toml::from_str(&raw)?;
        Ok(Self { path, data })
    }

    /// Returns the backing file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Persists the profile store to disk, creating parent directories if needed.
    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let encoded = toml::to_string_pretty(&self.data)?;
        fs::write(&self.path, encoded)?;
        Ok(())
    }

    /// Inserts or updates a profile. If no active profile is set, sets this profile active.
    pub fn upsert(&mut self, mut profile: Profile) -> Result<()> {
        validate_profile_name(&profile.name)?;
        profile.server_url = normalize_server_url(&profile.server_url)?;
        let name = profile.name.clone();
        self.data.profiles.insert(name.clone(), profile);
        if self.data.active.is_none() {
            self.data.active = Some(name);
        }
        Ok(())
    }

    /// Removes a profile by name, returning it if it existed.
    pub fn remove(&mut self, name: &str) -> Option<Profile> {
        let removed = self.data.profiles.remove(name);
        if self.data.active.as_deref() == Some(name) {
            self.data.active = self.data.profiles.keys().next().cloned();
        }
        removed
    }

    /// Looks up a profile by name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.data.profiles.get(name)
    }

    /// Returns all stored profiles sorted by name.
    #[must_use]
    pub fn list(&self) -> Vec<&Profile> {
        self.data.profiles.values().collect()
    }

    /// Returns the active profile name, if any.
    #[must_use]
    pub fn active_name(&self) -> Option<&str> {
        self.data.active.as_deref()
    }

    /// Returns the currently active profile, if any.
    #[must_use]
    pub fn active(&self) -> Option<&Profile> {
        let name = self.data.active.as_deref()?;
        self.data.profiles.get(name)
    }

    /// Sets the active profile by name.
    pub fn set_active(&mut self, name: &str) -> Result<()> {
        if !self.data.profiles.contains_key(name) {
            return Err(Error::ProfileNotFound(name.to_owned()));
        }
        self.data.active = Some(name.to_owned());
        Ok(())
    }

    /// Resolves either an explicitly named profile or the active default profile.
    pub fn resolve(&self, name: Option<&str>) -> Result<&Profile> {
        match name {
            Some(n) => self
                .get(n)
                .ok_or_else(|| Error::ProfileNotFound(n.to_owned())),
            None => self
                .active()
                .ok_or_else(|| Error::ProfileNotFound("no active profile configured".into())),
        }
    }
}
