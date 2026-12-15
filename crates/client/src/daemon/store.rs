//! Atomic persistent state store (`state.json`) for `telporad`.
//!
//! Persists Breakpoint rules, Local Mock rules, recent inspector traffic, hybrid saved stacks,
//! local user presets, and `ETag`-cached remote preset catalogs across daemon restarts using
//! `0o600` atomic writes.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::daemon::{state_path, write_private_file_atomic};
use crate::inspector::breakpoints::BreakpointRule;
use crate::inspector::mocks::MockRule;
use crate::inspector::{CapturedExchange, Inspector};
use crate::stacks::{CachedPresetCatalog, SavedStack, StackPresetRecord};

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
}
