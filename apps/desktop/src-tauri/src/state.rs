//! Pure `DaemonClient` application state and persisted Desktop preferences (`desktop.toml`).
//!
//! Per ADR D19, Telpora Desktop NEVER runs an embedded tunnel or inspector engine — it attaches
//! to or auto-spawns the external `telpora daemon run` process so CLI, Desktop, Tray, Web Inspector,
//! and MCP always share one live zero-polling engine.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::daemon_dir;
use telpora_client::daemon::refresh::TokenRefreshCoordinator;
use telpora_client::keychain::Keychain;
use telpora_client::oauth::CancellationToken;
use telpora_client::profile::ProfileStore;
use telpora_client::{resolve_config_dir, write_config_file_atomic};
use tokio::sync::Mutex;

/// Persisted Desktop UI preferences stored in `<config_dir>/telpora/desktop.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopPrefs {
    #[serde(default = "default_true")]
    pub notifications_enabled: bool,
    #[serde(default = "default_true")]
    pub notify_5xx: bool,
    #[serde(default = "default_true")]
    pub notify_breakpoints: bool,
    #[serde(default = "default_true")]
    pub notify_disconnects: bool,
    #[serde(default = "default_shortcut")]
    pub global_shortcut: String,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_true")]
    pub crash_reporting: bool,
    #[serde(default)]
    pub auto_focus_breakpoints: bool,
}

fn default_true() -> bool {
    true
}

fn default_shortcut() -> String {
    "Alt+Shift+T".to_owned()
}

fn default_theme() -> String {
    "system".to_owned()
}

impl Default for DesktopPrefs {
    fn default() -> Self {
        Self {
            notifications_enabled: true,
            notify_5xx: true,
            notify_breakpoints: true,
            notify_disconnects: true,
            global_shortcut: default_shortcut(),
            onboarding_completed: false,
            theme: default_theme(),
            crash_reporting: true,
            auto_focus_breakpoints: false,
        }
    }
}

static CRASH_REPORTING_ENABLED: AtomicBool = AtomicBool::new(true);

/// Updates the runtime crash-reporting opt-in flag read by Sentry's `before_send` hook.
pub fn set_crash_reporting_enabled(enabled: bool) {
    CRASH_REPORTING_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Returns whether anonymous crash & error reporting is currently enabled.
#[must_use]
pub fn crash_reporting_enabled() -> bool {
    CRASH_REPORTING_ENABLED.load(Ordering::Relaxed)
}

impl DesktopPrefs {
    fn path() -> Result<PathBuf, String> {
        resolve_config_dir()
            .map(|dir| dir.join("desktop.toml"))
            .map_err(|e| e.to_string())
    }

    #[must_use]
    pub fn load() -> Self {
        let mut loaded = Self::path()
            .ok()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| toml::from_str::<Self>(&raw).ok())
            .unwrap_or_default();
        // Migrate legacy browser-conflicting default (`Cmd/Ctrl+Shift+T` = Reopen Closed Tab).
        if loaded.global_shortcut.trim() == "CommandOrControl+Shift+T" {
            loaded.global_shortcut = default_shortcut();
            let _ = loaded.save();
        }
        set_crash_reporting_enabled(loaded.crash_reporting);
        loaded
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path()?;
        let encoded = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_config_file_atomic(&path, encoded.as_bytes()).map_err(|e| e.to_string())
    }
}

