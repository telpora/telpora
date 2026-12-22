//! Multi-profile simultaneous `TunnelManager` powering `telporad`.
//!
//! Manages concurrent HTTP, TCP, Static Folder, and Multi-Stack tunnels across multiple
//! profiles simultaneously while enforcing:
//! - Per-profile `server_url` host-binding & OS Keychain slot isolation (`User` vs `Mcp`)
//! - Fail-fast capability checks when Cloud-only flags are used on `Edition::Server` profiles
//! - Daemon-level D14 MCP guardrails (`127.0.0.1`-only, sensitive port hard-blocks + OOB HMAC
//!   allowlist verification, 30m auto-close TTL countdown)
//! - Zero-polling `broadcast::Sender<TunnelManagerEvent>` push updates

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use qrcode::QrCode;
use qrcode::render::{svg, unicode};
use serde::{Deserialize, Serialize};
use telpora_protocol::{Edition, RouteKind, RouteRequest};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::daemon::refresh::TokenRefreshCoordinator;
use crate::detect::vite::{ViteHotGuard, detect_vite_hot};
use crate::discovery::DiscoveryClient;
use crate::inspector::{Inspector, now_unix_ms};
use crate::keychain::{FileFallback, Keychain, TokenSlot};
use crate::mcp::{DEFAULT_MCP_TUNNEL_TTL_SECS, McpPortPolicy, validate_mcp_target};
use crate::profile::{Profile, ProfileStore};
use crate::static_server::{StaticServerHandle, StaticServerOptions, start_static_server};
use crate::targets::{TargetSecretUpdates, validate_target_for_edition};
use crate::tunnel::config::{ProjectConfig, ProxyConfig, ProxyConfigOverride, TunnelPolicyConfig};
use crate::tunnel::forwarder::{
    HostHeaderMode, LocalPathRoute, LocalTarget, ProxyWarningSink, TunnelRouteTable,
    parse_header_pair, parse_route_pair,
};
use crate::tunnel::proxy_warnings::ProxyWarningPayload;
use crate::tunnel::stack::compile_project_stack;
use crate::tunnel::{
    ReconnectPolicy, TokenProvider, TunnelConfig, TunnelEvent, TunnelHandle, connect_with_routing,
};

/// Origin of a managed tunnel (used to enforce D14 MCP guardrails & render `MCP` badge + TTL).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelOrigin {
    #[default]
    User,
    Mcp,
}

/// Public snapshot of a tunnel managed by `telporad`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedTunnelSnapshot {
    pub id: String,
    pub name: String,
    pub profile: String,
    pub edition: Edition,
    pub kind: String,
    pub origin: TunnelOrigin,
    pub scope_key: String,
    pub public_urls: Vec<String>,
    pub local_target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    pub status: String,
    pub started_at_unix_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_unix_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default)]
    pub path_routes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_target_id: Option<String>,
    /// True when `local_https = "auto"` verified `:443` + TLS/CA handshake on a bare hostname (`D32`).
    #[serde(default)]
    pub local_https_detected: bool,
    /// Populated when a local cert existed on disk but `:443`/TLS probe failed and fell back to HTTP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_https_fallback_reason: Option<String>,
    /// Effective resolved proxy configuration for this tunnel (`D32`).
    #[serde(default, skip_serializing_if = "ProxyConfig::is_default")]
    pub proxy: ProxyConfig,
}

/// Live push events emitted by [`TunnelManager`] whenever tunnel state changes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TunnelManagerEvent {
    Updated {
        tunnels: Vec<ManagedTunnelSnapshot>,
    },
    Disconnected {
        id: String,
        name: String,
        reason: String,
    },
    Error {
        id: String,
        name: String,
        message: String,
    },
    /// Once-per-project dismissible mixed-content proxy warning (`D32`).
    ProxyWarning(ProxyWarningPayload),
}

/// Request payload to start a managed HTTP tunnel.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StartHttpTunnelRequest {
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    pub target: String,
    #[serde(default)]
    pub subdomain: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub edge_url: Option<String>,
    #[serde(default)]
    pub routes: Vec<String>,
    #[serde(default)]
    pub host_header: Option<String>,
    #[serde(default)]
    pub request_headers: Vec<String>,
    #[serde(default)]
    pub response_headers: Vec<String>,
    #[serde(default)]
    pub prevent_cors: bool,
    #[serde(default)]
    pub no_vite: bool,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub no_inbox_replay: bool,
    #[serde(default)]
    pub policy: TunnelPolicyConfig,
    #[serde(default)]
    pub origin: TunnelOrigin,
    #[serde(default)]
    pub ttl_secs: Option<u64>,
    #[serde(default)]
    pub apply_saved: bool,
    #[serde(default)]
    pub save_target: bool,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub saved_target_id: Option<String>,
    #[serde(default)]
    pub secret_updates: TargetSecretUpdates,
    /// Explicit override for `prevent_cors` (e.g. CLI `--no-prevent-cors` sets `Some(false)`).
    #[serde(default)]
    pub override_prevent_cors: Option<bool>,
    /// Optional partial proxy configuration overrides (`D32`).
    #[serde(default)]
    pub proxy: ProxyConfigOverride,
}

/// Request payload to start a managed raw TCP tunnel.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StartTcpTunnelRequest {
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    pub target: String,
    #[serde(default)]
    pub remote_port: Option<u16>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub edge_url: Option<String>,
    #[serde(default)]
    pub allow_cidrs: Vec<String>,
    #[serde(default)]
    pub deny_cidrs: Vec<String>,
    #[serde(default)]
    pub origin: TunnelOrigin,
    #[serde(default)]
    pub ttl_secs: Option<u64>,
    #[serde(default)]
    pub apply_saved: bool,
    #[serde(default)]
    pub save_target: bool,
    #[serde(default)]
    pub saved_target_id: Option<String>,
}

