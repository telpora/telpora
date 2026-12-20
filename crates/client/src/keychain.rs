//! Atomic `0600` private credentials store (`0700` dir, cross-process advisory file-locked)
//! and `TELPORA_TOKEN` / `TELPORA_MCP_TOKEN` CI/CD env var resolution with strict isolation
//! between interactive (`tlp_usr_`), MCP (`tlp_mcp_`), and BYOK AI Copilot slots (`D22`).

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use telpora_protocol::{Edition, TokenPrefix};

use crate::daemon::{ensure_private_dir, write_private_file_atomic};
use crate::profile::Profile;
use crate::targets::SavedTargetSecrets;
use crate::{Error, Result};

/// Environment variable used by CI/CD pipelines (`tlp_ci_`) for non-interactive auth.
pub const ENV_TELPORA_TOKEN: &str = "TELPORA_TOKEN";
/// Environment variable for headless MCP agents carrying a dedicated `tlp_mcp_` token.
pub const ENV_TELPORA_MCP_TOKEN: &str = "TELPORA_MCP_TOKEN";

const CREDENTIALS_FILE_NAME: &str = "credentials.toml";

/// Isolated credential storage slot.
///
/// `Mcp` and `AiCopilot` live in dedicated tables so `telpora mcp` can NEVER read or touch
/// interactive `tlp_usr_` entries, and BYOK LLM API keys stay isolated from tunnel tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSlot {
    /// Interactive CLI / Desktop user credentials (`tlp_usr_`, `tlp_srv_`, `tlp_ci_`).
    Interactive,
    /// Dedicated isolated MCP credentials (`tlp_mcp_` on Cloud; `tlp_mcp_`/`tlp_srv_` on Server).
    Mcp,
    /// Dedicated BYOK Local AI Copilot provider API keys (OpenAI, Anthropic, Gemini, etc.).
    AiCopilot,
    /// Dedicated per-SavedTarget policy secrets (`basic_auth`, `bearer_token`, `verify_webhook`, D28).
    TargetSecrets,
}

/// Compact JSON secret bundle persisted inside the `Interactive` slot (`D22`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredSecretBundle {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_unix_ms: Option<i64>,
    #[serde(default = "default_bearer")]
    pub token_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

fn default_bearer() -> String {
    "Bearer".to_owned()
}

impl StoredSecretBundle {
    /// Creates a bundle wrapping a bare static token (e.g. manual API token or `tlp_srv_`).
    #[must_use]
    pub fn bare(token: impl Into<String>) -> Self {
        Self {
            access_token: token.into(),
            refresh_token: None,
            expires_at_unix_ms: None,
            token_type: "Bearer".to_owned(),
            client_id: None,
        }
    }

    /// Parses either a compact JSON secret bundle or a raw token string.
    #[must_use]
    pub fn parse_stored(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.starts_with('{')
            && let Ok(bundle) = serde_json::from_str::<Self>(trimmed)
            && !bundle.access_token.trim().is_empty()
        {
            return bundle;
        }
        Self::bare(trimmed)
    }

    /// Returns `true` when the bundle has a refresh token and is expiring within `lead_ms`.
    #[must_use]
    pub fn needs_refresh(&self, now_unix_ms: i64, lead_ms: i64) -> bool {
        let Some(exp) = self.expires_at_unix_ms else {
            return false;
        };
        self.refresh_token.is_some() && exp <= now_unix_ms + lead_ms
    }

    /// Returns `true` when the bundle's `expires_at_unix_ms` timestamp has already passed.
    #[must_use]
    pub fn is_expired(&self, now_unix_ms: i64) -> bool {
        self.expires_at_unix_ms
            .is_some_and(|exp| exp <= now_unix_ms)
    }
}