/// Shared Tauri managed state holding the live `DaemonClient` connection and Desktop prefs.
#[derive(Clone)]
pub struct AppState {
    client: Arc<Mutex<Option<DaemonClient>>>,
    daemon_stopped: Arc<AtomicBool>,
    prefs: Arc<RwLock<DesktopPrefs>>,
    bundled_cli_path: Arc<RwLock<Option<PathBuf>>>,
    oauth_cancel: Arc<Mutex<Option<CancellationToken>>>,
    refresh: Arc<TokenRefreshCoordinator>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            client: Arc::new(Mutex::new(None)),
            daemon_stopped: Arc::new(AtomicBool::new(false)),
            prefs: Arc::new(RwLock::new(DesktopPrefs::load())),
            bundled_cli_path: Arc::new(RwLock::new(None)),
            oauth_cancel: Arc::new(Mutex::new(None)),
            refresh: Arc::new(TokenRefreshCoordinator::new()),
        }
    }

    /// Returns the shared process-wide OAuth token refresh coordinator (`POST-H35`).
    #[must_use]
    pub fn refresh_coordinator(&self) -> &TokenRefreshCoordinator {
        &self.refresh
    }

    pub fn mark_daemon_stopped(&self, stopped: bool) {
        self.daemon_stopped.store(stopped, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_daemon_stopped(&self) -> bool {
        self.daemon_stopped.load(Ordering::Relaxed)
    }

    /// Cancels any previous in-flight browser OAuth login and registers a fresh cancellation token.
    pub async fn begin_oauth_flow(&self) -> CancellationToken {
        let mut guard = self.oauth_cancel.lock().await;
        if let Some(prev) = guard.take() {
            prev.cancel();
        }
        let next = CancellationToken::new();
        *guard = Some(next.clone());
        next
    }

    /// Cancels any active browser OAuth login.
    pub async fn cancel_oauth_flow(&self) {
        let mut guard = self.oauth_cancel.lock().await;
        if let Some(prev) = guard.take() {
            prev.cancel();
        }
    }

    pub fn set_bundled_cli_path(&self, path: Option<PathBuf>) {
        if let Ok(mut guard) = self.bundled_cli_path.write() {
            *guard = path;
        }
    }

    #[must_use]
    pub fn bundled_cli_path(&self) -> Option<PathBuf> {
        self.bundled_cli_path.read().ok().and_then(|g| g.clone())
    }

    #[must_use]
    pub fn prefs(&self) -> DesktopPrefs {
        self.prefs.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn save_prefs(&self, next: DesktopPrefs) -> Result<DesktopPrefs, String> {
        next.save()?;
        if let Ok(mut guard) = self.prefs.write() {
            *guard = next.clone();
        }
        Ok(next)
    }

    /// Returns a healthy `DaemonClient`, attaching to or auto-spawning external `telporad`.
    /// Never holds the state mutex across async IPC calls so concurrent Tauri commands don't serialize.
    pub async fn daemon(&self) -> Result<DaemonClient, String> {
        self.mark_daemon_stopped(false);
        let cached = { self.client.lock().await.clone() };
        if let Some(existing) = cached
            && existing.health().await.is_ok()
        {
            return Ok(existing);
        }

        let dir = daemon_dir()?;
        let override_bin = self.bundled_cli_path();
        let fresh = DaemonClient::ensure_running_in(&dir, override_bin.as_deref()).await?;
        *self.client.lock().await = Some(fresh.clone());
        Ok(fresh)
    }

    /// Attempts to connect to an already-running `telporad` without spawning a new process.
    pub async fn try_daemon(&self) -> Result<Option<DaemonClient>, String> {
        let cached = { self.client.lock().await.clone() };
        if let Some(existing) = cached
            && existing.health().await.is_ok()
        {
            return Ok(Some(existing));
        }
        let found = DaemonClient::try_connect().await?;
        *self.client.lock().await = found.clone();
        Ok(found)
    }

    /// Clears the cached daemon handle (used after stop/restart).
    pub async fn clear_cached_daemon(&self) {
        let mut guard = self.client.lock().await;
        *guard = None;
    }

    pub fn open_keychain(&self) -> Result<Keychain, String> {
        Keychain::default_system().map_err(|e| e.to_string())
    }

    pub fn load_profile_store(&self) -> Result<ProfileStore, String> {
        let path = ProfileStore::default_path().map_err(|e| e.to_string())?;
        ProfileStore::load(path).map_err(|e| e.to_string())
    }
}
