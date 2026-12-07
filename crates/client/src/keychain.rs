//! OS Keychain (`keyring`), `0600` protected file fallback for headless Linux, and `TELPORA_TOKEN`
//! CI/CD env var resolution with strict isolation between interactive (`tlp_usr_`) and MCP
//! (`tlp_mcp_`) Keychain slots.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use telpora_protocol::{Edition, TokenPrefix};

use crate::profile::{CONFIG_DIR_NAME, Profile};
use crate::{Error, Result};

/// Environment variable used by CI/CD pipelines (`tlp_ci_`) for non-interactive auth.
pub const ENV_TELPORA_TOKEN: &str = "TELPORA_TOKEN";
/// Environment variable for headless MCP agents carrying a dedicated `tlp_mcp_` token.
pub const ENV_TELPORA_MCP_TOKEN: &str = "TELPORA_MCP_TOKEN";

const KEYRING_SERVICE_INTERACTIVE: &str = "telpora";
const KEYRING_SERVICE_MCP: &str = "telpora-mcp";
const KEYRING_SERVICE_AI: &str = "telpora-ai";
const FALLBACK_FILE_NAME: &str = "credentials.toml";

/// Isolated credential storage slot.
///
/// `Mcp` and `AiCopilot` are stored under completely separate OS Keychain services & fallback
/// sections so `telpora mcp` can NEVER read or touch interactive `tlp_usr_` entries, and BYOK
/// LLM API keys stay isolated from tunnel tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSlot {
    /// Interactive CLI / Desktop user credentials (`tlp_usr_`, `tlp_srv_`, `tlp_ci_`).
    Interactive,
    /// Dedicated isolated MCP credentials (`tlp_mcp_` on Cloud; `tlp_mcp_`/`tlp_srv_` on Server).
    Mcp,
    /// Dedicated BYOK Local AI Copilot provider API keys (OpenAI, Anthropic, Gemini, etc.).
    AiCopilot,
}

impl TokenSlot {
    #[must_use]
    fn service_name(self) -> &'static str {
        match self {
            Self::Interactive => KEYRING_SERVICE_INTERACTIVE,
            Self::Mcp => KEYRING_SERVICE_MCP,
            Self::AiCopilot => KEYRING_SERVICE_AI,
        }
    }

    #[must_use]
    fn account_name(self, token_ref: &str) -> String {
        match self {
            Self::Interactive => format!("interactive:{token_ref}"),
            Self::Mcp => format!("mcp:{token_ref}"),
            Self::AiCopilot => format!("ai:{token_ref}"),
        }
    }
}

/// Abstract secret backend so OS Keychain, `0600` file fallback, and test backends share one contract.
pub trait SecretBackend: Send + Sync {
    fn get(&self, slot: TokenSlot, token_ref: &str) -> Result<Option<String>>;
    fn set(&self, slot: TokenSlot, token_ref: &str, token: &str) -> Result<()>;
    fn delete(&self, slot: TokenSlot, token_ref: &str) -> Result<()>;
}

/// Native OS Keychain backend backed by `keyring` (macOS Keychain, Windows Credential Manager,
/// Linux Secret Service).
#[derive(Debug, Default)]
pub struct OsKeyring;

