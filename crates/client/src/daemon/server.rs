//! Authenticated `telporad` IPC server (`0o600` Unix socket on Unix / `127.0.0.1:0` on Windows)
//! with zero-polling `/v1/events` WebSocket push bus, multi-profile `TunnelManager`, full
//! Inspector/Intercept/Decoder engine, and optional embedded Local Web Inspector HTTP server.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, Path as AxumPath, Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::api_client::{ControlPlaneApi, PresetCatalogFetch};
use crate::daemon::client::DaemonClient;
use crate::daemon::protocol::{
    BreakpointsGlobalStatus, CaptureToggleRequest, CloudUrlResponse, ConfirmMcpPortRequest,
    ConnectionAuthState, DaemonEvent, DaemonHealthResponse, DaemonMetadata, DecoderSaveRequest,
    DecoderTestRequest, DeletePresetQuery, DetectFolderStackRequest, DiffRequest,
    DismissWarningRequest, DismissedWarningsResponse, ExportResponse, HEADER_DAEMON_TOKEN,
    LinkStackFileRequest, ListPresetsQuery, ListTargetsQuery, McpPolicySnapshot,
    McpPortOverrideView, OkResponse, PausedCapturesResponse, ProfileRecord, ProfileSnapshot,
    ProvisionMcpTokenRequest, ResolveAllBreakpointsRequest, ResolveAllBreakpointsResponse,
    ResolveBreakpointRequest, SavePresetRequest, SaveProfileRequest, SaveStackRequest,
    SaveTargetRequest, StackEnvResponse, StartSavedTargetRequest, StopByQueryRequest,
    StopByQueryResponse, SwitchWorkspaceRequest, WorkspacesResponse,
};
use crate::daemon::refresh::{TokenRefreshCoordinator, TokenResolveError};
use crate::daemon::store::DaemonStateStore;
use crate::daemon::{
    append_log_to, daemon_dir, ensure_private_dir, generate_hex_secret, load_or_create_oob_secret,
    write_private_file_atomic,
};
use crate::decoder::{DecoderRegistry, DecoderSummary};
use crate::detect::services::{DiscoveredService, discover_local_services};
use crate::detect::vite::recover_vite_hot_journal;
use crate::discovery::DiscoveryClient;
use crate::inspector::breakpoints::{BreakpointRule, PausedRequest};
use crate::inspector::diff::EntryDiffResult;
use crate::inspector::export::export_entry;
use crate::inspector::mocks::MockRule;
use crate::inspector::{
    CapturedExchange, DEFAULT_INSPECTOR_CAPACITY, EntryFilter, Inspector, InspectorEvent,
    ReplayModifiedPayload, TrafficStats, now_unix_ms,
};
use crate::keychain::{FileFallback, Keychain, TokenSlot};
use crate::mcp::{
    DEFAULT_MCP_TUNNEL_TTL_SECS, HARD_BLOCKED_PORTS, McpPortPolicy, PortAllowlistEntry,
    is_hard_blocked_port,
};
use crate::oauth::default_cloud_url;
use crate::profile::{Profile, ProfileStore};
use crate::stacks::{
    CachedPresetCatalog, PresetScope, SavedStack, StackPresetRecord, detect_project_stack,
    format_stack_env_exports, merge_presets, normalize_preset_slug, probe_stack_targets,
};
use crate::targets::{
    SavedTarget, SavedTargetPolicy, SavedTargetSecrets, TargetKind, TargetSecretUpdates,
    canonical_target_key,
};
use crate::tunnel::config::{ProjectConfig, TunnelPolicyConfig};
use crate::tunnel::manager::{
    ManagedTunnelSnapshot, StartHttpTunnelRequest, StartStackRequest, StartStaticFolderRequest,
    StartTcpTunnelRequest, TunnelManager, TunnelManagerEvent, TunnelManagerPaths, TunnelOrigin,
};

/// Default loopback port for the embedded Local Web Inspector.
pub const DEFAULT_INSPECTOR_PORT: u16 = 4040;

/// Options controlling `telporad` startup (paths are customizable for isolated tests).
pub struct DaemonStartOptions {
    pub daemon_dir: Option<PathBuf>,
    pub profiles_path: Option<PathBuf>,
    pub credentials_path: Option<PathBuf>,
    pub allowlist_path: Option<PathBuf>,
    pub custom_decoders_dir: Option<PathBuf>,
    pub enable_inspector: bool,
    pub inspector_port: u16,
    /// Optional SPA router merged onto the Local Web Inspector HTTP listener (used by `apps/cli`).
    pub inspector_spa_router: Option<Router>,
}

impl Default for DaemonStartOptions {
    fn default() -> Self {
        Self {
            daemon_dir: None,
            profiles_path: None,
            credentials_path: None,
            allowlist_path: None,
            custom_decoders_dir: None,
            enable_inspector: true,
            inspector_port: DEFAULT_INSPECTOR_PORT,
            inspector_spa_router: None,
        }
    }
}

/// Authenticated caller origin derived strictly from the daemon IPC token (never request body).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CallerOrigin(TunnelOrigin);

/// Shared runtime state held by the running `telporad` server.
pub struct DaemonRuntime {
    pub inspector: Inspector,
    pub tunnels: TunnelManager,
    pub store: Arc<DaemonStateStore>,
    pub refresh: Arc<TokenRefreshCoordinator>,
    pub auth_token: String,
    pub mcp_auth_token: String,
    pub inspector_url: Option<String>,
    pub log_path: PathBuf,
    pub meta_path: PathBuf,
    pub profiles_path: PathBuf,
    pub credentials_path: PathBuf,
    pub allowlist_path: PathBuf,
    pub custom_decoders_dir: PathBuf,
    pub oob_secret: Vec<u8>,
    pub events_tx: broadcast::Sender<DaemonEvent>,
    pub shutdown_tx: watch::Sender<bool>,
    started_at_ms: i64,
}

impl DaemonRuntime {
    /// Returns daemon uptime in seconds.
    #[must_use]
    pub fn uptime_secs(&self) -> u64 {
        u64::try_from(now_unix_ms().saturating_sub(self.started_at_ms).max(0) / 1000).unwrap_or(0)
    }

    /// Builds a live health snapshot.
    #[must_use]
    pub fn health(&self) -> DaemonHealthResponse {
        let active_profile = ProfileStore::load(&self.profiles_path)
            .ok()
            .and_then(|s| s.active_name().map(str::to_owned));
        DaemonHealthResponse {
            ok: true,
            pid: std::process::id(),
            version: crate::BUILD_VERSION.to_owned(),
            uptime_secs: self.uptime_secs(),
            active_tunnels: self.tunnels.active_count(),
            total_tunnels: self.tunnels.list().len(),
            inspector_url: self.inspector_url.clone(),
            log_path: self.log_path.display().to_string(),
            active_profile,
        }
    }

    /// Subscribes to the unified [`DaemonEvent`] push bus.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<DaemonEvent> {
        self.events_tx.subscribe()
    }

    fn keychain(&self) -> Keychain {
        Keychain::with_backend(Box::new(FileFallback::new(&self.credentials_path)), true)
    }

    fn build_profile_records(&self, store: &ProfileStore) -> Vec<ProfileRecord> {
        let active_name = store.active_name().map(str::to_owned);
        let kc = self.keychain();
        store
            .list()
            .into_iter()
            .map(|p| {
                let interactive_ok = kc
                    .resolve_token_with_env(p, TokenSlot::Interactive, |_| None)
                    .ok()
                    .flatten()
                    .is_some();
                let mcp_ok = kc
                    .resolve_token_with_env(p, TokenSlot::Mcp, |_| None)
                    .ok()
                    .flatten()
                    .is_some();
                ProfileRecord {
                    name: p.name.clone(),
                    server_url: p.server_url.clone(),
                    edition: p.edition,
                    workspace_id: p.workspace_id.map(|u| u.to_string()),
                    default_region: p.default_region.clone(),
                    token_ref: p.token_ref.clone(),
                    active: active_name.as_deref() == Some(p.name.as_str()),
                    interactive_token_configured: interactive_ok,
                    mcp_token_configured: mcp_ok,
                }
            })
            .collect()
    }
}

/// Handle to a running `telporad` instance.
pub struct DaemonServerHandle {
    pub runtime: Arc<DaemonRuntime>,
    pub metadata: DaemonMetadata,
    lock_file: std::sync::Mutex<Option<std::fs::File>>,
    inspector_task: tokio::sync::Mutex<Option<JoinHandle<()>>>,
    server_task: tokio::sync::Mutex<Option<JoinHandle<()>>>,
    bridge_tasks: std::sync::Mutex<Vec<JoinHandle<()>>>,
}

