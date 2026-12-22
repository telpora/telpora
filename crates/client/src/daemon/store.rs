//! Atomic persistent state store (`state.json`) for `telporad`.
//!
//! Persists Breakpoint rules, Local Mock rules, recent inspector traffic, hybrid saved stacks,
//! local user presets, and `ETag`-cached remote preset catalogs across daemon restarts using
//! `0o600` atomic writes.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::daemon::{state_path, write_private_file_atomic};
use crate::inspector::breakpoints::BreakpointRule;
use crate::inspector::mocks::MockRule;
use crate::inspector::{CapturedExchange, Inspector};
use crate::keychain::Keychain;
use crate::stacks::{CachedPresetCatalog, SavedStack, StackPresetRecord};
use crate::targets::{
    SavedTarget, SavedTargetSecrets, TargetKind, TargetSecretUpdates, apply_secret_updates,
    validate_saved_target,
};

const MAX_PERSISTED_ENTRIES: usize = 200;

/// Serialized daemon state snapshot stored in `state.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedDaemonState {
    #[serde(default)]
    pub breakpoints: Vec<BreakpointRule>,
    #[serde(default = "default_true_store")]
    pub breakpoints_global_enabled: bool,
    #[serde(default)]
    pub mocks: Vec<MockRule>,
    #[serde(default)]
    pub recent_entries: Vec<CapturedExchange>,
    #[serde(default)]
    pub saved_stacks: Vec<SavedStack>,
    #[serde(default)]
    pub local_presets: Vec<StackPresetRecord>,
    #[serde(default)]
    pub saved_targets: Vec<SavedTarget>,
    /// Persistently dismissed proxy warning keys (`D32`) so dismissed warnings never reappear.
    #[serde(default)]
    pub dismissed_warnings: HashSet<String>,
}

fn default_true_store() -> bool {
    true
}

impl Default for PersistedDaemonState {
    fn default() -> Self {
        Self {
            breakpoints: Vec::new(),
            breakpoints_global_enabled: true,
            mocks: Vec::new(),
            recent_entries: Vec::new(),
            saved_stacks: Vec::new(),
            local_presets: Vec::new(),
            saved_targets: Vec::new(),
            dismissed_warnings: HashSet::new(),
        }
    }
}

/// Thread-safe persistent store backing `telporad`.
pub struct DaemonStateStore {
    path: PathBuf,
    presets_cache_path: PathBuf,
    state: Mutex<PersistedDaemonState>,
    preset_cache: Mutex<HashMap<String, CachedPresetCatalog>>,
}

impl DaemonStateStore {
    /// Loads daemon state from the default platform path (`state.json`).
    pub fn load_default() -> Result<Self, String> {
        Self::load(state_path()?)
    }