/// Abstract secret backend so the atomic `0600` file store and test mocks share one contract.
pub trait SecretBackend: Send + Sync {
    fn get(&self, slot: TokenSlot, token_ref: &str) -> Result<Option<String>>;
    fn set(&self, slot: TokenSlot, token_ref: &str, token: &str) -> Result<()>;
    fn delete(&self, slot: TokenSlot, token_ref: &str) -> Result<()>;
    fn list_keys(&self, _slot: TokenSlot) -> Result<Vec<String>> {
        Ok(Vec::new())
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
    #[serde(default)]
    target_secrets: BTreeMap<String, String>,
}

/// `0600` atomic private credentials store (`0700` parent directory, cross-process locked)
/// shared seamlessly by `Telpora.app`, `telporad`, and `telpora` CLI with zero OS Keychain popups.
#[derive(Debug, Clone)]
pub struct FileFallback {
    path: PathBuf,
}

impl FileFallback {
    /// Returns the default credentials path (`~/.config/telpora/credentials.toml`,
    /// respecting `TELPORA_CONFIG_DIR` when set).
    pub fn default_path() -> Result<PathBuf> {
        Ok(crate::resolve_config_dir()?.join(CREDENTIALS_FILE_NAME))
    }

    /// Creates a file store at an explicit path.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Returns the backing file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn open_lock_file(&self) -> Result<fs::File> {
        if let Some(parent) = self.path.parent() {
            ensure_private_dir(parent).map_err(|e| Error::Io(std::io::Error::other(e)))?;
        }
        let lock_path = self.path.with_extension("toml.lock");
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            Ok(OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .mode(0o600)
                .open(&lock_path)?)
        }
        #[cfg(not(unix))]
        {
            Ok(OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(&lock_path)?)
        }
    }

    fn read_file(&self) -> Result<CredentialsFile> {
        if !self.path.exists() {
            return Ok(CredentialsFile::default());
        }
        let raw = fs::read_to_string(&self.path)?;
        Ok(toml::from_str(&raw)?)
    }

    fn write_file(&self, file: &CredentialsFile) -> Result<()> {
        let encoded = toml::to_string_pretty(file)?;
        write_private_file_atomic(&self.path, encoded.as_bytes())
            .map_err(|e| Error::Io(std::io::Error::other(e)))
    }
}

impl SecretBackend for FileFallback {
    fn get(&self, slot: TokenSlot, token_ref: &str) -> Result<Option<String>> {
        if !self.path.exists() {
            return Ok(None);
        }
        let lock_file = self.open_lock_file()?;
        lock_file.lock_shared()?;
        let res = (|| {
            let data = self.read_file()?;
            let map = match slot {
                TokenSlot::Interactive => &data.interactive,
                TokenSlot::Mcp => &data.mcp,
                TokenSlot::AiCopilot => &data.ai_copilot,
                TokenSlot::TargetSecrets => &data.target_secrets,
            };
            Ok(map.get(token_ref).cloned())
        })();
        let _ = lock_file.unlock();
        res
    }

    fn set(&self, slot: TokenSlot, token_ref: &str, token: &str) -> Result<()> {
        let lock_file = self.open_lock_file()?;
        lock_file.lock()?;
        let res = (|| {
            let mut data = self.read_file()?;
            let map = match slot {
                TokenSlot::Interactive => &mut data.interactive,
                TokenSlot::Mcp => &mut data.mcp,
                TokenSlot::AiCopilot => &mut data.ai_copilot,
                TokenSlot::TargetSecrets => &mut data.target_secrets,
            };
            map.insert(token_ref.to_owned(), token.to_owned());
            self.write_file(&data)
        })();
        let _ = lock_file.unlock();
        res
    }

    fn delete(&self, slot: TokenSlot, token_ref: &str) -> Result<()> {
        if !self.path.exists() {
            return Ok(());
        }
        let lock_file = self.open_lock_file()?;
        lock_file.lock()?;
        let res = (|| {
            let mut data = self.read_file()?;
            let map = match slot {
                TokenSlot::Interactive => &mut data.interactive,
                TokenSlot::Mcp => &mut data.mcp,
                TokenSlot::AiCopilot => &mut data.ai_copilot,
                TokenSlot::TargetSecrets => &mut data.target_secrets,
            };
            map.remove(token_ref);
            self.write_file(&data)
        })();
        let _ = lock_file.unlock();
        res
    }