impl DaemonServerHandle {
    /// Boots `telporad`, recovers Vite journals, hydrates persisted rules/traffic, binds the
    /// authenticated IPC listener, starts the optional Local Web Inspector, and writes `telporad.json`.
    pub async fn start(options: DaemonStartOptions) -> Result<Self, String> {
        let explicit_daemon_dir = options.daemon_dir.is_some();
        let dir = match options.daemon_dir {
            Some(d) => d,
            None => daemon_dir()?,
        };
        ensure_private_dir(&dir)?;

        // Acquire an exclusive advisory lock before probing or mutating socket/metadata files so
        // concurrent `telpora` / Desktop auto-spawns can never race into duplicate instances.
        let lock_path = dir.join("telporad.lock");
        let lock_file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|e| format!("Failed opening daemon lock {}: {e}", lock_path.display()))?;
        match lock_file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                return Err("Another telporad instance is already running.".to_owned());
            }
            Err(fs::TryLockError::Error(e)) => {
                return Err(format!(
                    "Failed locking daemon lock {}: {e}",
                    lock_path.display()
                ));
            }
        }

        let meta_path = dir.join("telporad.json");
        let state_path = dir.join("state.json");
        let vite_journal_path = dir.join("vite-hot-journal.json");
        let log_path = dir.join("logs").join("telporad.log");

        // Recover any Vite `public/hot` files left rewritten by a previous crash.
        let recovered = recover_vite_hot_journal(&vite_journal_path);
        if recovered > 0 {
            append_log_to(
                &log_path,
                "INFO",
                &format!("Recovered {recovered} Vite public/hot file(s) from crash journal"),
            );
        }

        let default_for_dir = |file: &str| dir.join(file);
        let profiles_path = options.profiles_path.unwrap_or_else(|| {
            if explicit_daemon_dir {
                default_for_dir("profiles.toml")
            } else {
                ProfileStore::default_path().unwrap_or_else(|_| default_for_dir("profiles.toml"))
            }
        });
        let credentials_path = options.credentials_path.unwrap_or_else(|| {
            if explicit_daemon_dir {
                default_for_dir("credentials.toml")
            } else {
                FileFallback::default_path().unwrap_or_else(|_| default_for_dir("credentials.toml"))
            }
        });
        let allowlist_path = options.allowlist_path.unwrap_or_else(|| {
            if explicit_daemon_dir {
                default_for_dir("mcp-allowlist.toml")
            } else {
                McpPortPolicy::default_path()
                    .unwrap_or_else(|_| default_for_dir("mcp-allowlist.toml"))
            }
        });
        let custom_decoders_dir = options.custom_decoders_dir.unwrap_or_else(|| {
            if explicit_daemon_dir {
                default_for_dir("decoders")
            } else {
                DecoderRegistry::default_custom_dir()
                    .unwrap_or_else(|_| default_for_dir("decoders"))
            }
        });

        let oob_secret_path = allowlist_path
            .parent()
            .unwrap_or(&dir)
            .join("mcp-oob.secret");
        let oob_secret = load_or_create_oob_secret(&oob_secret_path);

        let mut decoders = DecoderRegistry::with_builtins();
        let _ = decoders.load_toml_dir(&custom_decoders_dir);
        let inspector = Inspector::with_decoders(DEFAULT_INSPECTOR_CAPACITY, decoders);

        let store = Arc::new(DaemonStateStore::load(&state_path)?);
        store.hydrate_inspector(&inspector);

        let refresh = Arc::new(TokenRefreshCoordinator::new());

        let store_for_dismiss = Arc::clone(&store);
        let tunnels = TunnelManager::with_refresh_and_dismiss_checker(
            inspector.clone(),
            TunnelManagerPaths {
                profiles_path: profiles_path.clone(),
                credentials_path: credentials_path.clone(),
                allowlist_path: allowlist_path.clone(),
                oob_secret: oob_secret.clone(),
                vite_journal_path,
            },
            Arc::clone(&refresh),
            Some(Arc::new(move |key: &str| {
                store_for_dismiss.is_warning_dismissed(key)
            })),
        );

        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        let (inspector_url, inspector_task) = if options.enable_inspector {
            let bind_addr = format!("127.0.0.1:{}", options.inspector_port);
            let listener_res = match TcpListener::bind(&bind_addr).await {
                Ok(l) => Ok(l),
                Err(_) => TcpListener::bind("127.0.0.1:0").await,
            };
            match listener_res {
                Ok(listener) => {
                    let addr = listener.local_addr().map_err(|e| e.to_string())?;
                    let mut router = inspector.router(None);
                    if let Some(spa) = options.inspector_spa_router {
                        router = router.merge(spa);
                    }
                    let mut insp_shutdown = shutdown_tx.subscribe();
                    let task = tokio::spawn(async move {
                        let _ = axum::serve(listener, router)
                            .with_graceful_shutdown(async move {
                                while insp_shutdown.changed().await.is_ok() {
                                    if *insp_shutdown.borrow() {
                                        break;
                                    }
                                }
                            })
                            .await;
                    });
                    (Some(format!("http://{addr}")), Some(task))
                }
                Err(err) => {
                    append_log_to(
                        &log_path,
                        "WARN",
                        &format!("Failed starting Local Web Inspector: {err}"),
                    );
                    (None, None)
                }
            }
        } else {
            (None, None)
        };

        let auth_token = generate_hex_secret(32);
        let mcp_auth_token = generate_hex_secret(32);
        let (events_tx, _) = broadcast::channel(512);
        let started_at_ms = now_unix_ms();

        // Startup orphan secret GC: reclaim any `[target_secrets]` entries left behind by a prior crash.
        let startup_kc =
            Keychain::with_backend(Box::new(FileFallback::new(&credentials_path)), true);
        if let Ok(reclaimed) = startup_kc.gc_orphan_target_secrets(&store.all_saved_target_ids())
            && reclaimed > 0
        {
            append_log_to(
                &log_path,
                "INFO",
                &format!("GC reclaimed {reclaimed} orphan target_secrets entries on startup"),
            );
        }

        let runtime = Arc::new(DaemonRuntime {
            inspector: inspector.clone(),
            tunnels: tunnels.clone(),
            store,
            refresh,
            auth_token: auth_token.clone(),
            mcp_auth_token: mcp_auth_token.clone(),
            inspector_url: inspector_url.clone(),
            log_path: log_path.clone(),
            meta_path: meta_path.clone(),
            profiles_path,
            credentials_path,
            allowlist_path,
            custom_decoders_dir,
            oob_secret,
            events_tx: events_tx.clone(),
            shutdown_tx,
            started_at_ms,
        });

        // Bridge TunnelManager and Inspector events into the unified zero-polling DaemonEvent bus.
        let mut bridge_tasks = Vec::new();
        {
            let mut rx = tunnels.subscribe();
            let tx = events_tx.clone();
            let log_p = log_path.clone();
            bridge_tasks.push(tokio::spawn(async move {
                loop {
                    let evt = match rx.recv().await {
                        Ok(evt) => evt,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    };
                    match &evt {
                        TunnelManagerEvent::Disconnected { name, reason, .. } => {
                            append_log_to(
                                &log_p,
                                "WARN",
                                &format!("Tunnel '{name}' disconnected: {reason}"),
                            );
                        }
                        TunnelManagerEvent::Error { name, message, .. } => {
                            append_log_to(
                                &log_p,
                                "ERROR",
                                &format!("Tunnel '{name}' error: {message}"),
                            );
                        }
                        TunnelManagerEvent::Updated { .. } => {}
                        TunnelManagerEvent::ProxyWarning(w) => {
                            append_log_to(
                                &log_p,
                                "WARN",
                                &format!(
                                    "Proxy warning ({}) on {}: {} ({})",
                                    w.framework, w.sample_url, w.fix_snippet, w.file_hint
                                ),
                            );
                        }
                    }
                    let _ = tx.send(DaemonEvent::Tunnel(evt));
                }
            }));
        }
        {
            let mut rx = inspector.subscribe_events();
            let tx = events_tx.clone();
            let store_ref = Arc::clone(&runtime.store);
            let insp_ref = inspector.clone();
            bridge_tasks.push(tokio::spawn(async move {
                loop {
                    let evt = match rx.recv().await {
                        Ok(evt) => evt,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    };
                    if matches!(evt, InspectorEvent::RulesChanged) {
                        let _ = store_ref.persist_rules(&insp_ref);
                        let _ = tx.send(DaemonEvent::RulesChanged);
                    } else {
                        let _ = tx.send(DaemonEvent::Inspector(evt));
                    }
                }
            }));
        }

        let router = build_daemon_router(Arc::clone(&runtime));

        #[cfg(unix)]
        let (metadata, server_task) = {
            use std::os::unix::fs::PermissionsExt;
            let sock = crate::daemon::socket_path_in(&dir);
            if let Some(parent) = sock.parent() {
                ensure_private_dir(parent)?;
            }
            if sock.exists() {
                if DaemonClient::try_connect_in(&dir)
                    .await
                    .ok()
                    .flatten()
                    .is_some()
                {
                    return Err("Another telporad instance is already running.".to_owned());
                }
                let _ = fs::remove_file(&sock);
            }

            let listener = tokio::net::UnixListener::bind(&sock)
                .map_err(|e| format!("Failed binding daemon socket {}: {e}", sock.display()))?;
            fs::set_permissions(&sock, fs::Permissions::from_mode(0o600))
                .map_err(|e| format!("Failed securing daemon socket permissions: {e}"))?;

            let metadata = DaemonMetadata {
                pid: std::process::id(),
                version: crate::BUILD_VERSION.to_owned(),
                started_at_ms,
                socket_path: Some(sock.display().to_string()),
                bind_addr: None,
                inspector_url: inspector_url.clone(),
                auth_token,
                mcp_auth_token,
            };

            let meta_bytes = serde_json::to_vec_pretty(&metadata).map_err(|e| e.to_string())?;
            write_private_file_atomic(&meta_path, &meta_bytes)?;

            let server_task = tokio::spawn(async move {
                let _ = axum::serve(listener, router)
                    .with_graceful_shutdown(async move {
                        while shutdown_rx.changed().await.is_ok() {
                            if *shutdown_rx.borrow() {
                                break;
                            }
                        }
                    })
                    .await;
            });

            (metadata, server_task)
        };

        #[cfg(not(unix))]
        let (metadata, server_task) = {
            if DaemonClient::try_connect_in(&dir)
                .await
                .ok()
                .flatten()
                .is_some()
            {
                return Err("Another telporad instance is already running.".to_owned());
            }
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .map_err(|e| format!("Failed binding local daemon loopback port: {e}"))?;
            let addr = listener.local_addr().map_err(|e| e.to_string())?;

            let metadata = DaemonMetadata {
                pid: std::process::id(),
                version: crate::BUILD_VERSION.to_owned(),
                started_at_ms,
                socket_path: None,
                bind_addr: Some(addr.to_string()),
                inspector_url: inspector_url.clone(),
                auth_token,
                mcp_auth_token,
            };

            let meta_bytes = serde_json::to_vec_pretty(&metadata).map_err(|e| e.to_string())?;
            write_private_file_atomic(&meta_path, &meta_bytes)?;

            let server_task = tokio::spawn(async move {
                let _ = axum::serve(listener, router)
                    .with_graceful_shutdown(async move {
                        while shutdown_rx.changed().await.is_ok() {
                            if *shutdown_rx.borrow() {
                                break;
                            }
                        }
                    })
                    .await;
            });

            (metadata, server_task)
        };

        append_log_to(
            &log_path,
            "INFO",
            &format!(
                "telporad started (pid={}, inspector={})",
                metadata.pid,
                metadata.inspector_url.as_deref().unwrap_or("disabled")
            ),
        );

        Ok(Self {
            runtime,
            metadata,
            lock_file: std::sync::Mutex::new(Some(lock_file)),
            inspector_task: tokio::sync::Mutex::new(inspector_task),
            server_task: tokio::sync::Mutex::new(Some(server_task)),
            bridge_tasks: std::sync::Mutex::new(bridge_tasks),
        })
    }

    /// Blocks until `SIGINT`, `SIGTERM`, Windows console close/logoff/shutdown, or `/v1/shutdown`
    /// is triggered, then shuts down cleanly.
    pub async fn wait_until_shutdown(self) {
        let mut shutdown_rx = self.runtime.shutdown_tx.subscribe();

        tokio::select! {
            () = crate::shutdown_signal() => {}
            () = async {
                while shutdown_rx.changed().await.is_ok() {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
            } => {}
        }

        self.shutdown().await;
    }

    /// Persists full state, releases paused breakpoints, stops all tunnels, and removes socket/metadata.
    pub async fn shutdown(&self) {
        let _ = self.runtime.events_tx.send(DaemonEvent::Shutdown);
        let _ = self.runtime.shutdown_tx.send(true);
        self.runtime.inspector.breakpoints().release_all();
        let _ = self
            .runtime
            .store
            .persist_full_snapshot(&self.runtime.inspector);
        self.runtime.tunnels.stop_all();
        tokio::time::sleep(Duration::from_millis(120)).await;

        let bridges: Vec<JoinHandle<()>> = {
            let mut guard = self.bridge_tasks.lock().expect("bridge tasks lock");
            std::mem::take(&mut *guard)
        };
        for task in bridges {
            task.abort();
        }
        if let Some(task) = self.server_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
        }
        if let Some(task) = self.inspector_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
        }
        cleanup_daemon_files(&self.runtime.meta_path, self.metadata.pid);
        if let Ok(mut guard) = self.lock_file.lock() {
            drop(guard.take());
        }
        append_log_to(&self.runtime.log_path, "INFO", "telporad shut down cleanly");
    }
}

fn cleanup_daemon_files(meta_path: &std::path::Path, expected_pid: u32) {
    if let Ok(raw) = fs::read_to_string(meta_path)
        && let Ok(meta) = serde_json::from_str::<DaemonMetadata>(&raw)
        && meta.pid == expected_pid
    {
        let _ = fs::remove_file(meta_path);
        if let Some(sp) = meta.socket_path {
            let _ = fs::remove_file(sp);
        }
    }
}

