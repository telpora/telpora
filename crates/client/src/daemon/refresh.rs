//! Single-flight OAuth 2.1 silent token refresh coordinator for `telporad` (`D22`).
//!
//! Guarantees that concurrent API calls, reconnects, or background polls for the same
//! connection serialize through a single per-profile `tokio::sync::Mutex`, preventing
//! rotating refresh-token reuse-detection races.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::keychain::{Keychain, TokenSlot};
use crate::oauth::{OAUTH_CLIENT_CLI, OAUTH_CLIENT_DESKTOP, refresh_oauth_token};
use crate::profile::Profile;

/// Refresh access tokens when fewer than 120 seconds remain before expiry.
pub const REFRESH_LEAD_MS: i64 = 120_000;

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Typed error returned when resolving a fresh interactive bearer token.
#[derive(Debug, Clone)]
pub enum TokenResolveError {
    Missing,
    ReauthRequired(String),
    Network(String),
    Other(String),
}

impl std::fmt::Display for TokenResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => write!(f, "no credentials stored for this connection"),
            Self::ReauthRequired(msg) => write!(f, "session expired: {msg}"),
            Self::Network(msg) => write!(f, "network error while refreshing session: {msg}"),
            Self::Other(msg) => write!(f, "{msg}"),
        }
    }
}

/// Thread-safe coordinator guarding OAuth token refresh per profile.
#[derive(Debug, Default, Clone)]
pub struct TokenRefreshCoordinator {
    locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    reauth_reasons: Arc<Mutex<HashMap<String, String>>>,
}

impl TokenRefreshCoordinator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn profile_lock(&self, profile_name: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut guard = self
            .locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .entry(profile_name.to_owned())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Marks `profile_name` as needing re-authentication (e.g. after `401` or `invalid_grant`).
    pub fn mark_reauth_required(&self, profile_name: &str, reason: impl Into<String>) {
        if let Ok(mut guard) = self.reauth_reasons.lock() {
            guard.insert(profile_name.to_owned(), reason.into());
        }
    }

    /// Clears any `reauth_required` state for `profile_name` (e.g. after fresh login or refresh).
    pub fn clear_reauth(&self, profile_name: &str) {
        if let Ok(mut guard) = self.reauth_reasons.lock() {
            guard.remove(profile_name);
        }
    }

    /// Returns the recorded re-authentication reason for `profile_name`, if any.
    #[must_use]
    pub fn reauth_reason(&self, profile_name: &str) -> Option<String> {
        self.reauth_reasons
            .lock()
            .ok()
            .and_then(|g| g.get(profile_name).cloned())
    }

    /// Resolves a valid Bearer access token for `profile`, silently refreshing OAuth 2.1
    /// bundles behind a per-profile mutex when within [`REFRESH_LEAD_SECS`] of expiry.
    pub async fn resolve_fresh_token(
        &self,
        profile: &Profile,
        keychain: &Keychain,
        slot: TokenSlot,
    ) -> std::result::Result<String, TokenResolveError> {
        if slot == TokenSlot::Mcp {
            return keychain
                .resolve_token(profile, slot, &profile.server_url)
                .map_err(|e| TokenResolveError::Other(e.to_string()))?
                .ok_or(TokenResolveError::Missing);
        }

        let Some(bundle) = keychain
            .resolve_bundle(profile, &profile.server_url)
            .map_err(|e| TokenResolveError::Other(e.to_string()))?
        else {
            return Err(TokenResolveError::Missing);
        };

        let now_ms = now_unix_ms();
        if !bundle.needs_refresh(now_ms, REFRESH_LEAD_MS) {
            return Ok(bundle.access_token);
        }

        let lock = self.profile_lock(&profile.name);
        let _guard = lock.lock().await;

        // Re-check after acquiring the single-flight lock: another task may have refreshed already.
        let Some(current) = keychain
            .resolve_bundle(profile, &profile.server_url)
            .map_err(|e| TokenResolveError::Other(e.to_string()))?
        else {
            return Err(TokenResolveError::Missing);
        };

        let now_ms = now_unix_ms();
        if current.refresh_token.is_none() {
            if current.is_expired(now_ms) {
                let reason = "Session expired — please sign in again.".to_owned();
                self.mark_reauth_required(&profile.name, reason.clone());
                return Err(TokenResolveError::ReauthRequired(reason));
            }
            return Ok(current.access_token);
        }
        if !current.needs_refresh(now_ms, REFRESH_LEAD_MS) {
            return Ok(current.access_token);
        }

        let Some(refresh_token) = current.refresh_token.as_deref() else {
            return Ok(current.access_token);
        };

        // Use the persisted OAuth `client_id` when present; for legacy bundles stored before
        // `client_id` tracking, try Desktop first and fall back to CLI on client/grant mismatch.
        let refreshed = match current.client_id.as_deref() {
            Some(client_id) => {
                refresh_oauth_token(&profile.server_url, client_id, refresh_token).await
            }
            None => {
                match refresh_oauth_token(&profile.server_url, OAUTH_CLIENT_DESKTOP, refresh_token)
                    .await
                {
                    Ok(resp) => Ok(resp),
                    Err(err) => {
                        let msg = err.to_string();
                        if msg.contains("invalid_client")
                            || msg.contains("invalid_grant")
                            || msg.contains("HTTP 400")
                        {
                            refresh_oauth_token(
                                &profile.server_url,
                                OAUTH_CLIENT_CLI,
                                refresh_token,
                            )
                            .await
                        } else {
                            Err(err)
                        }
                    }
                }
            }
        };

        match refreshed {
            Ok(next_bundle) => {
                let token = next_bundle.access_token.clone();
                keychain
                    .store_bundle(profile, &next_bundle)
                    .map_err(|e| TokenResolveError::Other(e.to_string()))?;
                self.clear_reauth(&profile.name);
                Ok(token)
            }
            Err(err) => {
                let msg = err.to_string();
                let is_terminal = msg.contains("invalid_grant")
                    || msg.contains("HTTP 400")
                    || msg.contains("HTTP 401")
                    || msg.contains("revoked");
                if is_terminal {
                    self.mark_reauth_required(&profile.name, msg.clone());
                    Err(TokenResolveError::ReauthRequired(msg))
                } else if !current.needs_refresh(now_ms, 0) {
                    // Offline or transient failure while access token is still valid — stay signed in.
                    Ok(current.access_token)
                } else {
                    Err(TokenResolveError::Network(msg))
                }
            }
        }
    }
}