    /// Loads daemon state from an explicit path (creating an empty in-memory state if absent).
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        let presets_cache_path = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("cache")
            .join("presets.json");
        let state = if path.exists() {
            fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<PersistedDaemonState>(&raw).ok())
                .unwrap_or_default()
        } else {
            PersistedDaemonState::default()
        };
        let preset_cache = if presets_cache_path.exists() {
            fs::read_to_string(&presets_cache_path)
                .ok()
                .and_then(|raw| {
                    serde_json::from_str::<HashMap<String, CachedPresetCatalog>>(&raw).ok()
                })
                .unwrap_or_default()
        } else {
            HashMap::new()
        };
        Ok(Self {
            path,
            presets_cache_path,
            state: Mutex::new(state),
            preset_cache: Mutex::new(preset_cache),
        })
    }

    /// Returns the backing file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns `true` if the given proxy warning dismiss key has been persistently dismissed (`D32`).
    #[must_use]
    pub fn is_warning_dismissed(&self, key: &str) -> bool {
        let guard = self.state.lock().expect("daemon store lock");
        guard.dismissed_warnings.contains(key)
    }

    /// Lists all persistently dismissed warning keys (`D32`).
    #[must_use]
    pub fn list_dismissed_warnings(&self) -> Vec<String> {
        let guard = self.state.lock().expect("daemon store lock");
        let mut keys: Vec<String> = guard.dismissed_warnings.iter().cloned().collect();
        keys.sort();
        keys
    }

    /// Persistently dismisses a proxy warning key so it never reappears (`D32`).
    pub fn dismiss_warning(&self, key: &str) -> Result<bool, String> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return Err("warning dismiss key must not be empty".to_owned());
        }
        let mut guard = self.state.lock().expect("daemon store lock");
        let inserted = guard.dismissed_warnings.insert(trimmed.to_owned());
        if inserted {
            self.flush_locked(&guard)?;
        }
        Ok(inserted)
    }

    /// Removes a dismissed warning key (or all keys when `key.is_none()`) (`D32`).
    pub fn reset_dismissed_warnings(&self, key: Option<&str>) -> Result<usize, String> {
        let mut guard = self.state.lock().expect("daemon store lock");
        let removed = match key.map(str::trim).filter(|s| !s.is_empty()) {
            Some(k) => usize::from(guard.dismissed_warnings.remove(k)),
            None => {
                let count = guard.dismissed_warnings.len();
                guard.dismissed_warnings.clear();
                count
            }
        };
        if removed > 0 {
            self.flush_locked(&guard)?;
        }
        Ok(removed)
    }

    fn flush_locked(&self, state: &PersistedDaemonState) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
        write_private_file_atomic(&self.path, &bytes)
    }

    fn flush_preset_cache_locked(
        &self,
        cache: &HashMap<String, CachedPresetCatalog>,
    ) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(cache).map_err(|e| e.to_string())?;
        write_private_file_atomic(&self.presets_cache_path, &bytes)
    }

    /// Hydrates an [`Inspector`] with persisted breakpoints, mocks, and recent traffic entries.
    pub fn hydrate_inspector(&self, inspector: &Inspector) {
        let snapshot = self.state.lock().map(|g| g.clone()).unwrap_or_default();
        inspector.breakpoints().set_rules(snapshot.breakpoints);
        inspector
            .breakpoints()
            .set_global_enabled(snapshot.breakpoints_global_enabled);
        inspector.mocks().set_rules(snapshot.mocks);
        inspector.hydrate_entries(snapshot.recent_entries);
    }

    /// Persists current breakpoint and mock rules immediately.
    pub fn persist_rules(&self, inspector: &Inspector) -> Result<(), String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "daemon state lock poisoned".to_owned())?;
        guard.breakpoints = inspector.breakpoints().list_rules();
        guard.breakpoints_global_enabled = inspector.breakpoints().is_global_enabled();
        guard.mocks = inspector.mocks().list();
        self.flush_locked(&guard)
    }

    /// Persists breakpoints, mocks, and recent traffic entries (called on graceful shutdown).
    pub fn persist_full_snapshot(&self, inspector: &Inspector) -> Result<(), String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "daemon state lock poisoned".to_owned())?;
        guard.breakpoints = inspector.breakpoints().list_rules();
        guard.breakpoints_global_enabled = inspector.breakpoints().is_global_enabled();
        guard.mocks = inspector.mocks().list();
        guard.recent_entries = inspector.export_recent_entries(MAX_PERSISTED_ENTRIES);
        self.flush_locked(&guard)
    }

    // -------------------------------------------------------------------------
    // Hybrid Multi-Stack Registry (`D20`)
    // -------------------------------------------------------------------------

    /// Lists all saved stacks ordered by most recently updated first.
    #[must_use]
    pub fn list_saved_stacks(&self) -> Vec<SavedStack> {
        let mut list = self
            .state
            .lock()
            .map(|g| g.saved_stacks.clone())
            .unwrap_or_default();
        list.sort_by(|a, b| {
            b.updated_at_ms
                .cmp(&a.updated_at_ms)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        list
    }

    /// Finds a saved stack by ID or case-insensitive name.
    #[must_use]
    pub fn find_saved_stack(&self, id_or_name: &str) -> Option<SavedStack> {
        let q = id_or_name.trim().to_ascii_lowercase();
        self.state.lock().ok().and_then(|g| {
            g.saved_stacks
                .iter()
                .find(|s| s.id == id_or_name || s.name.to_ascii_lowercase() == q)
                .cloned()
        })
    }

    /// Upserts a saved stack (matching by `id` or identical `file_path`) and persists atomically.
    pub fn upsert_saved_stack(&self, mut stack: SavedStack) -> Result<SavedStack, String> {
        stack.file_path = stack.file_path.map(|p| crate::clean_path_str(&p));
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "daemon state lock poisoned".to_owned())?;
        if let Some(existing) = guard.saved_stacks.iter_mut().find(|s| {
            s.id == stack.id
                || (stack.file_path.is_some()
                    && s.file_path.as_deref().map(crate::clean_path_str) == stack.file_path)
        }) {
            let preserved_id = existing.id.clone();
            *existing = stack;
            existing.id = preserved_id;
            let saved = existing.clone();
            self.flush_locked(&guard)?;
            return Ok(saved);
        }
        guard.saved_stacks.push(stack.clone());
        self.flush_locked(&guard)?;
        Ok(stack)
    }

    /// Removes a saved stack by ID or name, returning `true` if deleted.
    pub fn delete_saved_stack(&self, id_or_name: &str) -> Result<bool, String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "daemon state lock poisoned".to_owned())?;
        let q = id_or_name.trim().to_ascii_lowercase();
        let before = guard.saved_stacks.len();
        guard
            .saved_stacks
            .retain(|s| s.id != id_or_name && s.name.to_ascii_lowercase() != q);
        let removed = guard.saved_stacks.len() < before;
        if removed {
            self.flush_locked(&guard)?;
        }
        Ok(removed)
    }

    // -------------------------------------------------------------------------
    // Local User Presets & ETag-Cached Remote Catalog (`D20`)
    // -------------------------------------------------------------------------

    /// Lists all locally stored user presets.
    #[must_use]
    pub fn list_local_presets(&self) -> Vec<StackPresetRecord> {
        self.state
            .lock()
            .map(|g| g.local_presets.clone())
            .unwrap_or_default()
    }

    /// Upserts a local user preset (by `id` or `slug`) and persists atomically.
    pub fn upsert_local_preset(
        &self,
        preset: StackPresetRecord,
    ) -> Result<StackPresetRecord, String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "daemon state lock poisoned".to_owned())?;
        if let Some(existing) = guard
            .local_presets
            .iter_mut()
            .find(|p| p.id == preset.id || p.slug == preset.slug)
        {
            let preserved_id = existing.id.clone();
            *existing = preset;
            existing.id = preserved_id;
            let saved = existing.clone();
            self.flush_locked(&guard)?;
            return Ok(saved);
        }
        guard.local_presets.push(preset.clone());
        self.flush_locked(&guard)?;
        Ok(preset)
    }

    /// Deletes a local user preset by ID or slug, returning `true` if removed.
    pub fn delete_local_preset(&self, id_or_slug: &str) -> Result<bool, String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "daemon state lock poisoned".to_owned())?;
        let before = guard.local_presets.len();
        guard
            .local_presets
            .retain(|p| p.id != id_or_slug && p.slug != id_or_slug);
        let removed = guard.local_presets.len() < before;
        if removed {
            self.flush_locked(&guard)?;
        }
        Ok(removed)
    }

    /// Returns the cached remote preset catalog for `cache_key` (e.g. `server_url`).
    #[must_use]
    pub fn get_cached_remote_presets(&self, cache_key: &str) -> Option<CachedPresetCatalog> {
        self.preset_cache
            .lock()
            .ok()
            .and_then(|g| g.get(cache_key).cloned())
    }

    /// Persists an updated remote preset catalog + `ETag` under `cache_key` in `cache/presets.json`.
    pub fn set_cached_remote_presets(
        &self,
        cache_key: impl Into<String>,
        catalog: CachedPresetCatalog,
    ) -> Result<(), String> {
        let mut guard = self
            .preset_cache
            .lock()
            .map_err(|_| "preset cache lock poisoned".to_owned())?;
        guard.insert(cache_key.into(), catalog);
        self.flush_preset_cache_locked(&guard)
    }

    // -------------------------------------------------------------------------
    // Daemon-Owned Persistent Saved Targets (`D28`)
    // -------------------------------------------------------------------------

    /// Returns all persisted target IDs across every profile/workspace (used for startup secret GC).
    #[must_use]
    pub fn all_saved_target_ids(&self) -> HashSet<String> {
        self.state
            .lock()
            .map(|g| g.saved_targets.iter().map(|t| t.id.clone()).collect())
            .unwrap_or_default()
    }

    /// Lists saved targets strictly filtered to the active `(profile, workspace_id)` scope
    /// (and optional `kind`), sorted by `last_used_at_ms` desc then `updated_at_ms` desc.
    #[must_use]
    pub fn list_saved_targets(
        &self,
        profile: &str,
        workspace_id: Option<&str>,
        kind: Option<TargetKind>,
    ) -> Vec<SavedTarget> {
        let mut list: Vec<SavedTarget> = self
            .state
            .lock()
            .map(|g| {
                g.saved_targets
                    .iter()
                    .filter(|t| {
                        t.profile == profile
                            && t.workspace_id.as_deref() == workspace_id
                            && kind.is_none_or(|k| t.kind == k)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        list.sort_by(|a, b| {
            b.last_used_at_ms
                .unwrap_or(0)
                .cmp(&a.last_used_at_ms.unwrap_or(0))
                .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
                .then_with(|| a.target_key.cmp(&b.target_key))
        });
        list
    }

    /// Finds a saved target by ID strictly within the active `(profile, workspace_id)` scope.
    #[must_use]
    pub fn find_saved_target_in_scope(
        &self,
        id: &str,
        profile: &str,
        workspace_id: Option<&str>,
    ) -> Option<SavedTarget> {
        self.state.lock().ok().and_then(|g| {
            g.saved_targets
                .iter()
                .find(|t| {
                    t.id == id && t.profile == profile && t.workspace_id.as_deref() == workspace_id
                })
                .cloned()
        })
    }

    /// Finds a saved target by canonical `target_key` strictly within `(profile, workspace_id)`.
    #[must_use]
    pub fn find_saved_target_by_key(
        &self,
        profile: &str,
        workspace_id: Option<&str>,
        target_key: &str,
    ) -> Option<SavedTarget> {
        self.state.lock().ok().and_then(|g| {
            g.saved_targets
                .iter()
                .find(|t| {
                    t.profile == profile
                        && t.workspace_id.as_deref() == workspace_id
                        && t.target_key == target_key
                })
                .cloned()
        })
    }

    /// Serialized, crash-safe upsert of a [`SavedTarget`] + its isolated secrets in `credentials.toml`.
    ///
    /// Write ordering under the state lock:
    /// 1. Validate structure + resolve existing target ID (if updating by `id` or `(profile, workspace_id, target_key)`).
    /// 2. Apply tri-state `secret_updates` and write `credentials.toml` FIRST (atomic `0o600`, advisory-locked).
    /// 3. Update safe `SavedSecretFlags` on the target and atomically flush `state.json` SECOND.
    ///
    /// If a crash happens between steps 2 and 3, startup orphan GC reclaims the unused secret entry,
    /// guaranteeing `state.json` never advertises `has_* = true` without a backing secret.
    pub fn save_target_with_secrets(
        &self,
        mut target: SavedTarget,
        secret_updates: &TargetSecretUpdates,
        keychain: &Keychain,
    ) -> Result<(SavedTarget, SavedTargetSecrets), String> {
        validate_saved_target(&target)?;
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "daemon state lock poisoned".to_owned())?;

        // Match existing entry strictly within the same (profile, workspace_id) scope.
        let existing_idx = guard.saved_targets.iter().position(|t| {
            t.profile == target.profile
                && t.workspace_id == target.workspace_id
                && (t.id == target.id || t.target_key == target.target_key)
        });

        let (resolved_id, preserved_last_used) = if let Some(idx) = existing_idx {
            let ex = &guard.saved_targets[idx];
            (ex.id.clone(), ex.last_used_at_ms)
        } else {
            (target.id.clone(), target.last_used_at_ms)
        };
        target.id = resolved_id.clone();
        if target.last_used_at_ms.is_none() {
            target.last_used_at_ms = preserved_last_used;
        }

        // 1. Hydrate existing secrets, apply tri-state updates, and write credentials.toml FIRST.
        let existing_secrets = keychain
            .get_target_secrets(&resolved_id)
            .map_err(|e| format!("failed reading target secrets: {e}"))?;
        let next_secrets = apply_secret_updates(&existing_secrets, secret_updates)?;
        keychain
            .store_target_secrets(&resolved_id, &next_secrets)
            .map_err(|e| format!("failed storing target secrets: {e}"))?;

        // 2. Record safe flags only and flush state.json SECOND.
        target.secrets = next_secrets.to_flags();
        if let Some(idx) = existing_idx {
            guard.saved_targets[idx] = target.clone();
        } else {
            guard.saved_targets.push(target.clone());
        }
        self.flush_locked(&guard)?;

        Ok((target, next_secrets))
    }

    /// Updates `last_used_at_ms` for a saved target within `(profile, workspace_id)` atomically.
    pub fn touch_saved_target_used(
        &self,
        id: &str,
        profile: &str,
        workspace_id: Option<&str>,
        now_ms: i64,
    ) -> Result<(), String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "daemon state lock poisoned".to_owned())?;
        if let Some(entry) = guard.saved_targets.iter_mut().find(|t| {
            t.id == id && t.profile == profile && t.workspace_id.as_deref() == workspace_id
        }) {
            entry.last_used_at_ms = Some(now_ms);
            self.flush_locked(&guard)?;
        }
        Ok(())
    }

    /// Crash-safe scoped deletion of a [`SavedTarget`] and its isolated secrets.
    ///
    /// Ordering under the state lock:
    /// 1. Remove from `state.json` FIRST and flush atomically.
    /// 2. Delete from `credentials.toml` `[target_secrets]` SECOND (best-effort; startup GC reclaims if crash occurs).
    pub fn delete_target_with_secrets(
        &self,
        id: &str,
        profile: &str,
        workspace_id: Option<&str>,
        keychain: &Keychain,
    ) -> Result<bool, String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "daemon state lock poisoned".to_owned())?;
        let before = guard.saved_targets.len();
        guard.saved_targets.retain(|t| {
            !(t.id == id && t.profile == profile && t.workspace_id.as_deref() == workspace_id)
        });
        let removed = guard.saved_targets.len() < before;
        if removed {
            self.flush_locked(&guard)?;
            let _ = keychain.delete_target_secrets(id);
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::targets::{SavedTargetPolicy, SecretUpdate};

    fn sample_target(id: &str, profile: &str, ws: Option<&str>, key: &str) -> SavedTarget {
        SavedTarget {
            id: id.to_owned(),
            profile: profile.to_owned(),
            workspace_id: ws.map(str::to_owned),
            kind: TargetKind::Http,
            target_key: key.to_owned(),
            target: key.to_owned(),
            source: Some("valet".to_owned()),
            name: Some("app".to_owned()),
            subdomain: Some("my-app".to_owned()),
            domain: None,
            region: None,
            remote_port: None,
            host_header: None,
            routes: Vec::new(),
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            prevent_cors: true,
            no_vite: false,
            no_inbox_replay: false,
            spa: false,
            dir_listing: false,
            policy: SavedTargetPolicy::default(),
            secrets: Default::default(),
            updated_at_ms: 1000,
            last_used_at_ms: None,
        }
    }

    #[test]
    fn saved_targets_isolate_secrets_enforce_scope_and_gc_orphans() {
        let tmp = tempfile::tempdir().unwrap();
        let store = DaemonStateStore::load(tmp.path().join("state.json")).unwrap();
        let kc = Keychain::file_only(tmp.path().join("credentials.toml"));

        let t1 = sample_target("tgt_1", "cloud", Some("ws_a"), "https://app.telpora.test");
        let updates = TargetSecretUpdates {
            basic_auth: SecretUpdate::Set("dev:super_secret_pw".to_owned()),
            bearer_token: SecretUpdate::Set("tok_secret_xyz".to_owned()),
            verify_webhook: SecretUpdate::Set("stripe:whsec_secret_777".to_owned()),
        };

        let (saved, _) = store.save_target_with_secrets(t1, &updates, &kc).unwrap();
        assert!(saved.secrets.has_basic_auth);
        assert_eq!(saved.secrets.basic_auth_username.as_deref(), Some("dev"));
        assert!(saved.secrets.has_bearer_token);
        assert!(saved.secrets.has_verify_webhook);
        assert_eq!(
            saved.secrets.verify_webhook_provider.as_deref(),
            Some("stripe")
        );

        // Verify ZERO plaintext secrets in state.json
        let state_raw = fs::read_to_string(store.path()).unwrap();
        assert!(!state_raw.contains("super_secret_pw"));
        assert!(!state_raw.contains("tok_secret_xyz"));
        assert!(!state_raw.contains("whsec_secret_777"));

        // Verify scope isolation: ws_b cannot see or delete ws_a's target
        assert!(
            store
                .list_saved_targets("cloud", Some("ws_b"), None)
                .is_empty()
        );
        assert!(
            store
                .find_saved_target_in_scope("tgt_1", "cloud", Some("ws_b"))
                .is_none()
        );
        assert!(
            !store
                .delete_target_with_secrets("tgt_1", "cloud", Some("ws_b"), &kc)
                .unwrap()
        );

        // Seed an orphan secret and run GC
        kc.store_target_secrets(
            "tgt_orphan",
            &SavedTargetSecrets {
                bearer_token: Some("orphan_tok".to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
        let gc_count = kc
            .gc_orphan_target_secrets(&store.all_saved_target_ids())
            .unwrap();
        assert_eq!(gc_count, 1);
        assert!(kc.get_target_secrets("tgt_orphan").unwrap().is_empty());
        assert_eq!(
            kc.get_target_secrets("tgt_1")
                .unwrap()
                .bearer_token
                .as_deref(),
            Some("tok_secret_xyz")
        );

        // Scoped delete removes from both state.json and credentials.toml
        assert!(
            store
                .delete_target_with_secrets("tgt_1", "cloud", Some("ws_a"), &kc)
                .unwrap()
        );
        assert!(kc.get_target_secrets("tgt_1").unwrap().is_empty());
    }
}