/// Request payload to start a managed static directory tunnel.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StartStaticFolderRequest {
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    pub folder_path: String,
    #[serde(default)]
    pub subdomain: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub edge_url: Option<String>,
    #[serde(default)]
    pub spa: bool,
    #[serde(default)]
    pub dir_listing: bool,
    #[serde(default)]
    pub prevent_cors: bool,
    #[serde(default)]
    pub policy: TunnelPolicyConfig,
    #[serde(default)]
    pub origin: TunnelOrigin,
    #[serde(default)]
    pub ttl_secs: Option<u64>,
    #[serde(default)]
    pub apply_saved: bool,
    #[serde(default)]
    pub save_target: bool,
    #[serde(default)]
    pub saved_target_id: Option<String>,
    #[serde(default)]
    pub secret_updates: TargetSecretUpdates,
    /// Explicit override for `spa` (e.g. CLI `--no-spa` sets `Some(false)`).
    #[serde(default)]
    pub override_spa: Option<bool>,
    /// Explicit override for `dir_listing` (e.g. CLI `--no-dir-listing` sets `Some(false)`).
    #[serde(default)]
    pub override_dir_listing: Option<bool>,
    /// Explicit override for `prevent_cors` (e.g. CLI `--no-prevent-cors` sets `Some(false)`).
    #[serde(default)]
    pub override_prevent_cors: Option<bool>,
    /// Optional partial proxy configuration overrides (`D32`).
    #[serde(default)]
    pub proxy: ProxyConfigOverride,
}

/// Request payload to launch a `telpora.toml` multi-stack project.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartStackRequest {
    pub name: String,
    #[serde(default)]
    pub stack_id: Option<String>,
    #[serde(default)]
    pub profile: Option<String>,
    pub config: ProjectConfig,
    #[serde(default)]
    pub base_dir: Option<String>,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default)]
    pub edge_url: Option<String>,
    #[serde(default)]
    pub no_inbox_replay: bool,
    /// Optional CLI proxy overrides applied on top of `[proxy]` and `[tunnels.<name>.proxy]` (`D32`).
    #[serde(default)]
    pub proxy_override: ProxyConfigOverride,
}

struct ManagedEntry {
    snapshot: ManagedTunnelSnapshot,
    handle: TunnelHandle,
    cancel: CancellationToken,
    _static_servers: Vec<StaticServerHandle>,
    _vite_guard: Option<ViteHotGuard>,
}

/// Runtime paths injected into [`TunnelManager`] (making tests 100% deterministic & isolated).
#[derive(Debug, Clone)]
pub struct TunnelManagerPaths {
    pub profiles_path: PathBuf,
    pub credentials_path: PathBuf,
    pub allowlist_path: PathBuf,
    pub oob_secret: Vec<u8>,
    pub vite_journal_path: PathBuf,
}

/// Thread-safe predicate checking if a proxy warning dismiss key is persistently dismissed.
pub type WarningDismissChecker = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Manages all active local tunnels across multiple profiles inside `telporad`.
#[derive(Clone)]
pub struct TunnelManager {
    inner: Arc<RwLock<HashMap<String, ManagedEntry>>>,
    inspector: Inspector,
    paths: TunnelManagerPaths,
    refresh: Arc<TokenRefreshCoordinator>,
    events_tx: broadcast::Sender<TunnelManagerEvent>,
    emitted_warnings: Arc<RwLock<std::collections::HashSet<String>>>,
    dismiss_checker: Option<WarningDismissChecker>,
}

impl TunnelManager {
    /// Creates a new [`TunnelManager`] wired to `inspector` and `paths`.
    #[must_use]
    pub fn new(inspector: Inspector, paths: TunnelManagerPaths) -> Self {
        Self::with_refresh(inspector, paths, Arc::new(TokenRefreshCoordinator::new()))
    }

    /// Creates a new [`TunnelManager`] sharing an existing [`TokenRefreshCoordinator`].
    #[must_use]
    pub fn with_refresh(
        inspector: Inspector,
        paths: TunnelManagerPaths,
        refresh: Arc<TokenRefreshCoordinator>,
    ) -> Self {
        Self::with_refresh_and_dismiss_checker(inspector, paths, refresh, None)
    }

    /// Creates a new [`TunnelManager`] with a persistent warning dismissal checker (`D32`).
    #[must_use]
    pub fn with_refresh_and_dismiss_checker(
        inspector: Inspector,
        paths: TunnelManagerPaths,
        refresh: Arc<TokenRefreshCoordinator>,
        dismiss_checker: Option<WarningDismissChecker>,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(256);
        Self {
            inner: Arc::new(RwLock::new(HashMap::new())),
            inspector,
            paths,
            refresh,
            events_tx,
            emitted_warnings: Arc::new(RwLock::new(std::collections::HashSet::new())),
            dismiss_checker,
        }
    }

    /// Clears in-memory emitted warning tracking for a key (or all keys) when reset.
    pub fn clear_emitted_warning(&self, key: Option<&str>) {
        if let Ok(mut guard) = self.emitted_warnings.write() {
            match key {
                Some(k) => {
                    guard.remove(k);
                }
                None => guard.clear(),
            }
        }
    }

    fn make_warning_sink(&self) -> ProxyWarningSink {
        let events_tx = self.events_tx.clone();
        let emitted = Arc::clone(&self.emitted_warnings);
        let dismiss_checker = self.dismiss_checker.clone();
        Arc::new(move |warning: ProxyWarningPayload| {
            if let Some(ref checker) = dismiss_checker
                && checker(&warning.dismiss_key)
            {
                return;
            }
            if let Ok(mut guard) = emitted.write()
                && !guard.insert(warning.dismiss_key.clone())
            {
                return;
            }
            let _ = events_tx.send(TunnelManagerEvent::ProxyWarning(warning));
        })
    }