    fn list_keys(&self, slot: TokenSlot) -> Result<Vec<String>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let lock_file = self.open_lock_file()?;
        lock_file.lock_shared()?;
        let res = (|| {
            let data = self.read_file()?;
            let map = match slot {
                TokenSlot::Interactive => &data.interactive,
                TokenSlot::Mcp => &data.mcp,
                TokenSlot::AiCopilot => &data.ai_copilot,
                TokenSlot::TargetSecrets => &data.target_secrets,
            };
            Ok(map.keys().cloned().collect())
        })();
        let _ = lock_file.unlock();
        res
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
            "cannot store a 'tlp_mcp_' token in the interactive credentials slot".into(),
        )),
        (TokenSlot::Interactive, _, Some(TokenPrefix::User | TokenPrefix::Ci | TokenPrefix::Server)) => {
            Ok(())
        }
        (TokenSlot::Interactive, _, None) => Err(Error::TokenPolicy(
            "unrecognized token prefix (expected tlp_usr_, tlp_ci_, or tlp_srv_)".into(),
        )),
        (TokenSlot::AiCopilot | TokenSlot::TargetSecrets, _, _) => Ok(()),
    }
}

/// High-level credential manager enforcing:
/// 1. Atomic `0600` private credentials file (`0700` dir, cross-process locked) + CI env vars.
/// 2. Strict `server_url` host binding before releasing any token.
/// 3. Complete isolation between [`TokenSlot::Interactive`], [`TokenSlot::Mcp`], and [`TokenSlot::AiCopilot`].
pub struct Keychain {
    store: Box<dyn SecretBackend>,
    allow_env: bool,
}

impl Keychain {
    /// Creates the default credential store at `~/.config/telpora/credentials.toml`
    /// (with CI env var fallback enabled).
    pub fn default_system() -> Result<Self> {
        let path = FileFallback::default_path()?;
        Ok(Self {
            store: Box::new(FileFallback::new(path)),
            allow_env: true,
        })
    }

    /// Creates a file-backed credential store at an explicit path (with env vars disabled).
    #[must_use]
    pub fn file_only(path: impl Into<PathBuf>) -> Self {
        Self {
            store: Box::new(FileFallback::new(path)),
            allow_env: false,
        }
    }

    /// Creates a credential store with a custom backend and env-var toggle.
    #[must_use]
    pub fn with_backend(store: Box<dyn SecretBackend>, allow_env: bool) -> Self {
        Self { store, allow_env }
    }

    /// Stores a compact JSON secret bundle (`access_token`, `refresh_token`, `expires_at`) inside
    /// `TokenSlot::Interactive`, validating token prefix isolation rules.
    pub fn store_bundle(&self, profile: &Profile, bundle: &StoredSecretBundle) -> Result<()> {
        validate_token_for_slot(
            profile.edition,
            TokenSlot::Interactive,
            &bundle.access_token,
        )?;
        let encoded = serde_json::to_string(bundle)?;
        self.store
            .set(TokenSlot::Interactive, &profile.token_ref, &encoded)
    }

    /// Resolves the full [`StoredSecretBundle`] for `profile` (`TokenSlot::Interactive`), verifying
    /// `target_url` matches the profile's bound `server_url`.
    pub fn resolve_bundle(
        &self,
        profile: &Profile,
        target_url: &str,
    ) -> Result<Option<StoredSecretBundle>> {
        profile.validate_target_url(target_url)?;
        if let Some(raw) = self.store.get(TokenSlot::Interactive, &profile.token_ref)? {
            let bundle = StoredSecretBundle::parse_stored(&raw);
            validate_token_for_slot(
                profile.edition,
                TokenSlot::Interactive,
                &bundle.access_token,
            )?;
            return Ok(Some(bundle));
        }

        if self.allow_env
            && let Ok(raw) = std::env::var(ENV_TELPORA_TOKEN)
        {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                validate_token_for_slot(profile.edition, TokenSlot::Interactive, trimmed)?;
                return Ok(Some(StoredSecretBundle::bare(trimmed)));
            }
        }