fn build_daemon_router(runtime: Arc<DaemonRuntime>) -> Router {
    Router::new()
        .route("/v1/health", get(api_health))
        .route("/v1/shutdown", post(api_shutdown))
        .route("/v1/events", get(api_events_ws))
        // Profiles & Connections (D22)
        .route("/v1/config/cloud-url", get(api_config_cloud_url))
        .route(
            "/v1/connections/workspaces",
            get(api_connections_workspaces),
        )
        .route(
            "/v1/connections/workspace",
            post(api_connections_switch_workspace),
        )
        .route("/v1/auth/mcp/provision", post(api_auth_provision_mcp))
        .route(
            "/v1/profiles",
            get(api_profiles_list).post(api_profiles_save),
        )
        .route("/v1/profiles/active", get(api_profiles_active))
        .route("/v1/profiles/{name}/select", post(api_profiles_select))
        .route("/v1/profiles/{name}/logout", post(api_profiles_logout))
        .route("/v1/profiles/{name}", delete(api_profiles_delete))
        // Tunnels
        .route("/v1/tunnels", get(api_tunnels_list))
        .route("/v1/tunnels/http", post(api_tunnels_start_http))
        .route("/v1/tunnels/tcp", post(api_tunnels_start_tcp))
        .route("/v1/tunnels/static", post(api_tunnels_start_static))
        .route("/v1/tunnels/stack", post(api_tunnels_start_stack))
        .route("/v1/tunnels/{id}", delete(api_tunnels_stop))
        .route("/v1/tunnels/stop-query", post(api_tunnels_stop_query))
        .route("/v1/tunnels/stop-all", post(api_tunnels_stop_all))
        // Inspector
        .route(
            "/v1/inspector/entries",
            get(api_inspector_list).delete(api_inspector_clear),
        )
        .route("/v1/inspector/entries/{id}", get(api_inspector_get))
        .route(
            "/v1/inspector/entries/{id}/replay",
            post(api_inspector_replay),
        )
        .route(
            "/v1/inspector/entries/replay-modified",
            post(api_inspector_replay_modified),
        )
        .route(
            "/v1/inspector/entries/{id}/export",
            get(api_inspector_export),
        )
        .route("/v1/inspector/diff", post(api_inspector_diff))
        .route(
            "/v1/inspector/capture",
            get(api_inspector_paused_captures).post(api_inspector_set_capture_paused),
        )
        .route("/v1/inspector/stats", get(api_inspector_stats))
        // Breakpoints
        .route(
            "/v1/breakpoints",
            get(api_breakpoints_list).post(api_breakpoints_upsert),
        )
        .route(
            "/v1/breakpoints/status",
            get(api_breakpoints_status_get).put(api_breakpoints_status_set),
        )
        .route("/v1/breakpoints/preview", post(api_breakpoints_preview))
        .route(
            "/v1/breakpoints/{id}/reset-hits",
            post(api_breakpoints_reset_hits),
        )
        .route("/v1/breakpoints/{id}", delete(api_breakpoints_delete))
        .route("/v1/breakpoints/paused", get(api_breakpoints_paused))
        .route(
            "/v1/breakpoints/paused/resolve-all",
            post(api_breakpoints_resolve_all),
        )
        .route(
            "/v1/breakpoints/paused/{id}/resolve",
            post(api_breakpoints_resolve),
        )
        // Mocks
        .route("/v1/mocks", get(api_mocks_list).post(api_mocks_upsert))
        .route("/v1/mocks/{id}", delete(api_mocks_delete))
        // Decoders
        .route(
            "/v1/decoders",
            get(api_decoders_list).post(api_decoders_save),
        )
        .route("/v1/decoders/{name}", delete(api_decoders_delete))
        .route("/v1/decoders/test", post(api_decoders_test))
        .route("/v1/decoders/reload", post(api_decoders_reload))
        // Discovery & MCP Policy
        .route("/v1/services/discover", get(api_services_discover))
        // Daemon-Owned Persistent Saved Targets (D28)
        .route("/v1/targets", get(api_targets_list).post(api_targets_save))
        .route("/v1/targets/{id}", delete(api_targets_delete))
        .route("/v1/targets/{id}/start", post(api_targets_start))
        .route("/v1/mcp/policy", get(api_mcp_policy_get))
        .route("/v1/mcp/policy/confirm", post(api_mcp_policy_confirm))
        .route("/v1/mcp/policy/{port}", delete(api_mcp_policy_revoke))
        // Multi-Stack Registry & 3-Tier Preset Library (D20)
        .route("/v1/stacks", get(api_stacks_list).post(api_stacks_save))
        .route("/v1/stacks/detect", post(api_stacks_detect))
        .route("/v1/stacks/link", post(api_stacks_link))
        .route("/v1/stacks/{id}", delete(api_stacks_delete))
        .route("/v1/stacks/{id}/start", post(api_stacks_start))
        .route("/v1/stacks/{id}/stop", post(api_stacks_stop))
        .route("/v1/stacks/{id}/health", get(api_stacks_health))
        .route("/v1/stacks/{id}/env", get(api_stacks_env))
        .route("/v1/presets", get(api_presets_list).post(api_presets_save))
        .route(
            "/v1/presets/{id}",
            patch(api_presets_update).delete(api_presets_delete),
        )
        // Dismissible Proxy Warnings (D32)
        .route("/v1/warnings/dismissed", get(api_warnings_dismissed_list))
        .route(
            "/v1/warnings/dismiss",
            post(api_warnings_dismiss).delete(api_warnings_reset_all),
        )
        .route("/v1/warnings/dismiss/{key}", delete(api_warnings_reset_one))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&runtime),
            verify_daemon_token,
        ))
        .with_state(runtime)
}

async fn api_warnings_dismissed_list(State(rt): State<Arc<DaemonRuntime>>) -> impl IntoResponse {
    Json(DismissedWarningsResponse {
        keys: rt.store.list_dismissed_warnings(),
    })
}

async fn api_warnings_dismiss(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<DismissWarningRequest>,
) -> impl IntoResponse {
    match rt.store.dismiss_warning(&req.key) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn api_warnings_reset_one(
    State(rt): State<Arc<DaemonRuntime>>,
    axum::extract::Path(key): axum::extract::Path<String>,
) -> impl IntoResponse {
    match rt.store.reset_dismissed_warnings(Some(&key)) {
        Ok(removed) => {
            rt.tunnels.clear_emitted_warning(Some(&key));
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "removed": removed })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn api_warnings_reset_all(State(rt): State<Arc<DaemonRuntime>>) -> impl IntoResponse {
    match rt.store.reset_dismissed_warnings(None) {
        Ok(removed) => {
            rt.tunnels.clear_emitted_warning(None);
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "removed": removed })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn verify_daemon_token(
    State(runtime): State<Arc<DaemonRuntime>>,
    mut req: Request,
    next: Next,
) -> Response {
    let provided = req
        .headers()
        .get(HEADER_DAEMON_TOKEN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let is_user: bool = provided
        .as_bytes()
        .ct_eq(runtime.auth_token.as_bytes())
        .into();
    let is_mcp: bool = !is_user
        && !runtime.mcp_auth_token.is_empty()
        && bool::from(provided.as_bytes().ct_eq(runtime.mcp_auth_token.as_bytes()));
    if !is_user && !is_mcp {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "unauthorized daemon IPC token" })),
        )
            .into_response();
    }
    let origin = if is_mcp {
        TunnelOrigin::Mcp
    } else {
        TunnelOrigin::User
    };
    req.extensions_mut().insert(CallerOrigin(origin));
    next.run(req).await
}

async fn api_health(State(rt): State<Arc<DaemonRuntime>>) -> Json<DaemonHealthResponse> {
    Json(rt.health())
}

async fn api_shutdown(State(rt): State<Arc<DaemonRuntime>>) -> Json<OkResponse> {
    cleanup_daemon_files(&rt.meta_path, std::process::id());
    let _ = rt.shutdown_tx.send(true);
    Json(OkResponse { ok: true })
}

async fn api_events_ws(ws: WebSocketUpgrade, State(rt): State<Arc<DaemonRuntime>>) -> Response {
    ws.on_upgrade(move |socket| pump_events_ws(socket, rt))
}