    /// Subscribes to real-time [`TunnelManagerEvent`] updates.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<TunnelManagerEvent> {
        self.events_tx.subscribe()
    }

    /// Returns all active managed tunnel snapshots sorted by startup time.
    #[must_use]
    pub fn list(&self) -> Vec<ManagedTunnelSnapshot> {
        let Ok(guard) = self.inner.read() else {
            return Vec::new();
        };
        let mut list: Vec<ManagedTunnelSnapshot> =
            guard.values().map(|e| e.snapshot.clone()).collect();
        list.sort_by_key(|s| s.started_at_unix_ms);
        list
    }

    /// Finds the active tunnel snapshot belonging to `stack_id`, if any.
    #[must_use]
    pub fn find_by_stack_id(&self, stack_id: &str) -> Option<ManagedTunnelSnapshot> {
        self.list()
            .into_iter()
            .find(|t| t.stack_id.as_deref() == Some(stack_id))
    }

    /// Stops all active tunnel entries associated with `stack_id`.
    pub fn stop_by_stack_id(&self, stack_id: &str) -> bool {
        let ids: Vec<String> = self
            .list()
            .into_iter()
            .filter(|t| t.stack_id.as_deref() == Some(stack_id))
            .map(|t| t.id)
            .collect();
        let mut stopped = false;
        for id in ids {
            if self.stop(&id) {
                stopped = true;
            }
        }
        stopped
    }

    /// Stops all active tunnel entries belonging to `profile_name` and returns the count stopped.
    pub fn stop_by_profile(&self, profile_name: &str) -> usize {
        let ids: Vec<String> = self
            .list()
            .into_iter()
            .filter(|t| t.profile == profile_name)
            .map(|t| t.id)
            .collect();
        let mut count = 0;
        for id in ids {
            if self.stop(&id) {
                count += 1;
            }
        }
        count
    }

    /// Count of tunnels in active/connecting/reconnecting states.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.list()
            .iter()
            .filter(|t| {
                matches!(
                    t.status.as_str(),
                    "connected" | "connecting" | "reconnecting"
                )
            })
            .count()
    }

    fn make_keychain(&self) -> Keychain {
        Keychain::with_backend(
            Box::new(FileFallback::new(&self.paths.credentials_path)),
            true,
        )
    }

    fn build_token_provider(&self, profile: Profile, slot: TokenSlot) -> TokenProvider {
        let refresh = Arc::clone(&self.refresh);
        let credentials_path = self.paths.credentials_path.clone();
        Arc::new(move || {
            let refresh = Arc::clone(&refresh);
            let profile = profile.clone();
            let credentials_path = credentials_path.clone();
            Box::pin(async move {
                let kc =
                    Keychain::with_backend(Box::new(FileFallback::new(&credentials_path)), true);
                refresh
                    .resolve_fresh_token(&profile, &kc, slot)
                    .await
                    .map_err(|e| crate::Error::Tunnel(e.to_string()))
            })
        })
    }

    async fn resolve_profile_and_token(
        &self,
        profile_name: Option<&str>,
        origin: TunnelOrigin,
        edge_url_override: Option<&str>,
    ) -> Result<(Profile, String, String, Option<TokenProvider>), String> {
        let store = ProfileStore::load(&self.paths.profiles_path).map_err(|e| e.to_string())?;
        let profile = store
            .resolve(profile_name)
            .map_err(|e| e.to_string())?
            .clone();

        let ws_url = match edge_url_override.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => raw.to_owned(),
            None => profile.websocket_connect_url().map_err(|e| e.to_string())?,
        };

        let keychain = self.make_keychain();
        let slot = match origin {
            TunnelOrigin::User => TokenSlot::Interactive,
            TunnelOrigin::Mcp => TokenSlot::Mcp,
        };

        // Strict host-binding validation whenever connecting to the profile's own URL,
        // and safe scheme/host check for explicit `edge_url` overrides so profile tokens
        // can never be exfiltrated to arbitrary third-party hosts.
        let (token, provider) = if edge_url_override.is_none() {
            profile
                .validate_target_url(&ws_url)
                .map_err(|e| e.to_string())?;
            let tok = self
                .refresh
                .resolve_fresh_token(&profile, &keychain, slot)
                .await
                .map_err(|_| match origin {
                    TunnelOrigin::Mcp => format!(
                        "no dedicated MCP token ('tlp_mcp_') configured for profile '{}'; configure MCP in Settings or run `telpora ai install-mcp`",
                        profile.name
                    ),
                    TunnelOrigin::User => format!(
                        "no active session for connection '{}'; please sign in",
                        profile.name
                    ),
                })?;
            let provider = if origin == TunnelOrigin::User {
                Some(self.build_token_provider(profile.clone(), slot))
            } else {
                None
            };
            (tok, provider)
        } else {
            validate_edge_url_override(&profile, &ws_url)?;
            let tok = keychain
                .resolve_token_with_env(&profile, slot, |k| std::env::var(k).ok())
                .map_err(|e| e.to_string())?
                .ok_or_else(|| match origin {
                    TunnelOrigin::Mcp => format!(
                        "no dedicated MCP token ('tlp_mcp_') configured for profile '{}'",
                        profile.name
                    ),
                    TunnelOrigin::User => format!(
                        "no API token configured for profile '{}'; run `telpora auth login`",
                        profile.name
                    ),
                })?;
            (tok, None)
        };

        Ok((profile, ws_url, token, provider))
    }

    fn enforce_mcp_target_guardrails(&self, target: &str) -> Result<String, String> {
        let addr = validate_mcp_target(target).map_err(|e| e.to_string())?;
        if crate::mcp::is_never_overridable_internal_port(addr.port()) {
            return Err(format!(
                "port {} is an internal Telpora control port and cannot be exposed via MCP",
                addr.port()
            ));
        }
        let policy = McpPortPolicy::load(&self.paths.allowlist_path).map_err(|e| e.to_string())?;
        policy
            .check_port(addr.port(), &self.paths.oob_secret)
            .map_err(|e| e.to_string())?;
        Ok(addr.to_string())
    }

    /// Starts a managed HTTP tunnel and registers it in the live map.
    pub async fn start_http(
        &self,
        req: StartHttpTunnelRequest,
    ) -> Result<ManagedTunnelSnapshot, String> {
        let (profile, mut ws_url, token, token_provider) = self
            .resolve_profile_and_token(req.profile.as_deref(), req.origin, req.edge_url.as_deref())
            .await?;

        validate_target_for_edition(profile.edition, req.region.as_deref(), &req.policy)?;

        // Enforce D14 MCP target & subdomain guardrails inside the daemon itself.
        let effective_target = if req.origin == TunnelOrigin::Mcp {
            if req.subdomain.is_some() || req.domain.is_some() {
                return Err(
                    "MCP-opened tunnels must use ephemeral subdomains (reserved subdomains/custom domains are blocked)"
                        .to_owned(),
                );
            }
            let normalized = if req.target.parse::<u16>().is_ok() {
                format!("127.0.0.1:{}", req.target.trim())
            } else {
                req.target
                    .trim()
                    .trim_start_matches("http://")
                    .trim_end_matches('/')
                    .to_owned()
            };
            self.enforce_mcp_target_guardrails(&normalized)?
        } else {
            req.target.clone()
        };

        let mut parsed_req_headers = Vec::new();
        for raw in &req.request_headers {
            parsed_req_headers.push(parse_header_pair(raw)?);
        }
        let mut parsed_resp_headers = Vec::new();
        for raw in &req.response_headers {
            parsed_resp_headers.push(parse_header_pair(raw)?);
        }

        let host_header = HostHeaderMode::parse(req.host_header.as_deref());
        let explicit_host_header = req
            .host_header
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let effective_proxy = ProxyConfig::default().apply_override(&req.proxy);
        let mut parsed_default = LocalTarget::parse_with_proxy(
            &effective_target,
            host_header.clone(),
            explicit_host_header,
            parsed_req_headers.clone(),
            parsed_resp_headers.clone(),
            req.prevent_cors,
            effective_proxy.clone(),
        )?;
        parsed_default.probe_local_https_if_auto().await;
        let local_https_detected = parsed_default.local_https_detected;
        let local_https_fallback_reason = parsed_default.local_https_fallback_reason.clone();
        let default_target = Arc::new(parsed_default);

        let mut path_routes = Vec::new();
        for raw in &req.routes {
            let (prefix, route_target_str) = parse_route_pair(raw)?;
            if req.origin == TunnelOrigin::Mcp {
                let _ = self.enforce_mcp_target_guardrails(&route_target_str)?;
            }
            let mut parsed_rt = LocalTarget::parse_with_proxy(
                &route_target_str,
                host_header.clone(),
                explicit_host_header,
                parsed_req_headers.clone(),
                parsed_resp_headers.clone(),
                req.prevent_cors,
                effective_proxy.clone(),
            )?;
            parsed_rt.probe_local_https_if_auto().await;
            let rt_target = Arc::new(parsed_rt);
            path_routes.push(LocalPathRoute {
                prefix,
                target: rt_target,
            });
        }

        let selected_region = if profile.edition == Edition::Cloud && req.edge_url.is_none() {
            let (resolved_ws, resolved_region) =
                resolve_cloud_region(&profile, req.region.as_deref(), &token).await?;
            ws_url = resolved_ws;
            Some(resolved_region)
        } else {
            None
        };

        let public_policy = req.policy.to_public_policy()?;
        let cloud_extra = if profile.edition == Edition::Cloud {
            req.policy.to_cloud_extra_json(!req.no_inbox_replay)
        } else {
            None
        };

        let id = format!("tun_{}", Uuid::new_v4().simple());
        let route_id = format!("http_{}", Uuid::new_v4().simple());
        let scope_key = format!(
            "{}:{}",
            profile.name,
            req.subdomain
                .as_deref()
                .or(req.domain.as_deref())
                .unwrap_or(&id)
        );

        let mut routing = HashMap::new();
        routing.insert(
            route_id.clone(),
            TunnelRouteTable {
                scope_key: scope_key.clone(),
                default_target: Arc::clone(&default_target),
                path_routes,
                tunnel_id: id.clone(),
                cwd: req.cwd.clone(),
                warning_sink: Some(self.make_warning_sink()),
            },
        );

        let handle = connect_with_routing(
            TunnelConfig {
                edge_ws_url: ws_url,
                token,
                token_provider,
                workspace_id: profile.workspace_id,
                client_version: crate::BUILD_VERSION.to_owned(),
                requested_region: selected_region.clone(),
                routes: vec![RouteRequest {
                    id: route_id.clone(),
                    kind: RouteKind::Http,
                    subdomain: req.subdomain.clone(),
                    domain: req.domain.clone(),
                    port: None,
                    target: default_target.connect_addr(),
                    policy: public_policy,
                    extra: cloud_extra,
                }],
                reconnect: ReconnectPolicy::default(),
                inspector: Some(self.inspector.clone()),
            },
            routing,
        )
        .await
        .map_err(|e| e.to_string())?;

        let public_urls: Vec<String> = handle
            .current_grant()
            .map(|g| {
                g.routes
                    .iter()
                    .filter_map(|r| r.host.as_ref().map(|h| format!("https://{h}")))
                    .collect()
            })
            .unwrap_or_default();

        // Optional Vite `public/hot` HMR rewrite with crash-safe journal.
        let vite_guard = if !req.no_vite
            && req.origin == TunnelOrigin::User
            && let Some(cwd_str) = req.cwd.as_deref()
            && let Some(first_url) = public_urls.first()
            && let Some(vite_info) = detect_vite_hot(Path::new(cwd_str))
        {
            ViteHotGuard::rewrite(
                vite_info.hot_path,
                first_url,
                Some(self.paths.vite_journal_path.clone()),
            )
            .ok()
        } else {
            None
        };

        let name = req
            .name
            .filter(|s| !s.trim().is_empty())
            .or_else(|| req.subdomain.clone())
            .or_else(|| req.domain.clone())
            .unwrap_or_else(|| format!("http-{}", default_target.port));

        let ttl_secs = match req.origin {
            TunnelOrigin::Mcp => Some(
                req.ttl_secs
                    .unwrap_or(DEFAULT_MCP_TUNNEL_TTL_SECS)
                    .min(MAX_TUNNEL_TTL_SECS),
            ),
            TunnelOrigin::User => req.ttl_secs.map(|s| s.min(MAX_TUNNEL_TTL_SECS)),
        };
        let started_at_unix_ms = now_unix_ms();
        let expires_at_unix_ms = ttl_secs.map(|s| {
            let ms = i64::try_from(s.saturating_mul(1000)).unwrap_or(i64::MAX);
            started_at_unix_ms.saturating_add(ms)
        });

        let snapshot = ManagedTunnelSnapshot {
            id: id.clone(),
            name,
            profile: profile.name,
            edition: profile.edition,
            kind: "http".to_owned(),
            origin: req.origin,
            scope_key,
            public_urls,
            local_target: default_target.base_url(),
            region: selected_region,
            status: "connected".to_owned(),
            started_at_unix_ms,
            expires_at_unix_ms,
            last_error: None,
            path_routes: req.routes,
            stack_id: None,
            saved_target_id: req.saved_target_id,
            local_https_detected,
            local_https_fallback_reason,
            proxy: effective_proxy,
        };

        self.register_entry(
            snapshot.clone(),
            handle,
            Vec::new(),
            vite_guard,
            ttl_secs,
            None,
        );
        Ok(snapshot)
    }

    /// Starts a managed raw TCP tunnel.
    pub async fn start_tcp(
        &self,
        req: StartTcpTunnelRequest,
    ) -> Result<ManagedTunnelSnapshot, String> {
        let (profile, mut ws_url, token, token_provider) = self
            .resolve_profile_and_token(req.profile.as_deref(), req.origin, req.edge_url.as_deref())
            .await?;

        let effective_target = if req.origin == TunnelOrigin::Mcp {
            let normalized = if req.target.parse::<u16>().is_ok() {
                format!("127.0.0.1:{}", req.target.trim())
            } else {
                req.target.trim().to_owned()
            };
            self.enforce_mcp_target_guardrails(&normalized)?
        } else {
            req.target.clone()
        };

        let local_target = Arc::new(LocalTarget::parse(&effective_target, false)?);
        let selected_region = if profile.edition == Edition::Cloud && req.edge_url.is_none() {
            let (resolved_ws, resolved_region) =
                resolve_cloud_region(&profile, req.region.as_deref(), &token).await?;
            ws_url = resolved_ws;
            Some(resolved_region)
        } else {
            None
        };

        let policy_cfg = TunnelPolicyConfig {
            allow_cidrs: req.allow_cidrs,
            deny_cidrs: req.deny_cidrs,
            ..TunnelPolicyConfig::default()
        };
        let public_policy = policy_cfg.to_public_policy()?;

        let id = format!("tun_{}", Uuid::new_v4().simple());
        let route_id = format!("tcp_{}", Uuid::new_v4().simple());
        let scope_key = format!("{}:tcp:{}", profile.name, local_target.port);

        let mut routing = HashMap::new();
        routing.insert(
            route_id.clone(),
            TunnelRouteTable::single(scope_key.clone(), Arc::clone(&local_target)),
        );

        let handle = connect_with_routing(
            TunnelConfig {
                edge_ws_url: ws_url,
                token,
                token_provider,
                workspace_id: profile.workspace_id,
                client_version: crate::BUILD_VERSION.to_owned(),
                requested_region: selected_region.clone(),
                routes: vec![RouteRequest {
                    id: route_id,
                    kind: RouteKind::Tcp,
                    subdomain: None,
                    domain: None,
                    port: req.remote_port,
                    target: local_target.connect_addr(),
                    policy: public_policy,
                    extra: None,
                }],
                reconnect: ReconnectPolicy::default(),
                inspector: None,
            },
            routing,
        )
        .await
        .map_err(|e| e.to_string())?;

        let host_domain = profile_host_domain(&profile.server_url);

        let public_urls: Vec<String> = handle
            .current_grant()
            .map(|g| {
                g.routes
                    .iter()
                    .filter_map(|r| r.port.map(|p| format!("tcp://{host_domain}:{p}")))
                    .collect()
            })
            .unwrap_or_default();

        let ttl_secs = match req.origin {
            TunnelOrigin::Mcp => Some(
                req.ttl_secs
                    .unwrap_or(DEFAULT_MCP_TUNNEL_TTL_SECS)
                    .min(MAX_TUNNEL_TTL_SECS),
            ),
            TunnelOrigin::User => req.ttl_secs.map(|s| s.min(MAX_TUNNEL_TTL_SECS)),
        };
        let started_at_unix_ms = now_unix_ms();
        let expires_at_unix_ms = ttl_secs.map(|s| {
            let ms = i64::try_from(s.saturating_mul(1000)).unwrap_or(i64::MAX);
            started_at_unix_ms.saturating_add(ms)
        });

        let name = req
            .name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("tcp-{}", local_target.port));

        let snapshot = ManagedTunnelSnapshot {
            id,
            name,
            profile: profile.name,
            edition: profile.edition,
            kind: "tcp".to_owned(),
            origin: req.origin,
            scope_key,
            public_urls,
            local_target: local_target.connect_addr(),
            region: selected_region,
            status: "connected".to_owned(),
            started_at_unix_ms,
            expires_at_unix_ms,
            last_error: None,
            path_routes: Vec::new(),
            stack_id: None,
            saved_target_id: req.saved_target_id,
            local_https_detected: false,
            local_https_fallback_reason: None,
            proxy: ProxyConfig::default(),
        };

        self.register_entry(
            snapshot.clone(),
            handle,
            Vec::new(),
            None,
            ttl_secs,
            Some(host_domain),
        );
        Ok(snapshot)
    }

    /// Starts an embedded static directory server and exposes it over a managed HTTP tunnel.
    pub async fn start_static_folder(
        &self,
        req: StartStaticFolderRequest,
    ) -> Result<ManagedTunnelSnapshot, String> {
        let (root, dir_listing) = if req.origin == TunnelOrigin::Mcp {
            let safe = crate::mcp::tools::validate_mcp_static_folder(&req.folder_path)?;
            (safe, false)
        } else {
            (PathBuf::from(&req.folder_path), req.dir_listing)
        };
        let static_handle = start_static_server(StaticServerOptions {
            root: root.clone(),
            spa: req.spa,
            dir_listing,
        })
        .await
        .map_err(|e| format!("failed starting static server for {}: {e}", root.display()))?;

        let local_url = static_handle.local_url();
        let mut snap = self
            .start_http(StartHttpTunnelRequest {
                profile: req.profile,
                name: req.name.or_else(|| {
                    root.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| format!("static-{n}"))
                }),
                target: local_url,
                subdomain: req.subdomain,
                domain: req.domain,
                region: req.region,
                edge_url: req.edge_url,
                prevent_cors: req.prevent_cors,
                policy: req.policy,
                origin: req.origin,
                ttl_secs: req.ttl_secs,
                saved_target_id: req.saved_target_id,
                ..StartHttpTunnelRequest::default()
            })
            .await?;

        snap.kind = "static".to_owned();
        snap.local_target = root.display().to_string();
        if let Ok(mut guard) = self.inner.write()
            && let Some(entry) = guard.get_mut(&snap.id)
        {
            entry.snapshot.kind = "static".to_owned();
            entry.snapshot.local_target = snap.local_target.clone();
            entry._static_servers.push(static_handle);
        }
        self.emit_updated();
        Ok(snap)
    }

    /// Compiles and launches all tunnels in a `telpora.toml` multi-stack project.
    pub async fn start_stack(
        &self,
        req: StartStackRequest,
    ) -> Result<ManagedTunnelSnapshot, String> {
        let profile_override = req.profile.as_deref().or(req.config.profile.as_deref());
        let (profile, mut ws_url, token, token_provider) = self
            .resolve_profile_and_token(
                profile_override,
                TunnelOrigin::User,
                req.edge_url.as_deref(),
            )
            .await?;

        let mut effective_config = req.config.clone();
        if !req.proxy_override.is_empty() {
            effective_config.proxy = effective_config.proxy.apply_override(&req.proxy_override);
            for t in effective_config.tunnels.values_mut() {
                let mut merged = t.proxy.clone().unwrap_or_default();
                if req.proxy_override.mode.is_some() {
                    merged.mode = req.proxy_override.mode;
                }
                if req.proxy_override.local_https.is_some() {
                    merged.local_https = req.proxy_override.local_https;
                }
                if req.proxy_override.rewrite_headers.is_some() {
                    merged.rewrite_headers = req.proxy_override.rewrite_headers;
                }
                if req.proxy_override.rewrite_html.is_some() {
                    merged.rewrite_html = req.proxy_override.rewrite_html;
                }
                if req.proxy_override.upgrade_insecure.is_some() {
                    merged.upgrade_insecure = req.proxy_override.upgrade_insecure;
                }
                if req.proxy_override.warnings.is_some() {
                    merged.warnings = req.proxy_override.warnings;
                }
                t.proxy = Some(merged);
            }
        }

        let mut compiled = compile_project_stack(
            &effective_config,
            profile.edition,
            req.no_inbox_replay,
            req.base_dir.as_deref().map(Path::new),
        )
        .await?;
        let warning_sink = self.make_warning_sink();
        for table in compiled.routing.values_mut() {
            table.warning_sink = Some(Arc::clone(&warning_sink));
        }

        let selected_region = if profile.edition == Edition::Cloud && req.edge_url.is_none() {
            let (resolved_ws, resolved_region) =
                resolve_cloud_region(&profile, req.config.region.as_deref(), &token).await?;
            ws_url = resolved_ws;
            Some(resolved_region)
        } else {
            None
        };

        let handle = connect_with_routing(
            TunnelConfig {
                edge_ws_url: ws_url,
                token,
                token_provider,
                workspace_id: profile.workspace_id,
                client_version: crate::BUILD_VERSION.to_owned(),
                requested_region: selected_region.clone(),
                routes: compiled.routes,
                reconnect: ReconnectPolicy::default(),
                inspector: Some(self.inspector.clone()),
            },
            compiled.routing,
        )
        .await
        .map_err(|e| e.to_string())?;

        let host_domain = profile_host_domain(&profile.server_url);
        let public_urls: Vec<String> = handle
            .current_grant()
            .map(|g| {
                g.routes
                    .iter()
                    .filter_map(|r| {
                        r.host
                            .as_ref()
                            .map(|h| format!("https://{h}"))
                            .or_else(|| r.port.map(|p| format!("tcp://{host_domain}:{p}")))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let id = format!("stk_{}", Uuid::new_v4().simple());
        let name = if req.name.trim().is_empty() {
            req.config
                .name
                .clone()
                .unwrap_or_else(|| "stack".to_owned())
        } else {
            req.name
        };

        let snapshot = ManagedTunnelSnapshot {
            id: id.clone(),
            name: name.clone(),
            profile: profile.name.clone(),
            edition: profile.edition,
            kind: "stack".to_owned(),
            origin: TunnelOrigin::User,
            scope_key: format!("stack:{name}"),
            public_urls,
            local_target: format!("{} service(s)", req.config.tunnels.len()),
            region: selected_region,
            status: "connected".to_owned(),
            started_at_unix_ms: now_unix_ms(),
            expires_at_unix_ms: None,
            last_error: None,
            path_routes: Vec::new(),
            stack_id: req.stack_id,
            saved_target_id: None,
            local_https_detected: false,
            local_https_fallback_reason: None,
            proxy: effective_config.proxy,
        };

        self.register_entry(
            snapshot.clone(),
            handle,
            compiled.static_servers,
            None,
            None,
            Some(host_domain),
        );
        Ok(snapshot)
    }

    fn register_entry(
        &self,
        snapshot: ManagedTunnelSnapshot,
        handle: TunnelHandle,
        static_servers: Vec<StaticServerHandle>,
        vite_guard: Option<ViteHotGuard>,
        ttl_secs: Option<u64>,
        tcp_host_domain: Option<String>,
    ) {
        let id = snapshot.id.clone();
        let name = snapshot.name.clone();
        let cancel = CancellationToken::new();

        if let Ok(mut guard) = self.inner.write() {
            guard.insert(
                id.clone(),
                ManagedEntry {
                    snapshot,
                    handle: handle.clone(),
                    cancel: cancel.clone(),
                    _static_servers: static_servers,
                    _vite_guard: vite_guard,
                },
            );
        }
        self.emit_updated();

        // Watch tunnel lifecycle events and push updates immediately (zero polling).
        let manager = self.clone();
        let mut rx = handle.subscribe();
        let watch_cancel = cancel.clone();
        let watch_id = id.clone();
        let watch_name = name.clone();
        let fallback_host = tcp_host_domain.unwrap_or_else(|| "localhost".to_owned());
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = watch_cancel.cancelled() => break,
                    evt = rx.recv() => {
                        match evt {
                            Ok(TunnelEvent::Connected(grant)) => {
                                let urls: Vec<String> = grant.routes.iter().filter_map(|r| {
                                    r.host.as_ref().map(|h| format!("https://{h}"))
                                        .or_else(|| r.port.map(|p| format!("tcp://{fallback_host}:{p}")))
                                }).collect();
                                manager.update_status(&watch_id, "connected", Some(urls), None);
                            }
                            Ok(TunnelEvent::Reconnecting { .. }) => {
                                manager.update_status(&watch_id, "reconnecting", None, None);
                            }
                            Ok(TunnelEvent::Shutdown(reason)) => {
                                let _ = manager.events_tx.send(TunnelManagerEvent::Disconnected {
                                    id: watch_id.clone(),
                                    name: watch_name.clone(),
                                    reason: reason.clone(),
                                });
                                manager.stop_silent(&watch_id);
                                break;
                            }
                            Ok(TunnelEvent::Rejected(rej)) => {
                                let _ = manager.events_tx.send(TunnelManagerEvent::Error {
                                    id: watch_id.clone(),
                                    name: watch_name.clone(),
                                    message: rej.message.clone(),
                                });
                                manager.stop_silent(&watch_id);
                                break;
                            }
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                }
            }
        });

        // Optional TTL auto-close (mandatory 30m default for MCP-opened tunnels).
        if let Some(raw_secs) = ttl_secs {
            let secs = raw_secs.min(MAX_TUNNEL_TTL_SECS);
            let manager = self.clone();
            let ttl_cancel = cancel;
            tokio::spawn(async move {
                tokio::select! {
                    () = ttl_cancel.cancelled() => {}
                    () = tokio::time::sleep(Duration::from_secs(secs)) => {
                        let _ = manager.events_tx.send(TunnelManagerEvent::Disconnected {
                            id: id.clone(),
                            name,
                            reason: format!("auto-closed after {secs}s TTL"),
                        });
                        manager.stop_silent(&id);
                    }
                }
            });
        }
    }

    fn update_status(
        &self,
        id: &str,
        status: &str,
        public_urls: Option<Vec<String>>,
        last_error: Option<String>,
    ) {
        if let Ok(mut guard) = self.inner.write()
            && let Some(entry) = guard.get_mut(id)
        {
            entry.snapshot.status = status.to_owned();
            if let Some(urls) = public_urls
                && !urls.is_empty()
            {
                entry.snapshot.public_urls = urls;
            }
            entry.snapshot.last_error = last_error;
        }
        self.emit_updated();
    }

    /// Stops a single tunnel by exact ID and broadcasts a `"stopped"` disconnect event.
    pub fn stop(&self, id: &str) -> bool {
        self.stop_inner(id, Some("stopped"))
    }

    fn stop_silent(&self, id: &str) -> bool {
        self.stop_inner(id, None)
    }

    fn stop_inner(&self, id: &str, disconnect_reason: Option<&str>) -> bool {
        let removed = self
            .inner
            .write()
            .ok()
            .and_then(|mut guard| guard.remove(id));
        if let Some(entry) = removed {
            entry.cancel.cancel();
            entry.handle.shutdown();
            if let Some(reason) = disconnect_reason {
                let _ = self.events_tx.send(TunnelManagerEvent::Disconnected {
                    id: entry.snapshot.id.clone(),
                    name: entry.snapshot.name.clone(),
                    reason: reason.to_owned(),
                });
            }
            self.emit_updated();
            true
        } else {
            false
        }
    }

    /// Stops a tunnel matching ID, name, subdomain, or public URL substring.
    pub fn stop_by_query(&self, query: &str) -> Option<ManagedTunnelSnapshot> {
        let q = query.trim().to_ascii_lowercase();
        let target_id = self.inner.read().ok().and_then(|guard| {
            guard
                .values()
                .find(|e| {
                    e.snapshot.id.eq_ignore_ascii_case(&q)
                        || e.snapshot.name.eq_ignore_ascii_case(&q)
                        || e.snapshot.scope_key.eq_ignore_ascii_case(&q)
                        || e.snapshot
                            .public_urls
                            .iter()
                            .any(|u| u.to_ascii_lowercase().contains(&q))
                })
                .map(|e| e.snapshot.id.clone())
        })?;
        let removed = self
            .inner
            .write()
            .ok()
            .and_then(|mut guard| guard.remove(&target_id))?;
        removed.cancel.cancel();
        removed.handle.shutdown();
        let _ = self.events_tx.send(TunnelManagerEvent::Disconnected {
            id: removed.snapshot.id.clone(),
            name: removed.snapshot.name.clone(),
            reason: "stopped".to_owned(),
        });
        self.emit_updated();
        Some(removed.snapshot)
    }

    /// Stops all active managed tunnels cleanly.
    pub fn stop_all(&self) {
        let drained: Vec<ManagedEntry> = self
            .inner
            .write()
            .map(|mut guard| guard.drain().map(|(_, v)| v).collect())
            .unwrap_or_default();
        for entry in drained {
            entry.cancel.cancel();
            entry.handle.shutdown();
            let _ = self.events_tx.send(TunnelManagerEvent::Disconnected {
                id: entry.snapshot.id.clone(),
                name: entry.snapshot.name.clone(),
                reason: "stopped".to_owned(),
            });
        }
        self.emit_updated();
    }

    fn emit_updated(&self) {
        let tunnels = self.list();
        let _ = self.events_tx.send(TunnelManagerEvent::Updated { tunnels });
    }
}

async fn resolve_cloud_region(
    profile: &Profile,
    requested_region: Option<&str>,
    token: &str,
) -> Result<(String, String), String> {
    let client = DiscoveryClient::new()
        .map_err(|e| format!("failed to initialize region discovery client: {e}"))?;
    let requested = requested_region
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(profile.default_region.as_deref());
    let regions = client
        .regions(&profile.server_url, Some(token))
        .await
        .map_err(|e| {
            format!(
                "failed to fetch cloud edge regions from {}: {e}",
                profile.server_url
            )
        })?;

    if regions.is_empty() {
        return Err(format!(
            "no cloud edge regions are currently configured for profile '{}'",
            profile.name
        ));
    }

    if let Some(slug) = requested
        && !slug.eq_ignore_ascii_case("auto")
    {
        let found = regions
            .iter()
            .find(|r| r.slug.eq_ignore_ascii_case(slug))
            .ok_or_else(|| {
                let available = regions
                    .iter()
                    .map(|r| r.slug.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "region '{slug}' was not found for profile '{}' (available: {available})",
                    profile.name
                )
            })?;
        let ws = crate::discovery::normalize_region_ws_url(&found.ws_url)?;
        return Ok((ws, found.slug.clone()));
    }

    if let Some(best) = client.select_best_region(&regions).await {
        let ws = crate::discovery::normalize_region_ws_url(&best.region.ws_url)?;
        return Ok((ws, best.region.slug));
    }

    // If RTT probes failed transiently (e.g. cold TLS or packet drop), fall back to
    // the first healthy advertised region — NEVER to `app.telpora.com/_telpora/connect`.
    if let Some(fallback) = regions
        .iter()
        .find(|r| r.healthy && !r.ws_url.trim().is_empty())
    {
        tracing::warn!(
            region = %fallback.slug,
            "all regional /healthz probes failed; falling back to first healthy region"
        );
        let ws = crate::discovery::normalize_region_ws_url(&fallback.ws_url)?;
        return Ok((ws, fallback.slug.clone()));
    }

    Err(format!(
        "no healthy cloud edge regions are currently reachable for profile '{}'",
        profile.name
    ))
}

/// Maximum tunnel TTL (30 days) to avoid `i64` overflow and Tokio timer panics.
const MAX_TUNNEL_TTL_SECS: u64 = 30 * 24 * 3600;

/// Validates an explicit `edge_url` override so profile credentials cannot be sent to
/// an untrusted third-party host (`RUST-M3`). Permits loopback (`127.0.0.1` / `localhost`
/// / `[::1]`) or hosts matching the profile's server host / parent domain.
fn validate_edge_url_override(profile: &Profile, edge_url: &str) -> Result<(), String> {
    let parsed =
        url::Url::parse(edge_url).map_err(|e| format!("invalid edge_url '{edge_url}': {e}"))?;
    if !matches!(parsed.scheme(), "ws" | "wss") {
        return Err(format!(
            "edge_url must use ws:// or wss:// scheme, got '{}'",
            parsed.scheme()
        ));
    }
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return Err("edge_url must include a host".to_owned());
    };
    let clean_host = host.trim_matches(|c| c == '[' || c == ']');
    if clean_host == "localhost"
        || clean_host == "127.0.0.1"
        || clean_host == "::1"
        || clean_host.ends_with(".localhost")
    {
        return Ok(());
    }
    if parsed.scheme() != "wss" {
        return Err("non-loopback edge_url must use wss://".to_owned());
    }
    let profile_host = url::Url::parse(&profile.server_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default();
    if profile_host.is_empty() {
        return Err("cannot verify edge_url against profile server_url".to_owned());
    }
    let clean_profile_host = profile_host.trim_matches(|c| c == '[' || c == ']');
    // For IP literals, require exact host match (never split IPv4 octets on '.').
    if clean_profile_host.parse::<std::net::IpAddr>().is_ok() {
        if clean_host == clean_profile_host {
            return Ok(());
        }
        return Err(format!(
            "refusing to send profile '{}' credentials to untrusted edge_url host '{host}' (expected '{profile_host}')",
            profile.name
        ));
    }
    // Allow exact host, subdomain of profile_host, or canonical *.ingress.telpora.com / *.telpora.com
    // when profile_host is a telpora.com host (never naive 2-label split on .co.uk / .fly.dev).
    if host == profile_host
        || host.ends_with(&format!(".{profile_host}"))
        || ((profile_host == "telpora.com" || profile_host.ends_with(".telpora.com"))
            && (host == "telpora.com" || host.ends_with(".telpora.com")))
    {
        return Ok(());
    }
    Err(format!(
        "refusing to send profile '{}' credentials to untrusted edge_url host '{host}' (expected '{profile_host}')",
        profile.name
    ))
}

/// Renders a crisp SVG QR code for a public tunnel URL (used by Desktop QR modal).
pub fn render_qr_svg(url: &str) -> Result<String, String> {
    let code = QrCode::new(url.as_bytes()).map_err(|e| format!("failed generating QR: {e}"))?;
    Ok(code
        .render::<svg::Color<'_>>()
        .min_dimensions(220, 220)
        .quiet_zone(false)
        .dark_color(svg::Color("#101010"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

pub fn profile_host_domain(server_url: &str) -> String {
    url::Url::parse(server_url)
        .ok()
        .and_then(|u| {
            u.host_str().map(|h| {
                if h.contains(':') && !h.starts_with('[') {
                    format!("[{h}]")
                } else {
                    h.to_owned()
                }
            })
        })
        .unwrap_or_else(|| "localhost".to_owned())
}

/// Renders a compact terminal QR code for CLI `--qr` output (pure ASCII fallback on
/// legacy Windows console sessions that lack UTF-8 half-block font support).
pub fn render_qr_terminal(url: &str) -> Result<String, String> {
    let code = QrCode::new(url.as_bytes()).map_err(|e| format!("failed generating QR: {e}"))?;
    #[cfg(windows)]
    {
        let modern_term = std::env::var_os("WT_SESSION").is_some()
            || std::env::var_os("TERM").is_some()
            || std::env::var_os("TERM_PROGRAM").is_some()
            || std::env::var_os("ConEmuANSI").is_some();
        if !modern_term {
            return Ok(code
                .render::<char>()
                .quiet_zone(true)
                .module_dimensions(2, 1)
                .dark_color('#')
                .light_color(' ')
                .build());
        }
    }
    Ok(code
        .render::<unicode::Dense1x2>()
        .dark_color(unicode::Dense1x2::Light)
        .light_color(unicode::Dense1x2::Dark)
        .build())
}

#[cfg(test)]
mod batch_c4_tests {
    use super::*;

    #[test]
    fn post_m21_validate_edge_url_override_rejects_public_suffix_and_cross_ipv4_exfil() {
        let fly_profile =
            Profile::new("fly", "https://my-app.fly.dev", Edition::Server, None, None).unwrap();
        assert!(
            validate_edge_url_override(&fly_profile, "wss://evil-app.fly.dev/_telpora/connect")
                .is_err(),
            "Must reject sibling .fly.dev host"
        );
        assert!(
            validate_edge_url_override(&fly_profile, "wss://my-app.fly.dev/_telpora/connect")
                .is_ok()
        );

        let ip_profile =
            Profile::new("ip", "https://203.0.113.10", Edition::Server, None, None).unwrap();
        assert!(
            validate_edge_url_override(&ip_profile, "wss://198.51.113.10/_telpora/connect")
                .is_err(),
            "Must reject different IPv4 sharing last 2 octets"
        );
        assert!(
            validate_edge_url_override(&ip_profile, "wss://203.0.113.10/_telpora/connect").is_ok()
        );

        let cloud_profile = Profile::new(
            "cloud",
            "https://app.telpora.com",
            Edition::Cloud,
            None,
            Some("auto".into()),
        )
        .unwrap();
        assert!(
            validate_edge_url_override(
                &cloud_profile,
                "wss://us-east.ingress.telpora.com/_telpora/connect"
            )
            .is_ok()
        );
        assert!(
            validate_edge_url_override(&cloud_profile, "wss://evil.com/_telpora/connect").is_err()
        );
    }
}