impl SecretBackend for OsKeyring {
    fn get(&self, slot: TokenSlot, token_ref: &str) -> Result<Option<String>> {
        let entry = keyring::Entry::new(slot.service_name(), &slot.account_name(token_ref))
            .map_err(|e| Error::Keychain(e.to_string()))?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(Error::Keychain(err.to_string())),
        }
    }

    fn set(&self, slot: TokenSlot, token_ref: &str, token: &str) -> Result<()> {
        let entry = keyring::Entry::new(slot.service_name(), &slot.account_name(token_ref))
            .map_err(|e| Error::Keychain(e.to_string()))?;
        entry
            .set_password(token)
            .map_err(|e| Error::Keychain(e.to_string()))
    }

    fn delete(&self, slot: TokenSlot, token_ref: &str) -> Result<()> {
        let entry = keyring::Entry::new(slot.service_name(), &slot.account_name(token_ref))
            .map_err(|e| Error::Keychain(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(Error::Keychain(err.to_string())),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CredentialsFile {
    #[serde(default)]
    interactive: BTreeMap<String, String>,
    #[serde(default)]
    mcp: BTreeMap<String, String>,
    #[serde(default)]
    ai_copilot: BTreeMap<String, String>,
}

/// `0600` protected file fallback strictly for headless Linux environments without a keychain daemon.
#[derive(Debug, Clone)]
pub struct FileFallback {
    path: PathBuf,
}

impl FileFallback {
    /// Returns the default fallback path (`~/.config/telpora/credentials.toml`).
    pub fn default_path() -> Result<PathBuf> {
        let base = dirs::config_dir()
            .ok_or_else(|| Error::Io(std::io::Error::other("could not resolve OS config dir")))?;
        Ok(base.join(CONFIG_DIR_NAME).join(FALLBACK_FILE_NAME))
    }

    /// Creates a fallback store at an explicit path.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Returns the backing file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_file(&self) -> Result<CredentialsFile> {
        if !self.path.exists() {
            return Ok(CredentialsFile::default());
        }
        let raw = fs::read_to_string(&self.path)?;
        Ok(toml::from_str(&raw)?)
    }

    fn write_file(&self, file: &CredentialsFile) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let encoded = toml::to_string_pretty(file)?;
        fs::write(&self.path, encoded)?;
        enforce_owner_only_permissions(&self.path)?;
        Ok(())
    }
}

#[cfg(unix)]
fn enforce_owner_only_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let perms = fs::Permissions::from_mode(0o600);
    fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn enforce_owner_only_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

impl SecretBackend for FileFallback {
    fn get(&self, slot: TokenSlot, token_ref: &str) -> Result<Option<String>> {
        let data = self.read_file()?;
        let map = match slot {
            TokenSlot::Interactive => &data.interactive,
            TokenSlot::Mcp => &data.mcp,
            TokenSlot::AiCopilot => &data.ai_copilot,
        };
        Ok(map.get(token_ref).cloned())
    }

    fn set(&self, slot: TokenSlot, token_ref: &str, token: &str) -> Result<()> {
        let mut data = self.read_file()?;
        let map = match slot {
            TokenSlot::Interactive => &mut data.interactive,
            TokenSlot::Mcp => &mut data.mcp,
            TokenSlot::AiCopilot => &mut data.ai_copilot,
        };
        map.insert(token_ref.to_owned(), token.to_owned());
        self.write_file(&data)
    }

    fn delete(&self, slot: TokenSlot, token_ref: &str) -> Result<()> {
        let mut data = self.read_file()?;
        let map = match slot {
            TokenSlot::Interactive => &mut data.interactive,
            TokenSlot::Mcp => &mut data.mcp,
            TokenSlot::AiCopilot => &mut data.ai_copilot,
        };
        map.remove(token_ref);
        self.write_file(&data)
    }
}

/// Validates that a token's prefix is permitted for the given profile edition and storage slot.
pub fn validate_token_for_slot(edition: Edition, slot: TokenSlot, token: &str) -> Result<()> {
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return Err(Error::TokenPolicy(
            "token must be non-empty and contain no whitespace".into(),
        ));
    }

    let prefix = TokenPrefix::detect(trimmed);
    match (slot, edition, prefix) {
        // MCP on Cloud strictly requires a separately minted `tlp_mcp_` token.
        (TokenSlot::Mcp, Edition::Cloud, Some(TokenPrefix::Mcp)) => Ok(()),
        (TokenSlot::Mcp, Edition::Cloud, _) => Err(Error::TokenPolicy(
            "MCP on cloud profiles strictly requires a dedicated 'tlp_mcp_' token (never 'tlp_usr_' or 'tlp_ci_')".into(),
        )),
        // MCP on self-hosted Server accepts `tlp_mcp_` or `tlp_srv_`, never `tlp_usr_`.
        (TokenSlot::Mcp, Edition::Server, Some(TokenPrefix::Mcp | TokenPrefix::Server)) => Ok(()),
        (TokenSlot::Mcp, Edition::Server, _) => Err(Error::TokenPolicy(
            "MCP on server profiles requires a 'tlp_mcp_' or 'tlp_srv_' token".into(),
        )),
        // Interactive slot must not store MCP tokens.
        (TokenSlot::Interactive, _, Some(TokenPrefix::Mcp)) => Err(Error::TokenPolicy(
            "cannot store a 'tlp_mcp_' token in the interactive Keychain slot".into(),
        )),
        (TokenSlot::Interactive, _, Some(TokenPrefix::User | TokenPrefix::Ci | TokenPrefix::Server)) => {
            Ok(())
        }
        (TokenSlot::Interactive, _, None) => Err(Error::TokenPolicy(
            "unrecognized token prefix (expected tlp_usr_, tlp_ci_, or tlp_srv_)".into(),
        )),
        (TokenSlot::AiCopilot, _, _) => Ok(()),
    }
}

/// High-level credential manager enforcing:
/// 1. OS Keychain -> `0600` file fallback -> `TELPORA_TOKEN` env var (for CI/CD).
/// 2. Strict `server_url` host binding before releasing any token.
/// 3. Complete isolation between [`TokenSlot::Interactive`] and [`TokenSlot::Mcp`].
pub struct Keychain {
    primary: Option<Box<dyn SecretBackend>>,
    fallback: FileFallback,
    allow_env: bool,
}

impl Keychain {
    /// Creates the production keychain: OS Keychain primary + `0600` file fallback + env vars.
    pub fn default_system() -> Result<Self> {
        let fallback_path = FileFallback::default_path()?;
        Ok(Self {
            primary: Some(Box::new(OsKeyring)),
            fallback: FileFallback::new(fallback_path),
            allow_env: true,
        })
    }

    /// Creates a file-backed keychain (for headless Linux or deterministic tests without touching
    /// the host OS Keychain).
    #[must_use]
    pub fn file_only(path: impl Into<PathBuf>) -> Self {
        Self {
            primary: None,
            fallback: FileFallback::new(path),
            allow_env: false,
        }
    }