        Ok(None)
    }

    /// Stores a token for `profile` inside `slot`, validating token prefix isolation rules.
    pub fn store_token(&self, profile: &Profile, slot: TokenSlot, token: &str) -> Result<()> {
        validate_token_for_slot(profile.edition, slot, token)?;
        let payload = if slot == TokenSlot::Interactive {
            serde_json::to_string(&StoredSecretBundle::bare(token.trim()))?
        } else {
            token.trim().to_owned()
        };
        self.store.set(slot, &profile.token_ref, &payload)
    }

    /// Deletes a token for `profile` from `slot`.
    pub fn delete_token(&self, profile: &Profile, slot: TokenSlot) -> Result<()> {
        self.store.delete(slot, &profile.token_ref)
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
        if let Some(raw) = self.store.get(slot, &profile.token_ref)? {
            let token = if slot == TokenSlot::Interactive {
                StoredSecretBundle::parse_stored(&raw).access_token
            } else {
                raw
            };
            validate_token_for_slot(profile.edition, slot, &token)?;
            return Ok(Some(token));
        }

        let env_var = match slot {
            TokenSlot::Interactive => ENV_TELPORA_TOKEN,
            TokenSlot::Mcp => ENV_TELPORA_MCP_TOKEN,
            TokenSlot::AiCopilot | TokenSlot::TargetSecrets => return Ok(None),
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
        self.store.set(TokenSlot::AiCopilot, key_name, trimmed)
    }

    /// Loads a BYOK AI Copilot API key from the isolated `AiCopilot` slot.
    pub fn get_ai_secret(&self, key_name: &str) -> Result<Option<String>> {
        self.store.get(TokenSlot::AiCopilot, key_name)
    }

    /// Deletes a BYOK AI Copilot API key from the isolated `AiCopilot` slot.
    pub fn delete_ai_secret(&self, key_name: &str) -> Result<()> {
        self.store.delete(TokenSlot::AiCopilot, key_name)
    }

    /// Stores per-`SavedTarget` policy secrets strictly inside the isolated `TargetSecrets` slot.
    /// Removes the entry cleanly when all secret fields are empty.
    pub fn store_target_secrets(
        &self,
        target_id: &str,
        secrets: &SavedTargetSecrets,
    ) -> Result<()> {
        if secrets.is_empty() {
            return self.delete_target_secrets(target_id);
        }
        let encoded = serde_json::to_string(secrets)?;
        self.store
            .set(TokenSlot::TargetSecrets, target_id, &encoded)
    }

    /// Loads per-`SavedTarget` policy secrets from the isolated `TargetSecrets` slot.
    pub fn get_target_secrets(&self, target_id: &str) -> Result<SavedTargetSecrets> {
        let Some(raw) = self.store.get(TokenSlot::TargetSecrets, target_id)? else {
            return Ok(SavedTargetSecrets::default());
        };
        serde_json::from_str::<SavedTargetSecrets>(&raw).map_err(Into::into)
    }

    /// Deletes per-`SavedTarget` policy secrets from the isolated `TargetSecrets` slot.
    pub fn delete_target_secrets(&self, target_id: &str) -> Result<()> {
        self.store.delete(TokenSlot::TargetSecrets, target_id)
    }

    /// Garbage-collects orphan `[target_secrets]` entries whose target IDs no longer exist
    /// in `state.json` `saved_targets` (called on `telporad` startup).
    pub fn gc_orphan_target_secrets(&self, live_target_ids: &HashSet<String>) -> Result<usize> {
        let stored_keys = self.store.list_keys(TokenSlot::TargetSecrets)?;
        let mut removed = 0usize;
        for key in stored_keys {
            if !live_target_ids.contains(&key) {
                self.store.delete(TokenSlot::TargetSecrets, &key)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Returns a safe masked representation of a token for UI/CLI display (`tlp_usr_abcd...wxyz`).
    #[must_use]
    pub fn mask_token(token: &str) -> String {
        let trimmed = token.trim();
        let count = trimmed.chars().count();
        if count <= 16 {
            return "****".to_owned();
        }
        let head: String = trimmed.chars().take(12).collect();
        let tail: String = trimmed
            .chars()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!("{head}…{tail}")
    }
}