async fn pump_events_ws(mut socket: WebSocket, rt: Arc<DaemonRuntime>) {
    let mut rx = rt.subscribe();
    loop {
        match rx.recv().await {
            Ok(evt) => {
                let is_shutdown = matches!(evt, DaemonEvent::Shutdown);
                if let Ok(text) = serde_json::to_string(&evt)
                    && socket.send(Message::Text(text.into())).await.is_err()
                {
                    break;
                }
                if is_shutdown {
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                tracing::warn!(skipped, "daemon event WS subscriber lagged; continuing");
            }
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
}

async fn api_profiles_list(State(rt): State<Arc<DaemonRuntime>>) -> Response {
    match ProfileStore::load(&rt.profiles_path) {
        Ok(store) => Json(rt.build_profile_records(&store)).into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_config_cloud_url() -> Json<CloudUrlResponse> {
    Json(CloudUrlResponse {
        cloud_url: default_cloud_url(),
    })
}

async fn api_connections_workspaces(State(rt): State<Arc<DaemonRuntime>>) -> Response {
    let store = match ProfileStore::load(&rt.profiles_path) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let profile = match store.resolve(None) {
        Ok(p) => p.clone(),
        Err(e) => return err_json(StatusCode::NOT_FOUND, e.to_string()),
    };
    if profile.edition != telpora_protocol::Edition::Cloud {
        return Json(WorkspacesResponse {
            workspaces: Vec::new(),
            active_workspace_id: None,
        })
        .into_response();
    }
    let kc = rt.keychain();
    let token = match rt
        .refresh
        .resolve_fresh_token(&profile, &kc, TokenSlot::Interactive)
        .await
    {
        Ok(t) => t,
        Err(e) => return err_json(StatusCode::UNAUTHORIZED, e.to_string()),
    };
    let api = ControlPlaneApi::new(&profile.server_url, token).with_workspace(profile.workspace_id);
    match api.list_workspaces().await {
        Ok(workspaces) => Json(WorkspacesResponse {
            workspaces,
            active_workspace_id: profile.workspace_id.map(|u| u.to_string()),
        })
        .into_response(),
        Err(e) => err_json(StatusCode::BAD_GATEWAY, e),
    }
}

async fn api_connections_switch_workspace(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<SwitchWorkspaceRequest>,
) -> Response {
    let ws_uuid = match Uuid::parse_str(req.workspace_id.trim()) {
        Ok(u) => u,
        Err(e) => {
            return err_json(
                StatusCode::BAD_REQUEST,
                format!("invalid workspace_id: {e}"),
            );
        }
    };
    let mut store = match ProfileStore::load(&rt.profiles_path) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let mut profile = match store.resolve(req.profile.as_deref()) {
        Ok(p) => p.clone(),
        Err(e) => return err_json(StatusCode::NOT_FOUND, e.to_string()),
    };
    profile.workspace_id = Some(ws_uuid);
    let name = profile.name.clone();
    if let Err(e) = store.upsert(profile).and_then(|()| store.save()) {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let _ = rt.events_tx.send(DaemonEvent::ProfileChanged {
        active_profile: Some(name),
    });
    Json(OkResponse { ok: true }).into_response()
}

async fn api_auth_provision_mcp(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<ProvisionMcpTokenRequest>,
) -> Response {
    let store = match ProfileStore::load(&rt.profiles_path) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let profile = match store.resolve(req.profile.as_deref()) {
        Ok(p) => p.clone(),
        Err(e) => return err_json(StatusCode::NOT_FOUND, e.to_string()),
    };
    let kc = rt.keychain();
    let token = match rt
        .refresh
        .resolve_fresh_token(&profile, &kc, TokenSlot::Interactive)
        .await
    {
        Ok(t) => t,
        Err(e) => return err_json(StatusCode::UNAUTHORIZED, e.to_string()),
    };

    if profile.edition == telpora_protocol::Edition::Server {
        // Self-hosted single-owner server uses the same `tlp_srv_` credential stored into the isolated MCP slot.
        if let Err(e) = kc.store_token(&profile, TokenSlot::Mcp, &token) {
            return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        let _ = rt.events_tx.send(DaemonEvent::ProfileChanged {
            active_profile: Some(profile.name),
        });
        return Json(OkResponse { ok: true }).into_response();
    }

    let api = ControlPlaneApi::new(&profile.server_url, token).with_workspace(profile.workspace_id);
    let provisioned = match api.provision_mcp_token(req.device_name.as_deref()).await {
        Ok(p) => p,
        Err(e) => return err_json(StatusCode::BAD_GATEWAY, e),
    };
    if let Err(e) = kc.store_token(&profile, TokenSlot::Mcp, &provisioned.token) {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let _ = rt.events_tx.send(DaemonEvent::ProfileChanged {
        active_profile: Some(profile.name),
    });
    Json(OkResponse { ok: true }).into_response()
}

async fn api_profiles_active(State(rt): State<Arc<DaemonRuntime>>) -> Response {
    let store = match ProfileStore::load(&rt.profiles_path) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let profile = match store.resolve(None) {
        Ok(p) => p.clone(),
        Err(e) => return err_json(StatusCode::NOT_FOUND, e.to_string()),
    };
    let records = rt.build_profile_records(&store);
    let record = records
        .into_iter()
        .find(|r| r.name == profile.name)
        .unwrap_or(ProfileRecord {
            name: profile.name.clone(),
            server_url: profile.server_url.clone(),
            edition: profile.edition,
            workspace_id: profile.workspace_id.map(|u| u.to_string()),
            default_region: profile.default_region.clone(),
            token_ref: profile.token_ref.clone(),
            active: true,
            interactive_token_configured: false,
            mcp_token_configured: false,
        });
    let mcp_configured = record.mcp_token_configured;

    let Ok(disco) = DiscoveryClient::new() else {
        return err_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed initializing discovery HTTP client".into(),
        );
    };

    let kc = rt.keychain();
    let token_res = rt
        .refresh
        .resolve_fresh_token(&profile, &kc, TokenSlot::Interactive)
        .await;

    let token = match token_res {
        Ok(t) => t,
        Err(TokenResolveError::Missing) => {
            let caps = disco.capabilities(&profile.server_url).await.ok();
            let reachable = caps.is_some();
            return Json(ProfileSnapshot {
                profile: record,
                auth_state: ConnectionAuthState::Unauthenticated,
                capabilities: caps,
                whoami: None,
                workspaces: Vec::new(),
                active_workspace: None,
                mcp_configured,
                reachable,
                error: None,
            })
            .into_response();
        }
        Err(TokenResolveError::ReauthRequired(reason)) => {
            let caps = disco.capabilities(&profile.server_url).await.ok();
            let reachable = caps.is_some();
            return Json(ProfileSnapshot {
                profile: record,
                auth_state: ConnectionAuthState::NeedsReauth,
                capabilities: caps,
                whoami: None,
                workspaces: Vec::new(),
                active_workspace: None,
                mcp_configured,
                reachable,
                error: Some(reason),
            })
            .into_response();
        }
        Err(TokenResolveError::Network(reason)) | Err(TokenResolveError::Other(reason)) => {
            return Json(ProfileSnapshot {
                profile: record,
                auth_state: ConnectionAuthState::Offline,
                capabilities: None,
                whoami: None,
                workspaces: Vec::new(),
                active_workspace: None,
                mcp_configured,
                reachable: false,
                error: Some(reason),
            })
            .into_response();
        }
    };

    match disco.capabilities(&profile.server_url).await {
        Ok(caps) => match disco.whoami(&profile, &token).await {
            Ok(whoami) => {
                rt.refresh.clear_reauth(&profile.name);
                let workspaces = if profile.edition == telpora_protocol::Edition::Cloud {
                    ControlPlaneApi::new(&profile.server_url, &token)
                        .with_workspace(profile.workspace_id)
                        .list_workspaces()
                        .await
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let target_ws_id = profile
                    .workspace_id
                    .map(|u| u.to_string())
                    .or_else(|| whoami.workspace_id.map(|u| u.to_string()));
                let active_workspace = target_ws_id
                    .as_deref()
                    .and_then(|id| workspaces.iter().find(|w| w.id == id).cloned())
                    .or_else(|| workspaces.first().cloned());

                Json(ProfileSnapshot {
                    profile: record,
                    auth_state: ConnectionAuthState::Authenticated,
                    capabilities: Some(caps),
                    whoami: Some(whoami),
                    workspaces,
                    active_workspace,
                    mcp_configured,
                    reachable: true,
                    error: None,
                })
                .into_response()
            }
            Err(crate::Error::ServerResponse { status: 401, .. }) => {
                let reason = "Session expired or revoked — please sign in again.".to_owned();
                rt.refresh
                    .mark_reauth_required(&profile.name, reason.clone());
                Json(ProfileSnapshot {
                    profile: record,
                    auth_state: ConnectionAuthState::NeedsReauth,
                    capabilities: Some(caps),
                    whoami: None,
                    workspaces: Vec::new(),
                    active_workspace: None,
                    mcp_configured,
                    reachable: true,
                    error: Some(reason),
                })
                .into_response()
            }
            Err(e) => Json(ProfileSnapshot {
                profile: record,
                auth_state: ConnectionAuthState::Offline,
                capabilities: Some(caps),
                whoami: None,
                workspaces: Vec::new(),
                active_workspace: None,
                mcp_configured,
                reachable: true,
                error: Some(e.to_string()),
            })
            .into_response(),
        },
        Err(e) => Json(ProfileSnapshot {
            profile: record,
            auth_state: ConnectionAuthState::Offline,
            capabilities: None,
            whoami: None,
            workspaces: Vec::new(),
            active_workspace: None,
            mcp_configured,
            reachable: false,
            error: Some(e.to_string()),
        })
        .into_response(),
    }
}

async fn api_profiles_save(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<SaveProfileRequest>,
) -> Response {
    let workspace_id = match req
        .workspace_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => match Uuid::parse_str(raw) {
            Ok(id) => Some(id),
            Err(_) => {
                return err_json(
                    StatusCode::BAD_REQUEST,
                    format!("workspace_id '{raw}' must be a valid UUID"),
                );
            }
        },
        None => None,
    };

    let profile = match Profile::new(
        req.name.trim().to_ascii_lowercase(),
        &req.server_url,
        req.edition,
        workspace_id,
        req.default_region,
    ) {
        Ok(p) => p,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, e.to_string()),
    };

    let mut store = match ProfileStore::load(&rt.profiles_path) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    if let Err(e) = store.upsert(profile.clone()) {
        return err_json(StatusCode::BAD_REQUEST, e.to_string());
    }
    if let Err(e) = store.save() {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let active = store.active_name().map(str::to_owned);
    let _ = rt.events_tx.send(DaemonEvent::ProfileChanged {
        active_profile: active,
    });
    let records = rt.build_profile_records(&store);
    match records.into_iter().find(|r| r.name == profile.name) {
        Some(rec) => Json(rec).into_response(),
        None => err_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            "profile missing after save".into(),
        ),
    }
}

async fn api_profiles_select(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let mut store = match ProfileStore::load(&rt.profiles_path) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    if let Err(e) = store.set_active(&name) {
        return err_json(StatusCode::NOT_FOUND, e.to_string());
    }
    if let Err(e) = store.save() {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let _ = rt.events_tx.send(DaemonEvent::ProfileChanged {
        active_profile: Some(name),
    });
    api_profiles_active(State(rt)).await
}

async fn api_profiles_logout(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let profile = {
        let store = match ProfileStore::load(&rt.profiles_path) {
            Ok(s) => s,
            Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };
        let Some(profile) = store.get(&name).cloned() else {
            return err_json(StatusCode::NOT_FOUND, format!("profile '{name}' not found"));
        };
        profile
    };

    // 1. Stop any active tunnels belonging to this connection.
    rt.tunnels.stop_by_profile(&profile.name);

    // 2. Best-effort RFC 7009 revocation on the server for interactive & MCP tokens
    // without holding a stale ProfileStore snapshot across network awaits.
    let kc = rt.keychain();
    if let Ok(Some(bundle)) = kc.resolve_bundle(&profile, &profile.server_url) {
        let revoke_target = bundle
            .refresh_token
            .as_deref()
            .unwrap_or(&bundle.access_token);
        crate::oauth::revoke_oauth_token(&profile.server_url, revoke_target).await;
    }
    if let Ok(Some(mcp_tok)) = kc.resolve_token(&profile, TokenSlot::Mcp, &profile.server_url) {
        crate::oauth::revoke_oauth_token(&profile.server_url, &mcp_tok).await;
    }

    // 3. Reload fresh ProfileStore, clear local credentials, refresh state, and profile entry.
    rt.refresh.clear_reauth(&profile.name);
    let _ = kc.delete_token(&profile, TokenSlot::Interactive);
    let _ = kc.delete_token(&profile, TokenSlot::Mcp);
    let mut store = match ProfileStore::load(&rt.profiles_path) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    store.remove(&profile.name);
    if let Err(e) = store.save() {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }

    let _ = rt.events_tx.send(DaemonEvent::ProfileChanged {
        active_profile: store.active_name().map(str::to_owned),
    });
    Json(OkResponse { ok: true }).into_response()
}

async fn api_profiles_delete(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let mut store = match ProfileStore::load(&rt.profiles_path) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    if store.list().len() <= 1 {
        return err_json(
            StatusCode::BAD_REQUEST,
            "cannot delete the last remaining profile".into(),
        );
    }
    let Some(removed) = store.remove(&name) else {
        return err_json(StatusCode::NOT_FOUND, format!("profile '{name}' not found"));
    };
    rt.tunnels.stop_by_profile(&removed.name);
    rt.refresh.clear_reauth(&removed.name);
    let kc = rt.keychain();
    let _ = kc.delete_token(&removed, TokenSlot::Interactive);
    let _ = kc.delete_token(&removed, TokenSlot::Mcp);
    if let Err(e) = store.save() {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let _ = rt.events_tx.send(DaemonEvent::ProfileChanged {
        active_profile: store.active_name().map(str::to_owned),
    });
    Json(OkResponse { ok: true }).into_response()
}

async fn api_tunnels_list(
    State(rt): State<Arc<DaemonRuntime>>,
) -> Json<Vec<ManagedTunnelSnapshot>> {
    Json(rt.tunnels.list())
}

fn resolve_server_scope(
    rt: &DaemonRuntime,
    requested_profile: Option<&str>,
) -> Result<(String, Option<String>), String> {
    let store = ProfileStore::load(&rt.profiles_path).map_err(|e| e.to_string())?;
    let profile = match requested_profile.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => store
            .get(name)
            .ok_or_else(|| format!("profile '{name}' not found"))?,
        None => store
            .active()
            .ok_or_else(|| "no active profile configured".to_owned())?,
    };
    Ok((
        profile.name.clone(),
        profile.workspace_id.map(|id| id.to_string()),
    ))
}

fn merge_policy_with_saved(
    req_policy: &mut TunnelPolicyConfig,
    saved_policy: &SavedTargetPolicy,
    saved_secrets: &SavedTargetSecrets,
) {
    if req_policy.allow_cidrs.is_empty() {
        req_policy.allow_cidrs = saved_policy.allow_cidrs.clone();
    }
    if req_policy.deny_cidrs.is_empty() {
        req_policy.deny_cidrs = saved_policy.deny_cidrs.clone();
    }
    if req_policy.allow_presets.is_empty() {
        req_policy.allow_presets = saved_policy.allow_presets.clone();
    }
    if req_policy.email_auth.is_empty() {
        req_policy.email_auth = saved_policy.email_auth.clone();
    }
    if req_policy.rate_limit_rpm.is_none() {
        req_policy.rate_limit_rpm = saved_policy.rate_limit_rpm;
    }
    if req_policy.max_payload_bytes.is_none() {
        req_policy.max_payload_bytes = saved_policy.max_payload_bytes;
    }
    if req_policy.basic_auth.is_none() {
        req_policy.basic_auth = saved_secrets.basic_auth.clone();
    }
    if req_policy.bearer_token.is_none() {
        req_policy.bearer_token = saved_secrets.bearer_token.clone();
    }
    if req_policy.verify_webhook.is_none() {
        req_policy.verify_webhook = saved_secrets.verify_webhook.clone();
    }
}

fn normalize_opt_str(val: Option<String>) -> Option<String> {
    val.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

async fn api_tunnels_start_http(
    State(rt): State<Arc<DaemonRuntime>>,
    Extension(caller): Extension<CallerOrigin>,
    Json(mut req): Json<StartHttpTunnelRequest>,
) -> Response {
    // Derive effective origin strictly from authenticated token; MCP can NEVER spoof User or touch SavedTargets.
    let effective_origin = if caller.0 == TunnelOrigin::Mcp {
        TunnelOrigin::Mcp
    } else {
        req.origin
    };
    req.origin = effective_origin;
    if effective_origin == TunnelOrigin::Mcp {
        req.apply_saved = false;
        req.save_target = false;
        req.saved_target_id = None;
        req.secret_updates = TargetSecretUpdates::default();
    }

    let mut active_scope: Option<(String, Option<String>)> = None;
    let mut resolved_saved_id: Option<String> = None;

    if effective_origin == TunnelOrigin::User && (req.apply_saved || req.save_target) {
        let Ok((prof_name, ws_id)) = resolve_server_scope(&rt, req.profile.as_deref()) else {
            // Fall through to TunnelManager::start_http so standard "no active profile" error surfaces.
            return match rt.tunnels.start_http(req).await {
                Ok(snap) => Json(snap).into_response(),
                Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
            };
        };
        active_scope = Some((prof_name.clone(), ws_id.clone()));

        let target_key = match canonical_target_key(TargetKind::Http, &req.target) {
            Ok(k) => k,
            Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
        };
        let kc = rt.keychain();

        if req.apply_saved
            && let Some(saved) =
                rt.store
                    .find_saved_target_by_key(&prof_name, ws_id.as_deref(), &target_key)
        {
            let secrets = match kc.get_target_secrets(&saved.id) {
                Ok(s) => s,
                Err(e) => {
                    return err_json(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed loading saved target secrets: {e}"),
                    );
                }
            };
            if req.name.is_none() {
                req.name = saved.name.clone();
            }
            if req.subdomain.is_none() && req.domain.is_none() {
                req.subdomain = saved.subdomain.clone();
                req.domain = saved.domain.clone();
            }
            if req.region.is_none() {
                req.region = saved.region.clone();
            }
            if req.host_header.is_none() {
                req.host_header = saved.host_header.clone();
            }
            if req.routes.is_empty() {
                req.routes = saved.routes.clone();
            }
            if req.request_headers.is_empty() {
                req.request_headers = saved.request_headers.clone();
            }
            if req.response_headers.is_empty() {
                req.response_headers = saved.response_headers.clone();
            }
            req.prevent_cors = req
                .override_prevent_cors
                .unwrap_or(req.prevent_cors || saved.prevent_cors);
            req.no_vite = req.no_vite || saved.no_vite;
            req.no_inbox_replay = req.no_inbox_replay || saved.no_inbox_replay;
            merge_policy_with_saved(&mut req.policy, &saved.policy, &secrets);
            resolved_saved_id = Some(saved.id);
        } else if let Some(ov) = req.override_prevent_cors {
            req.prevent_cors = ov;
        }

        if req.save_target {
            let candidate = SavedTarget {
                id: req
                    .saved_target_id
                    .clone()
                    .or_else(|| resolved_saved_id.clone())
                    .unwrap_or_else(|| format!("tgt_{}", Uuid::new_v4().simple())),
                profile: prof_name.clone(),
                workspace_id: ws_id.clone(),
                kind: TargetKind::Http,
                target_key,
                target: req.target.trim().to_owned(),
                source: normalize_opt_str(req.source.clone()),
                name: normalize_opt_str(req.name.clone()),
                subdomain: normalize_opt_str(req.subdomain.clone()),
                domain: normalize_opt_str(req.domain.clone()),
                region: normalize_opt_str(req.region.clone()),
                remote_port: None,
                host_header: normalize_opt_str(req.host_header.clone()),
                routes: req.routes.clone(),
                request_headers: req.request_headers.clone(),
                response_headers: req.response_headers.clone(),
                prevent_cors: req.prevent_cors,
                no_vite: req.no_vite,
                no_inbox_replay: req.no_inbox_replay,
                spa: false,
                dir_listing: false,
                policy: SavedTargetPolicy::from_policy_config(&req.policy),
                secrets: Default::default(),
                updated_at_ms: now_unix_ms(),
                last_used_at_ms: None,
            };
            match rt
                .store
                .save_target_with_secrets(candidate, &req.secret_updates, &kc)
            {
                Ok((saved, hydrated_secrets)) => {
                    resolved_saved_id = Some(saved.id);
                    // Hydrate Keep secrets onto req.policy before starting the tunnel.
                    if req.policy.basic_auth.is_none() {
                        req.policy.basic_auth = hydrated_secrets.basic_auth;
                    }
                    if req.policy.bearer_token.is_none() {
                        req.policy.bearer_token = hydrated_secrets.bearer_token;
                    }
                    if req.policy.verify_webhook.is_none() {
                        req.policy.verify_webhook = hydrated_secrets.verify_webhook;
                    }
                    let _ = rt.events_tx.send(DaemonEvent::TargetsChanged);
                }
                Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
            }
        }
    } else if let Some(ov) = req.override_prevent_cors {
        req.prevent_cors = ov;
    }

    req.saved_target_id = resolved_saved_id.clone();

    match rt.tunnels.start_http(req).await {
        Ok(snap) => {
            if let (Some(id), Some((prof_name, ws_id))) = (resolved_saved_id, active_scope) {
                let _ = rt.store.touch_saved_target_used(
                    &id,
                    &prof_name,
                    ws_id.as_deref(),
                    now_unix_ms(),
                );
                let _ = rt.events_tx.send(DaemonEvent::TargetsChanged);
            }
            Json(snap).into_response()
        }
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_tunnels_start_tcp(
    State(rt): State<Arc<DaemonRuntime>>,
    Extension(caller): Extension<CallerOrigin>,
    Json(mut req): Json<StartTcpTunnelRequest>,
) -> Response {
    let effective_origin = if caller.0 == TunnelOrigin::Mcp {
        TunnelOrigin::Mcp
    } else {
        req.origin
    };
    req.origin = effective_origin;
    if effective_origin == TunnelOrigin::Mcp {
        req.apply_saved = false;
        req.save_target = false;
        req.saved_target_id = None;
    }

    let mut active_scope: Option<(String, Option<String>)> = None;
    let mut resolved_saved_id: Option<String> = None;

    if effective_origin == TunnelOrigin::User && (req.apply_saved || req.save_target) {
        let Ok((prof_name, ws_id)) = resolve_server_scope(&rt, req.profile.as_deref()) else {
            return match rt.tunnels.start_tcp(req).await {
                Ok(snap) => Json(snap).into_response(),
                Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
            };
        };
        active_scope = Some((prof_name.clone(), ws_id.clone()));

        let target_key = match canonical_target_key(TargetKind::Tcp, &req.target) {
            Ok(k) => k,
            Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
        };
        let kc = rt.keychain();

        if req.apply_saved
            && let Some(saved) =
                rt.store
                    .find_saved_target_by_key(&prof_name, ws_id.as_deref(), &target_key)
        {
            if req.name.is_none() {
                req.name = saved.name.clone();
            }
            if req.remote_port.is_none() {
                req.remote_port = saved.remote_port;
            }
            if req.region.is_none() {
                req.region = saved.region.clone();
            }
            if req.allow_cidrs.is_empty() {
                req.allow_cidrs = saved.policy.allow_cidrs.clone();
            }
            if req.deny_cidrs.is_empty() {
                req.deny_cidrs = saved.policy.deny_cidrs.clone();
            }
            resolved_saved_id = Some(saved.id);
        }

        if req.save_target {
            let candidate = SavedTarget {
                id: req
                    .saved_target_id
                    .clone()
                    .or_else(|| resolved_saved_id.clone())
                    .unwrap_or_else(|| format!("tgt_{}", Uuid::new_v4().simple())),
                profile: prof_name.clone(),
                workspace_id: ws_id.clone(),
                kind: TargetKind::Tcp,
                target_key,
                target: req.target.trim().to_owned(),
                source: Some("tcp".to_owned()),
                name: normalize_opt_str(req.name.clone()),
                subdomain: None,
                domain: None,
                region: normalize_opt_str(req.region.clone()),
                remote_port: req.remote_port,
                host_header: None,
                routes: Vec::new(),
                request_headers: Vec::new(),
                response_headers: Vec::new(),
                prevent_cors: false,
                no_vite: false,
                no_inbox_replay: false,
                spa: false,
                dir_listing: false,
                policy: SavedTargetPolicy {
                    allow_cidrs: req.allow_cidrs.clone(),
                    deny_cidrs: req.deny_cidrs.clone(),
                    ..Default::default()
                },
                secrets: Default::default(),
                updated_at_ms: now_unix_ms(),
                last_used_at_ms: None,
            };
            match rt
                .store
                .save_target_with_secrets(candidate, &TargetSecretUpdates::default(), &kc)
            {
                Ok((saved, _)) => {
                    resolved_saved_id = Some(saved.id);
                    let _ = rt.events_tx.send(DaemonEvent::TargetsChanged);
                }
                Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
            }
        }
    }

    req.saved_target_id = resolved_saved_id.clone();

    match rt.tunnels.start_tcp(req).await {
        Ok(snap) => {
            if let (Some(id), Some((prof_name, ws_id))) = (resolved_saved_id, active_scope) {
                let _ = rt.store.touch_saved_target_used(
                    &id,
                    &prof_name,
                    ws_id.as_deref(),
                    now_unix_ms(),
                );
                let _ = rt.events_tx.send(DaemonEvent::TargetsChanged);
            }
            Json(snap).into_response()
        }
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_tunnels_start_static(
    State(rt): State<Arc<DaemonRuntime>>,
    Extension(caller): Extension<CallerOrigin>,
    Json(mut req): Json<StartStaticFolderRequest>,
) -> Response {
    let effective_origin = if caller.0 == TunnelOrigin::Mcp {
        TunnelOrigin::Mcp
    } else {
        req.origin
    };
    req.origin = effective_origin;
    if effective_origin == TunnelOrigin::Mcp {
        req.apply_saved = false;
        req.save_target = false;
        req.saved_target_id = None;
        req.secret_updates = TargetSecretUpdates::default();
    }

    let mut active_scope: Option<(String, Option<String>)> = None;
    let mut resolved_saved_id: Option<String> = None;

    if effective_origin == TunnelOrigin::User && (req.apply_saved || req.save_target) {
        let Ok((prof_name, ws_id)) = resolve_server_scope(&rt, req.profile.as_deref()) else {
            return match rt.tunnels.start_static_folder(req).await {
                Ok(snap) => Json(snap).into_response(),
                Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
            };
        };
        active_scope = Some((prof_name.clone(), ws_id.clone()));

        let target_key = match canonical_target_key(TargetKind::Static, &req.folder_path) {
            Ok(k) => k,
            Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
        };
        let kc = rt.keychain();

        if req.apply_saved
            && let Some(saved) =
                rt.store
                    .find_saved_target_by_key(&prof_name, ws_id.as_deref(), &target_key)
        {
            let secrets = match kc.get_target_secrets(&saved.id) {
                Ok(s) => s,
                Err(e) => {
                    return err_json(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed loading saved target secrets: {e}"),
                    );
                }
            };
            if req.name.is_none() {
                req.name = saved.name.clone();
            }
            if req.subdomain.is_none() && req.domain.is_none() {
                req.subdomain = saved.subdomain.clone();
                req.domain = saved.domain.clone();
            }
            if req.region.is_none() {
                req.region = saved.region.clone();
            }
            req.spa = req.override_spa.unwrap_or(req.spa || saved.spa);
            req.dir_listing = req
                .override_dir_listing
                .unwrap_or(req.dir_listing || saved.dir_listing);
            req.prevent_cors = req
                .override_prevent_cors
                .unwrap_or(req.prevent_cors || saved.prevent_cors);
            merge_policy_with_saved(&mut req.policy, &saved.policy, &secrets);
            resolved_saved_id = Some(saved.id);
        } else {
            if let Some(ov) = req.override_spa {
                req.spa = ov;
            }
            if let Some(ov) = req.override_dir_listing {
                req.dir_listing = ov;
            }
            if let Some(ov) = req.override_prevent_cors {
                req.prevent_cors = ov;
            }
        }

        if req.save_target {
            let abs_folder = crate::clean_canonical(PathBuf::from(req.folder_path.trim()));
            let candidate = SavedTarget {
                id: req
                    .saved_target_id
                    .clone()
                    .or_else(|| resolved_saved_id.clone())
                    .unwrap_or_else(|| format!("tgt_{}", Uuid::new_v4().simple())),
                profile: prof_name.clone(),
                workspace_id: ws_id.clone(),
                kind: TargetKind::Static,
                target_key,
                target: abs_folder.display().to_string(),
                source: Some("static".to_owned()),
                name: normalize_opt_str(req.name.clone()).or_else(|| {
                    abs_folder
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_owned)
                }),
                subdomain: normalize_opt_str(req.subdomain.clone()),
                domain: normalize_opt_str(req.domain.clone()),
                region: normalize_opt_str(req.region.clone()),
                remote_port: None,
                host_header: None,
                routes: Vec::new(),
                request_headers: Vec::new(),
                response_headers: Vec::new(),
                prevent_cors: req.prevent_cors,
                no_vite: false,
                no_inbox_replay: false,
                spa: req.spa,
                dir_listing: req.dir_listing,
                policy: SavedTargetPolicy::from_policy_config(&req.policy),
                secrets: Default::default(),
                updated_at_ms: now_unix_ms(),
                last_used_at_ms: None,
            };
            match rt
                .store
                .save_target_with_secrets(candidate, &req.secret_updates, &kc)
            {
                Ok((saved, hydrated_secrets)) => {
                    resolved_saved_id = Some(saved.id);
                    if req.policy.basic_auth.is_none() {
                        req.policy.basic_auth = hydrated_secrets.basic_auth;
                    }
                    if req.policy.bearer_token.is_none() {
                        req.policy.bearer_token = hydrated_secrets.bearer_token;
                    }
                    if req.policy.verify_webhook.is_none() {
                        req.policy.verify_webhook = hydrated_secrets.verify_webhook;
                    }
                    let _ = rt.events_tx.send(DaemonEvent::TargetsChanged);
                }
                Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
            }
        }
    } else {
        if let Some(ov) = req.override_spa {
            req.spa = ov;
        }
        if let Some(ov) = req.override_dir_listing {
            req.dir_listing = ov;
        }
        if let Some(ov) = req.override_prevent_cors {
            req.prevent_cors = ov;
        }
    }

    req.saved_target_id = resolved_saved_id.clone();

    match rt.tunnels.start_static_folder(req).await {
        Ok(snap) => {
            if let (Some(id), Some((prof_name, ws_id))) = (resolved_saved_id, active_scope) {
                let _ = rt.store.touch_saved_target_used(
                    &id,
                    &prof_name,
                    ws_id.as_deref(),
                    now_unix_ms(),
                );
                let _ = rt.events_tx.send(DaemonEvent::TargetsChanged);
            }
            Json(snap).into_response()
        }
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_tunnels_start_stack(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(mut req): Json<StartStackRequest>,
) -> Response {
    // Auto-register file-backed CLI `telpora up` stacks into SavedStack registry so Desktop
    // sees them live immediately (D20).
    if req.stack_id.is_none()
        && let Some(ref fp) = req.file_path
        && let Ok(raw_toml) = req.config.to_toml_string()
    {
        let stack_name = if req.name.trim().is_empty() {
            req.config
                .name
                .clone()
                .unwrap_or_else(|| "stack".to_owned())
        } else {
            req.name.clone()
        };
        let candidate = SavedStack {
            id: format!("stkreg_{}", Uuid::new_v4().simple()),
            name: stack_name,
            description: format!("Linked to {fp}"),
            toml: raw_toml,
            file_path: Some(fp.clone()),
            profile: req.profile.clone().or_else(|| req.config.profile.clone()),
            preset_slug: None,
            updated_at_ms: now_unix_ms(),
        };
        if let Ok(saved) = rt.store.upsert_saved_stack(candidate) {
            req.stack_id = Some(saved.id);
            let _ = rt.events_tx.send(DaemonEvent::StacksChanged);
        }
    }

    match rt.tunnels.start_stack(req).await {
        Ok(snap) => Json(snap).into_response(),
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_tunnels_stop(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
) -> Json<OkResponse> {
    Json(OkResponse {
        ok: rt.tunnels.stop(&id),
    })
}

async fn api_tunnels_stop_query(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<StopByQueryRequest>,
) -> Json<StopByQueryResponse> {
    let tunnel = rt.tunnels.stop_by_query(&req.query);
    Json(StopByQueryResponse {
        stopped: tunnel.is_some(),
        tunnel,
    })
}

async fn api_tunnels_stop_all(State(rt): State<Arc<DaemonRuntime>>) -> Json<OkResponse> {
    rt.tunnels.stop_all();
    Json(OkResponse { ok: true })
}

#[derive(Debug, Default, serde::Deserialize)]
struct ClearQuery {
    #[serde(default)]
    tunnel: Option<String>,
}

async fn api_inspector_list(
    State(rt): State<Arc<DaemonRuntime>>,
    Query(filter): Query<EntryFilter>,
) -> Json<Vec<CapturedExchange>> {
    Json(rt.inspector.list_filtered(&filter))
}

async fn api_inspector_clear(
    State(rt): State<Arc<DaemonRuntime>>,
    Query(q): Query<ClearQuery>,
) -> Json<OkResponse> {
    if let Some(scope) = q.tunnel.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        rt.inspector.clear_tunnel(scope);
    } else {
        rt.inspector.clear();
    }
    Json(OkResponse { ok: true })
}

async fn api_inspector_get(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<Uuid>,
) -> Response {
    match rt.inspector.get(id) {
        Some(entry) => Json(entry).into_response(),
        None => err_json(StatusCode::NOT_FOUND, "entry not found".into()),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct ReplayBody {
    #[serde(default)]
    target: Option<String>,
}

async fn api_inspector_replay(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<Uuid>,
    body: Option<Json<ReplayBody>>,
) -> Response {
    let explicit_target = body.and_then(|Json(b)| b.target);
    let target = explicit_target.or_else(|| {
        let entry = rt.inspector.get(id)?;
        rt.tunnels
            .list()
            .into_iter()
            .find(|t| t.scope_key == entry.effective_scope())
            .map(|t| t.local_target)
    });
    let Some(target) = target else {
        return err_json(
            StatusCode::BAD_REQUEST,
            "missing replay target and no matching active tunnel found".into(),
        );
    };
    match rt.inspector.replay(id, &target).await {
        Ok(entry) => Json(entry).into_response(),
        Err(e) => err_json(StatusCode::BAD_GATEWAY, e.to_string()),
    }
}

async fn api_inspector_replay_modified(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(payload): Json<ReplayModifiedPayload>,
) -> Response {
    match rt.inspector.replay_modified(payload).await {
        Ok(entry) => Json(entry).into_response(),
        Err(e) => err_json(StatusCode::BAD_GATEWAY, e.to_string()),
    }
}

#[derive(Debug, serde::Deserialize)]
struct ExportQuery {
    #[serde(default = "default_curl")]
    format: String,
}

fn default_curl() -> String {
    "curl".to_owned()
}

async fn api_inspector_export(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<Uuid>,
    Query(q): Query<ExportQuery>,
) -> Response {
    let Some(entry) = rt.inspector.get(id) else {
        return err_json(StatusCode::NOT_FOUND, "entry not found".into());
    };
    match export_entry(&entry, &q.format) {
        Ok((content_type, body)) => Json(ExportResponse {
            content_type: content_type.to_owned(),
            body,
        })
        .into_response(),
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_inspector_diff(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<DiffRequest>,
) -> Response {
    match rt.inspector.diff(req.left_id, req.right_id) {
        Ok(diff) => Json::<EntryDiffResult>(diff).into_response(),
        Err(e) => err_json(StatusCode::NOT_FOUND, e.to_string()),
    }
}

async fn api_inspector_paused_captures(
    State(rt): State<Arc<DaemonRuntime>>,
) -> Json<PausedCapturesResponse> {
    Json(PausedCapturesResponse {
        paused_scopes: rt.inspector.list_paused_capture_scopes(),
    })
}

async fn api_inspector_set_capture_paused(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<CaptureToggleRequest>,
) -> Json<PausedCapturesResponse> {
    let paused_scopes = rt.inspector.set_capture_paused(&req.scope_key, req.paused);
    Json(PausedCapturesResponse { paused_scopes })
}

async fn api_inspector_stats(State(rt): State<Arc<DaemonRuntime>>) -> Json<TrafficStats> {
    Json(rt.inspector.stats())
}

async fn api_breakpoints_list(State(rt): State<Arc<DaemonRuntime>>) -> Json<Vec<BreakpointRule>> {
    Json(rt.inspector.breakpoints().list_rules())
}

async fn api_breakpoints_upsert(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(rule): Json<BreakpointRule>,
) -> Response {
    match rt.inspector.breakpoints().upsert_rule_validated(rule) {
        Ok(saved) => {
            let _ = rt.store.persist_rules(&rt.inspector);
            let _ = rt.events_tx.send(DaemonEvent::RulesChanged);
            Json(saved).into_response()
        }
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_breakpoints_status_get(
    State(rt): State<Arc<DaemonRuntime>>,
) -> Json<BreakpointsGlobalStatus> {
    Json(BreakpointsGlobalStatus {
        enabled: rt.inspector.breakpoints().is_global_enabled(),
    })
}

async fn api_breakpoints_status_set(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<BreakpointsGlobalStatus>,
) -> Json<BreakpointsGlobalStatus> {
    rt.inspector.breakpoints().set_global_enabled(req.enabled);
    let _ = rt.store.persist_rules(&rt.inspector);
    let _ = rt.events_tx.send(DaemonEvent::RulesChanged);
    Json(BreakpointsGlobalStatus {
        enabled: req.enabled,
    })
}

async fn api_breakpoints_preview(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(rule): Json<BreakpointRule>,
) -> Response {
    let entries = rt.inspector.list();
    match rt.inspector.breakpoints().preview_matches(&rule, &entries) {
        Ok(preview) => Json(preview).into_response(),
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_breakpoints_reset_hits(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Some(updated) = rt.inspector.breakpoints().reset_rule_hits(&id) {
        let _ = rt.store.persist_rules(&rt.inspector);
        let _ = rt.events_tx.send(DaemonEvent::RulesChanged);
        Json(updated).into_response()
    } else {
        err_json(StatusCode::NOT_FOUND, "breakpoint rule not found".into())
    }
}

async fn api_breakpoints_resolve_all(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<ResolveAllBreakpointsRequest>,
) -> Json<ResolveAllBreakpointsResponse> {
    let abort = req.action.eq_ignore_ascii_case("abort");
    let ids = rt.inspector.breakpoints().resolve_all(abort);
    let resolved_count = ids.len();
    for id in ids {
        rt.inspector.emit_breakpoint_resolved(id);
    }
    Json(ResolveAllBreakpointsResponse { resolved_count })
}

async fn api_breakpoints_delete(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
) -> Json<OkResponse> {
    let ok = rt.inspector.breakpoints().delete_rule(&id);
    if ok {
        let _ = rt.store.persist_rules(&rt.inspector);
        let _ = rt.events_tx.send(DaemonEvent::RulesChanged);
    }
    Json(OkResponse { ok })
}

async fn api_breakpoints_paused(State(rt): State<Arc<DaemonRuntime>>) -> Json<Vec<PausedRequest>> {
    Json(rt.inspector.breakpoints().list_paused())
}

async fn api_breakpoints_resolve(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<ResolveBreakpointRequest>,
) -> Response {
    if rt.inspector.breakpoints().resolve(&id, req.resolution) {
        rt.inspector.emit_breakpoint_resolved(id);
        Json(OkResponse { ok: true }).into_response()
    } else {
        err_json(StatusCode::NOT_FOUND, "paused request not found".into())
    }
}

async fn api_mocks_list(State(rt): State<Arc<DaemonRuntime>>) -> Json<Vec<MockRule>> {
    Json(rt.inspector.mocks().list())
}

async fn api_mocks_upsert(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(rule): Json<MockRule>,
) -> Json<MockRule> {
    let saved = rt.inspector.mocks().upsert(rule);
    let _ = rt.store.persist_rules(&rt.inspector);
    let _ = rt.events_tx.send(DaemonEvent::RulesChanged);
    Json(saved)
}

async fn api_mocks_delete(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
) -> Json<OkResponse> {
    let ok = rt.inspector.mocks().delete(&id);
    if ok {
        let _ = rt.store.persist_rules(&rt.inspector);
        let _ = rt.events_tx.send(DaemonEvent::RulesChanged);
    }
    Json(OkResponse { ok })
}

async fn api_decoders_list(State(rt): State<Arc<DaemonRuntime>>) -> Json<Vec<DecoderSummary>> {
    let reg = rt.inspector.decoders();
    Json(reg.summaries(Some(&rt.custom_decoders_dir)))
}

async fn api_decoders_save(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<DecoderSaveRequest>,
) -> Response {
    if let Err(e) =
        DecoderRegistry::save_custom_to_dir(&rt.custom_decoders_dir, &req.name, &req.raw_toml)
    {
        return err_json(StatusCode::BAD_REQUEST, e.to_string());
    }
    reload_decoders_inner(&rt);
    Json(
        rt.inspector
            .decoders()
            .summaries(Some(&rt.custom_decoders_dir)),
    )
    .into_response()
}

async fn api_decoders_delete(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    match DecoderRegistry::delete_custom_from_dir(&rt.custom_decoders_dir, &name) {
        Ok(deleted) => {
            reload_decoders_inner(&rt);
            Json(OkResponse { ok: deleted }).into_response()
        }
        Err(e) => err_json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn api_decoders_test(Json(req): Json<DecoderTestRequest>) -> Response {
    let mut reg = DecoderRegistry::empty();
    if let Err(e) = reg.load_toml_str(&req.raw_toml) {
        return err_json(StatusCode::BAD_REQUEST, e.to_string());
    }
    let decoded = reg.decode_with_path(&req.path, &req.headers, req.body.as_bytes());
    Json(serde_json::json!({ "matched": decoded.is_some(), "decoded": decoded })).into_response()
}

async fn api_decoders_reload(State(rt): State<Arc<DaemonRuntime>>) -> Json<OkResponse> {
    reload_decoders_inner(&rt);
    Json(OkResponse { ok: true })
}

fn reload_decoders_inner(rt: &DaemonRuntime) {
    let mut reg = DecoderRegistry::with_builtins();
    let _ = reg.load_toml_dir(&rt.custom_decoders_dir);
    rt.inspector.reload_decoders(reg);
    let _ = rt.events_tx.send(DaemonEvent::RulesChanged);
}

async fn api_services_discover(
    State(rt): State<Arc<DaemonRuntime>>,
    Extension(caller): Extension<CallerOrigin>,
) -> Json<Vec<DiscoveredService>> {
    let mut svcs = discover_local_services(&[]).await;
    // Never expose SavedTarget metadata to MCP callers.
    if caller.0 == TunnelOrigin::User
        && let Ok((prof_name, ws_id)) = resolve_server_scope(&rt, None)
    {
        for svc in &mut svcs {
            if let Some(ref key) = svc.target_key {
                svc.saved_target =
                    rt.store
                        .find_saved_target_by_key(&prof_name, ws_id.as_deref(), key);
            }
        }
    }
    Json(svcs)
}

async fn api_targets_list(
    State(rt): State<Arc<DaemonRuntime>>,
    Extension(caller): Extension<CallerOrigin>,
    Query(query): Query<ListTargetsQuery>,
) -> Response {
    if caller.0 == TunnelOrigin::Mcp {
        return err_json(
            StatusCode::FORBIDDEN,
            "saved targets are not accessible to MCP clients".to_owned(),
        );
    }
    let Ok((prof_name, ws_id)) = resolve_server_scope(&rt, None) else {
        return Json(Vec::<SavedTarget>::new()).into_response();
    };
    Json(
        rt.store
            .list_saved_targets(&prof_name, ws_id.as_deref(), query.kind),
    )
    .into_response()
}

async fn api_targets_save(
    State(rt): State<Arc<DaemonRuntime>>,
    Extension(caller): Extension<CallerOrigin>,
    Json(req): Json<SaveTargetRequest>,
) -> Response {
    if caller.0 == TunnelOrigin::Mcp {
        return err_json(
            StatusCode::FORBIDDEN,
            "saved targets are not accessible to MCP clients".to_owned(),
        );
    }
    let (prof_name, ws_id) = match resolve_server_scope(&rt, None) {
        Ok(scope) => scope,
        Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
    };
    let target_key = match canonical_target_key(req.kind, &req.target) {
        Ok(k) => k,
        Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
    };
    let display_target = if req.kind == TargetKind::Static {
        crate::clean_canonical(PathBuf::from(req.target.trim()))
            .display()
            .to_string()
    } else {
        req.target.trim().to_owned()
    };

    let candidate = SavedTarget {
        id: req
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("tgt_{}", Uuid::new_v4().simple())),
        profile: prof_name,
        workspace_id: ws_id,
        kind: req.kind,
        target_key,
        target: display_target,
        source: normalize_opt_str(req.source),
        name: normalize_opt_str(req.name),
        subdomain: normalize_opt_str(req.subdomain),
        domain: normalize_opt_str(req.domain),
        region: normalize_opt_str(req.region),
        remote_port: req.remote_port,
        host_header: normalize_opt_str(req.host_header),
        routes: req.routes,
        request_headers: req.request_headers,
        response_headers: req.response_headers,
        prevent_cors: req.prevent_cors,
        no_vite: req.no_vite,
        no_inbox_replay: req.no_inbox_replay,
        spa: req.spa,
        dir_listing: req.dir_listing,
        policy: req.policy,
        secrets: Default::default(),
        updated_at_ms: now_unix_ms(),
        last_used_at_ms: None,
    };

    let kc = rt.keychain();
    match rt
        .store
        .save_target_with_secrets(candidate, &req.secret_updates, &kc)
    {
        Ok((saved, _)) => {
            let _ = rt.events_tx.send(DaemonEvent::TargetsChanged);
            Json(saved).into_response()
        }
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_targets_delete(
    State(rt): State<Arc<DaemonRuntime>>,
    Extension(caller): Extension<CallerOrigin>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if caller.0 == TunnelOrigin::Mcp {
        return err_json(
            StatusCode::FORBIDDEN,
            "saved targets are not accessible to MCP clients".to_owned(),
        );
    }
    let (prof_name, ws_id) = match resolve_server_scope(&rt, None) {
        Ok(scope) => scope,
        Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
    };
    let kc = rt.keychain();
    match rt
        .store
        .delete_target_with_secrets(&id, &prof_name, ws_id.as_deref(), &kc)
    {
        Ok(true) => {
            let _ = rt.events_tx.send(DaemonEvent::TargetsChanged);
            Json(OkResponse { ok: true }).into_response()
        }
        Ok(false) => err_json(
            StatusCode::NOT_FOUND,
            format!("saved target '{id}' not found"),
        ),
        Err(msg) => err_json(StatusCode::INTERNAL_SERVER_ERROR, msg),
    }
}

async fn api_targets_start(
    State(rt): State<Arc<DaemonRuntime>>,
    Extension(caller): Extension<CallerOrigin>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<StartSavedTargetRequest>>,
) -> Response {
    if caller.0 == TunnelOrigin::Mcp {
        return err_json(
            StatusCode::FORBIDDEN,
            "saved targets are not accessible to MCP clients".to_owned(),
        );
    }
    let (prof_name, ws_id) = match resolve_server_scope(&rt, None) {
        Ok(scope) => scope,
        Err(msg) => return err_json(StatusCode::BAD_REQUEST, msg),
    };
    let Some(saved) = rt
        .store
        .find_saved_target_in_scope(&id, &prof_name, ws_id.as_deref())
    else {
        return err_json(
            StatusCode::NOT_FOUND,
            format!("saved target '{id}' not found"),
        );
    };
    let kc = rt.keychain();
    let secrets = match kc.get_target_secrets(&saved.id) {
        Ok(s) => s,
        Err(e) => {
            return err_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed loading saved target secrets: {e}"),
            );
        }
    };
    let extra = body.map(|Json(b)| b).unwrap_or_default();
    let policy = saved.policy.to_policy_config(&secrets);

    let result = match saved.kind {
        TargetKind::Http => {
            rt.tunnels
                .start_http(StartHttpTunnelRequest {
                    profile: Some(prof_name.clone()),
                    name: saved.name.clone(),
                    target: saved.target.clone(),
                    subdomain: saved.subdomain.clone(),
                    domain: saved.domain.clone(),
                    region: saved.region.clone(),
                    edge_url: extra.edge_url,
                    routes: saved.routes.clone(),
                    host_header: saved.host_header.clone(),
                    request_headers: saved.request_headers.clone(),
                    response_headers: saved.response_headers.clone(),
                    prevent_cors: saved.prevent_cors,
                    no_vite: saved.no_vite,
                    cwd: extra.cwd,
                    no_inbox_replay: saved.no_inbox_replay,
                    policy,
                    origin: TunnelOrigin::User,
                    ttl_secs: None,
                    apply_saved: false,
                    save_target: false,
                    source: saved.source.clone(),
                    saved_target_id: Some(saved.id.clone()),
                    secret_updates: TargetSecretUpdates::default(),
                    override_prevent_cors: None,
                    proxy: Default::default(),
                })
                .await
        }
        TargetKind::Static => {
            rt.tunnels
                .start_static_folder(StartStaticFolderRequest {
                    profile: Some(prof_name.clone()),
                    name: saved.name.clone(),
                    folder_path: saved.target.clone(),
                    subdomain: saved.subdomain.clone(),
                    domain: saved.domain.clone(),
                    region: saved.region.clone(),
                    edge_url: extra.edge_url,
                    spa: saved.spa,
                    dir_listing: saved.dir_listing,
                    prevent_cors: saved.prevent_cors,
                    policy,
                    origin: TunnelOrigin::User,
                    ttl_secs: None,
                    apply_saved: false,
                    save_target: false,
                    saved_target_id: Some(saved.id.clone()),
                    secret_updates: TargetSecretUpdates::default(),
                    override_spa: None,
                    override_dir_listing: None,
                    override_prevent_cors: None,
                    proxy: Default::default(),
                })
                .await
        }
        TargetKind::Tcp => {
            rt.tunnels
                .start_tcp(StartTcpTunnelRequest {
                    profile: Some(prof_name.clone()),
                    name: saved.name.clone(),
                    target: saved.target.clone(),
                    remote_port: saved.remote_port,
                    region: saved.region.clone(),
                    edge_url: extra.edge_url,
                    allow_cidrs: saved.policy.allow_cidrs.clone(),
                    deny_cidrs: saved.policy.deny_cidrs.clone(),
                    origin: TunnelOrigin::User,
                    ttl_secs: None,
                    apply_saved: false,
                    save_target: false,
                    saved_target_id: Some(saved.id.clone()),
                })
                .await
        }
    };

    match result {
        Ok(snap) => {
            let _ = rt.store.touch_saved_target_used(
                &saved.id,
                &prof_name,
                ws_id.as_deref(),
                now_unix_ms(),
            );
            let _ = rt.events_tx.send(DaemonEvent::TargetsChanged);
            Json(snap).into_response()
        }
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_mcp_policy_get(State(rt): State<Arc<DaemonRuntime>>) -> Response {
    match read_mcp_policy_snapshot(&rt) {
        Ok(snap) => Json(snap).into_response(),
        Err(msg) => err_json(StatusCode::INTERNAL_SERVER_ERROR, msg),
    }
}

async fn api_mcp_policy_confirm(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<ConfirmMcpPortRequest>,
) -> Response {
    if let Err(e) = McpPortPolicy::reject_project_config(&rt.allowlist_path) {
        return err_json(StatusCode::FORBIDDEN, e.to_string());
    }
    if !is_hard_blocked_port(req.port) {
        return err_json(
            StatusCode::BAD_REQUEST,
            format!("port {} is not in the hard-blocked list", req.port),
        );
    }
    let expected = format!("ALLOW PORT {}", req.port);
    if req.confirmation_phrase.trim() != expected {
        return err_json(
            StatusCode::BAD_REQUEST,
            format!("out-of-band confirmation phrase mismatch; expected '{expected}'"),
        );
    }
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0);
    let reason = if req.reason.trim().is_empty() {
        "User confirmed via Telpora".to_owned()
    } else {
        req.reason.trim().to_owned()
    };
    let entry = PortAllowlistEntry::confirm(
        req.port,
        reason,
        "telpora-human-oob",
        now_unix,
        &rt.oob_secret,
    );
    let mut policy = match McpPortPolicy::load(&rt.allowlist_path) {
        Ok(p) => p,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    policy.add_confirmed_override(entry);
    if let Err(e) = policy.save() {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let _ = rt.events_tx.send(DaemonEvent::RulesChanged);
    api_mcp_policy_get(State(rt)).await
}

async fn api_mcp_policy_revoke(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(port): AxumPath<u16>,
) -> Response {
    let mut policy = match McpPortPolicy::load(&rt.allowlist_path) {
        Ok(p) => p,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    policy.revoke(port);
    if let Err(e) = policy.save() {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let _ = rt.events_tx.send(DaemonEvent::RulesChanged);
    api_mcp_policy_get(State(rt)).await
}

fn read_mcp_policy_snapshot(rt: &DaemonRuntime) -> Result<McpPolicySnapshot, String> {
    let policy = McpPortPolicy::load(&rt.allowlist_path).map_err(|e| e.to_string())?;
    let overrides = policy
        .verified_entries(&rt.oob_secret)
        .into_iter()
        .map(|e| McpPortOverrideView {
            port: e.port,
            reason: e.reason,
            confirmed_at_unix: e.confirmed_at_unix,
        })
        .collect();
    Ok(McpPolicySnapshot {
        localhost_only: true,
        default_ttl_minutes: u32::try_from(DEFAULT_MCP_TUNNEL_TTL_SECS / 60).unwrap_or(30),
        hard_blocked_ports: HARD_BLOCKED_PORTS.to_vec(),
        overrides,
    })
}

fn err_json(status: StatusCode, message: String) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

// =============================================================================
// Multi-Stack Registry & 3-Tier Preset Library Handlers (`D20`)
// =============================================================================

async fn api_stacks_list(State(rt): State<Arc<DaemonRuntime>>) -> Json<Vec<SavedStack>> {
    Json(rt.store.list_saved_stacks())
}

async fn api_stacks_save(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<SaveStackRequest>,
) -> Response {
    let name = req.name.trim().to_owned();
    if name.is_empty() {
        return err_json(
            StatusCode::BAD_REQUEST,
            "stack name must not be empty".to_owned(),
        );
    }
    if let Err(e) = ProjectConfig::parse_toml(&req.toml) {
        return err_json(StatusCode::BAD_REQUEST, e);
    }

    let file_path = req
        .file_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    if req.write_to_disk
        && let Some(ref fp) = file_path
        && let Err(e) = fs::write(fp, &req.toml)
    {
        return err_json(StatusCode::BAD_REQUEST, format!("failed writing {fp}: {e}"));
    }

    let id = req
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("stkreg_{}", Uuid::new_v4().simple()));

    let record = SavedStack {
        id,
        name,
        description: req.description.trim().to_owned(),
        toml: req.toml,
        file_path,
        profile: req
            .profile
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        preset_slug: req
            .preset_slug
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        updated_at_ms: now_unix_ms(),
    };

    match rt.store.upsert_saved_stack(record) {
        Ok(saved) => {
            let _ = rt.events_tx.send(DaemonEvent::StacksChanged);
            Json(saved).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_stacks_link(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<LinkStackFileRequest>,
) -> Response {
    let path = PathBuf::from(req.file_path.trim());
    let abs = crate::clean_canonical(path);
    let raw = match fs::read_to_string(&abs) {
        Ok(c) => c,
        Err(e) => {
            return err_json(
                StatusCode::BAD_REQUEST,
                format!("failed reading {}: {e}", abs.display()),
            );
        }
    };
    let parsed = match ProjectConfig::parse_toml(&raw) {
        Ok(cfg) => cfg,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, e),
    };
    let name = parsed
        .name
        .clone()
        .or_else(|| {
            abs.parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "linked-stack".to_owned());

    let record = SavedStack {
        id: format!("stkreg_{}", Uuid::new_v4().simple()),
        name,
        description: format!("Linked to {}", abs.display()),
        toml: raw,
        file_path: Some(abs.display().to_string()),
        profile: req.profile.or(parsed.profile),
        preset_slug: None,
        updated_at_ms: now_unix_ms(),
    };

    match rt.store.upsert_saved_stack(record) {
        Ok(saved) => {
            let _ = rt.events_tx.send(DaemonEvent::StacksChanged);
            Json(saved).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_stacks_detect(Json(req): Json<DetectFolderStackRequest>) -> Response {
    let dir = PathBuf::from(req.folder_path.trim());
    match detect_project_stack(&dir) {
        Ok(detected) => Json(detected).into_response(),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_stacks_delete(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Some(stack) = rt.store.find_saved_stack(&id) {
        let _ = rt.tunnels.stop_by_stack_id(&stack.id);
    }
    match rt.store.delete_saved_stack(&id) {
        Ok(ok) => {
            if ok {
                let _ = rt.events_tx.send(DaemonEvent::StacksChanged);
            }
            Json(OkResponse { ok }).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn api_stacks_start(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(mut stack) = rt.store.find_saved_stack(&id) else {
        return err_json(StatusCode::NOT_FOUND, format!("stack '{id}' not found"));
    };

    // If linked to a file on disk, reload freshest TOML content before starting.
    let base_dir = if let Some(ref fp) = stack.file_path {
        let p = PathBuf::from(fp);
        if let Ok(disk_raw) = fs::read_to_string(&p) {
            stack.toml = disk_raw;
            stack.updated_at_ms = now_unix_ms();
            let _ = rt.store.upsert_saved_stack(stack.clone());
        }
        p.parent().map(|parent| parent.display().to_string())
    } else {
        None
    };

    let config = match ProjectConfig::parse_toml(&stack.toml) {
        Ok(c) => c,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, e),
    };

    // Stop any previous running instance of this stack before restarting cleanly.
    let _ = rt.tunnels.stop_by_stack_id(&stack.id);

    let req = StartStackRequest {
        name: stack.name.clone(),
        stack_id: Some(stack.id.clone()),
        profile: stack.profile.clone().or_else(|| config.profile.clone()),
        config,
        base_dir,
        file_path: stack.file_path.clone(),
        edge_url: None,
        no_inbox_replay: false,
        proxy_override: Default::default(),
    };

    match rt.tunnels.start_stack(req).await {
        Ok(snap) => Json(snap).into_response(),
        Err(msg) => err_json(StatusCode::BAD_REQUEST, msg),
    }
}

async fn api_stacks_stop(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let target_id = rt.store.find_saved_stack(&id).map(|s| s.id).unwrap_or(id);
    Json(OkResponse {
        ok: rt.tunnels.stop_by_stack_id(&target_id),
    })
    .into_response()
}

async fn api_stacks_health(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(stack) = rt.store.find_saved_stack(&id) else {
        return err_json(StatusCode::NOT_FOUND, format!("stack '{id}' not found"));
    };
    let config = match ProjectConfig::parse_toml(&stack.toml) {
        Ok(c) => c,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, e),
    };
    let base_dir = stack
        .file_path
        .as_deref()
        .and_then(|fp| PathBuf::from(fp).parent().map(PathBuf::from));
    let health = probe_stack_targets(&config, base_dir.as_deref()).await;
    Json(health).into_response()
}

async fn api_stacks_env(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(stack) = rt.store.find_saved_stack(&id) else {
        return err_json(StatusCode::NOT_FOUND, format!("stack '{id}' not found"));
    };
    let config = match ProjectConfig::parse_toml(&stack.toml) {
        Ok(c) => c,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, e),
    };
    let Some(running) = rt.tunnels.find_by_stack_id(&stack.id) else {
        return Json(StackEnvResponse {
            env: String::new(),
            running: false,
        })
        .into_response();
    };
    let env = format_stack_env_exports(&config, &running.public_urls);
    Json(StackEnvResponse { env, running: true }).into_response()
}

fn resolve_cloud_profile(rt: &DaemonRuntime, profile_name: Option<&str>) -> Option<Profile> {
    let store = ProfileStore::load(&rt.profiles_path).ok()?;
    let profile = store.resolve(profile_name).ok()?.clone();
    if profile.edition == telpora_protocol::Edition::Cloud {
        Some(profile)
    } else {
        None
    }
}

async fn api_presets_list(
    State(rt): State<Arc<DaemonRuntime>>,
    Query(query): Query<ListPresetsQuery>,
) -> Json<Vec<StackPresetRecord>> {
    let local = rt.store.list_local_presets();
    let mut remote_presets: Option<Vec<StackPresetRecord>> = None;

    if let Some(profile) = resolve_cloud_profile(&rt, query.profile.as_deref()) {
        let cache_key = format!("{}::{}", profile.server_url, profile.name);
        let cached = rt.store.get_cached_remote_presets(&cache_key);
        let cached_etag = if query.refresh {
            None
        } else {
            cached.as_ref().and_then(|c| c.etag.as_deref())
        };

        let kc = rt.keychain();
        let fetch_res = match rt
            .refresh
            .resolve_fresh_token(&profile, &kc, TokenSlot::Interactive)
            .await
        {
            Ok(token) => {
                ControlPlaneApi::new(&profile.server_url, token)
                    .with_workspace(profile.workspace_id)
                    .fetch_presets(cached_etag)
                    .await
            }
            Err(_) => ControlPlaneApi::fetch_public_presets(&profile.server_url, cached_etag).await,
        };

        match fetch_res {
            Ok(PresetCatalogFetch::Updated { etag, presets }) => {
                let _ = rt.store.set_cached_remote_presets(
                    cache_key,
                    CachedPresetCatalog {
                        etag,
                        presets: presets.clone(),
                        fetched_at_ms: now_unix_ms(),
                    },
                );
                remote_presets = Some(presets);
            }
            Ok(PresetCatalogFetch::NotModified) | Err(_) => {
                if let Some(c) = cached {
                    remote_presets = Some(c.presets);
                }
            }
        }
    }

    Json(merge_presets(remote_presets.as_deref(), &local))
}

async fn api_presets_save(
    State(rt): State<Arc<DaemonRuntime>>,
    Json(req): Json<SavePresetRequest>,
) -> Response {
    let slug = match normalize_preset_slug(&req.slug) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, e),
    };
    let name = req.name.trim().to_owned();
    if name.is_empty() {
        return err_json(
            StatusCode::BAD_REQUEST,
            "preset name must not be empty".to_owned(),
        );
    }
    if let Err(e) = ProjectConfig::parse_preset_toml(&req.toml) {
        return err_json(StatusCode::BAD_REQUEST, e);
    }

    match req.scope {
        PresetScope::System => err_json(
            StatusCode::FORBIDDEN,
            "official system presets are managed in Cloud Admin Panel".to_owned(),
        ),
        PresetScope::Local => {
            let id = req
                .id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("prloc_{}", Uuid::new_v4().simple()));
            let record = StackPresetRecord {
                id,
                slug,
                scope: PresetScope::Local,
                name,
                description: req.description.trim().to_owned(),
                category: req.category.trim().to_ascii_lowercase(),
                tags: req.tags,
                toml: req.toml,
                is_featured: false,
                sort_order: 100,
                read_only: false,
                updated_at: Some(now_unix_ms().to_string()),
            };
            match rt.store.upsert_local_preset(record) {
                Ok(saved) => {
                    let _ = rt.events_tx.send(DaemonEvent::PresetsChanged);
                    Json(saved).into_response()
                }
                Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
            }
        }
        PresetScope::Workspace => {
            let Some(profile) = resolve_cloud_profile(&rt, req.profile.as_deref()) else {
                return err_json(
                    StatusCode::BAD_REQUEST,
                    "workspace presets require an active Telpora Cloud profile".to_owned(),
                );
            };
            let kc = rt.keychain();
            let token = match rt
                .refresh
                .resolve_fresh_token(&profile, &kc, TokenSlot::Interactive)
                .await
            {
                Ok(t) => t,
                Err(e) => return err_json(StatusCode::UNAUTHORIZED, e.to_string()),
            };
            let api = ControlPlaneApi::new(&profile.server_url, token)
                .with_workspace(profile.workspace_id);
            let body = serde_json::json!({
                "slug": slug,
                "name": name,
                "description": req.description.trim(),
                "category": req.category.trim().to_ascii_lowercase(),
                "tags": req.tags,
                "toml": req.toml,
            });
            let res = if let Some(existing_id) =
                req.id.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                api.update_workspace_preset(existing_id, &body).await
            } else {
                api.create_workspace_preset(&body).await
            };
            match res {
                Ok(saved) => {
                    // Bust ETag cache for this profile so next list reflects it immediately.
                    let cache_key = format!("{}::{}", profile.server_url, profile.name);
                    if let Some(mut c) = rt.store.get_cached_remote_presets(&cache_key) {
                        c.etag = None;
                        let _ = rt.store.set_cached_remote_presets(cache_key, c);
                    }
                    let _ = rt.events_tx.send(DaemonEvent::PresetsChanged);
                    Json(saved).into_response()
                }
                Err(e) => err_json(StatusCode::BAD_REQUEST, e),
            }
        }
    }
}

async fn api_presets_update(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
    Json(mut req): Json<SavePresetRequest>,
) -> Response {
    req.id = Some(id);
    api_presets_save(State(rt), Json(req)).await
}

async fn api_presets_delete(
    State(rt): State<Arc<DaemonRuntime>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<DeletePresetQuery>,
) -> Response {
    match query.scope.unwrap_or(PresetScope::Local) {
        PresetScope::System => err_json(
            StatusCode::FORBIDDEN,
            "official system presets cannot be deleted locally".to_owned(),
        ),
        PresetScope::Local => match rt.store.delete_local_preset(&id) {
            Ok(ok) => {
                if ok {
                    let _ = rt.events_tx.send(DaemonEvent::PresetsChanged);
                }
                Json(OkResponse { ok }).into_response()
            }
            Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
        },
        PresetScope::Workspace => {
            let Some(profile) = resolve_cloud_profile(&rt, query.profile.as_deref()) else {
                return err_json(
                    StatusCode::BAD_REQUEST,
                    "workspace presets require an active Telpora Cloud profile".to_owned(),
                );
            };
            let kc = rt.keychain();
            let token = match rt
                .refresh
                .resolve_fresh_token(&profile, &kc, TokenSlot::Interactive)
                .await
            {
                Ok(t) => t,
                Err(e) => return err_json(StatusCode::UNAUTHORIZED, e.to_string()),
            };
            let api = ControlPlaneApi::new(&profile.server_url, token)
                .with_workspace(profile.workspace_id);
            match api.delete_workspace_preset(&id).await {
                Ok(_) => {
                    let cache_key = format!("{}::{}", profile.server_url, profile.name);
                    if let Some(mut c) = rt.store.get_cached_remote_presets(&cache_key) {
                        c.etag = None;
                        let _ = rt.store.set_cached_remote_presets(cache_key, c);
                    }
                    let _ = rt.events_tx.send(DaemonEvent::PresetsChanged);
                    Json(OkResponse { ok: true }).into_response()
                }
                Err(e) => err_json(StatusCode::BAD_REQUEST, e),
            }
        }
    }
}