    /// Creates a keychain with a custom primary backend and fallback path (useful for testing
    /// fallback transitions).
    #[must_use]
    pub fn with_backends(
        primary: Option<Box<dyn SecretBackend>>,
        fallback: FileFallback,
        allow_env: bool,
    ) -> Self {
        Self {
            primary,
            fallback,
            allow_env,
        }
    }

    /// Stores a token for `profile` inside `slot`, validating token prefix isolation rules.
    pub fn store_token(&self, profile: &Profile, slot: TokenSlot, token: &str) -> Result<()> {
        validate_token_for_slot(profile.edition, slot, token)?;
        if let Some(primary) = &self.primary
            && primary.set(slot, &profile.token_ref, token).is_ok()
        {
            return Ok(());
        }
        self.fallback.set(slot, &profile.token_ref, token)
    }

    /// Deletes a token for `profile` from `slot` (both primary and fallback).
    pub fn delete_token(&self, profile: &Profile, slot: TokenSlot) -> Result<()> {
        if let Some(primary) = &self.primary {
            let _ = primary.delete(slot, &profile.token_ref);
        }
        self.fallback.delete(slot, &profile.token_ref)
    }

    /// Resolves the token for `profile` and `slot`, verifying that `target_url` matches the
    /// profile's bound `server_url` so tokens are NEVER sent to a mismatched host.
    pub fn resolve_token(
        &self,
        profile: &Profile,
        slot: TokenSlot,
        target_url: &str,
    ) -> Result<Option<String>> {
        profile.validate_target_url(target_url)?;
        self.resolve_token_with_env(profile, slot, |key| {
            if self.allow_env {
                std::env::var(key).ok()
            } else {
                None
            }
        })
    }

    /// Deterministic resolver accepting a custom environment lookup function (used in tests).
    pub fn resolve_token_with_env<F>(
        &self,
        profile: &Profile,
        slot: TokenSlot,
        env_lookup: F,
    ) -> Result<Option<String>>
    where
        F: Fn(&str) -> Option<String>,
    {
        // 1. Primary OS Keychain (strictly scoped to `slot`).
        if let Some(primary) = &self.primary
            && let Ok(Some(token)) = primary.get(slot, &profile.token_ref)
        {
            validate_token_for_slot(profile.edition, slot, &token)?;
            return Ok(Some(token));
        }

        // 2. `0600` protected file fallback (strictly scoped to `slot`).
        if let Some(token) = self.fallback.get(slot, &profile.token_ref)? {
            validate_token_for_slot(profile.edition, slot, &token)?;
            return Ok(Some(token));
        }

        // 3. Environment variable fallback (`TELPORA_TOKEN` for Interactive CI/CD;
        //    `TELPORA_MCP_TOKEN` for headless MCP — NEVER falls back to `TELPORA_TOKEN` for MCP).
        let env_var = match slot {
            TokenSlot::Interactive => ENV_TELPORA_TOKEN,
            TokenSlot::Mcp => ENV_TELPORA_MCP_TOKEN,
            TokenSlot::AiCopilot => return Ok(None),
        };
        if let Some(raw) = env_lookup(env_var) {
            let trimmed = raw.trim().to_owned();
            if !trimmed.is_empty() {
                validate_token_for_slot(profile.edition, slot, &trimmed)?;
                return Ok(Some(trimmed));
            }
        }

        Ok(None)
    }

    /// Stores a BYOK AI Copilot API key strictly inside the isolated `AiCopilot` slot.
    pub fn store_ai_secret(&self, key_name: &str, secret: &str) -> Result<()> {
        let trimmed = secret.trim();
        if trimmed.is_empty() {
            return self.delete_ai_secret(key_name);
        }
        if let Some(primary) = &self.primary
            && primary.set(TokenSlot::AiCopilot, key_name, trimmed).is_ok()
        {
            return Ok(());
        }
        self.fallback.set(TokenSlot::AiCopilot, key_name, trimmed)
    }

    /// Loads a BYOK AI Copilot API key from the isolated `AiCopilot` slot.
    pub fn get_ai_secret(&self, key_name: &str) -> Result<Option<String>> {
        if let Some(primary) = &self.primary
            && let Ok(Some(secret)) = primary.get(TokenSlot::AiCopilot, key_name)
        {
            return Ok(Some(secret));
        }
        self.fallback.get(TokenSlot::AiCopilot, key_name)
    }

    /// Deletes a BYOK AI Copilot API key from the isolated `AiCopilot` slot.
    pub fn delete_ai_secret(&self, key_name: &str) -> Result<()> {
        if let Some(primary) = &self.primary {
            let _ = primary.delete(TokenSlot::AiCopilot, key_name);
        }
        self.fallback.delete(TokenSlot::AiCopilot, key_name)
    }

    /// Masks a secret token for safe CLI/UI display (`tlp_usr_****abcd`).
    #[must_use]
    pub fn mask_token(token: &str) -> String {
        let trimmed = token.trim();
        if trimmed.len() <= 12 {
            return "****".to_owned();
        }
        let head = &trimmed[..8];
        let tail = &trimmed[trimmed.len() - 4..];
        format!("{head}****{tail}")
    }
}
