//! Ring-buffer live HTTP/WS/SSE inspector, mid-flight Breakpoints, Local Mocks,
//! Request/Response Diff, Edit & Replay, 7 Exporters, and mandatory AI output hygiene.

pub mod breakpoints;
pub mod diff;
pub mod export;
pub mod mocks;

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, RwLock};
use std::time::Instant;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::decoder::{DecodedWebhook, DecoderRegistry};
use crate::inspector::breakpoints::{
    BreakpointManager, BreakpointResolution, BreakpointRule, PausedRequest,
};
use crate::inspector::diff::{EntryDiffResult, diff_entries};
pub use crate::inspector::export::{
    SENSITIVE_AI_HEADERS, export_entry, frame_untrusted_data, is_sensitive_header,
    redact_body_secrets, redact_headers, to_ai_markdown, to_curl, to_fetch, to_har, to_httpie,
    to_pest_test, to_rust_reqwest,
};
use crate::inspector::mocks::{MockManager, MockRule};
use crate::{Error, Result};

/// Default ring-buffer capacity for captured traffic exchanges.
pub const DEFAULT_INSPECTOR_CAPACITY: usize = 500;
/// Maximum request or response body bytes retained per captured exchange (256 KiB).
pub const MAX_CAPTURED_BODY_BYTES: usize = 256 * 1024;

/// Protocol kind of a captured inspector exchange.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrafficKind {
    #[default]
    Http,
    WebSocket,
    Sse,
}

/// Direction of a captured WebSocket frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WsDirection {
    ClientToServer,
    ServerToClient,
}

/// A single captured WebSocket frame attached to a WebSocket exchange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WsFrameRecord {
    pub seq: u64,
    pub direction: WsDirection,
    pub opcode: String,
    pub payload_preview: String,
    pub size_bytes: usize,
    pub timestamp_unix_ms: i64,
}

/// A single captured Server-Sent Event attached to an SSE exchange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SseEventRecord {
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub data: String,
    pub timestamp_unix_ms: i64,
}

/// Configurable exclusions so large binary/media payloads are skipped cleanly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkipBodyLogConfig {
    #[serde(default = "default_max_body_bytes")]
    pub max_body_bytes: usize,
    #[serde(default = "default_skip_content_types")]
    pub skip_content_types: Vec<String>,
    #[serde(default)]
    pub skip_path_prefixes: Vec<String>,
}

fn default_max_body_bytes() -> usize {
    MAX_CAPTURED_BODY_BYTES
}

fn default_skip_content_types() -> Vec<String> {
    vec![
        "image/".to_owned(),
        "video/".to_owned(),
        "audio/".to_owned(),
        "font/".to_owned(),
        "application/octet-stream".to_owned(),
    ]
}

impl Default for SkipBodyLogConfig {
    fn default() -> Self {
        Self {
            max_body_bytes: default_max_body_bytes(),
            skip_content_types: default_skip_content_types(),
            skip_path_prefixes: Vec::new(),
        }
    }
}

impl SkipBodyLogConfig {
    /// Returns `true` when body capture should be omitted for `(path, headers)`.
    #[must_use]
    pub fn should_skip(&self, path: &str, headers: &[(String, String)]) -> bool {
        if self
            .skip_path_prefixes
            .iter()
            .any(|prefix| !prefix.is_empty() && path.starts_with(prefix))
        {
            return true;
        }
        if let Some((_, ct)) = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            let ct_lower = ct.to_ascii_lowercase();
            if self
                .skip_content_types
                .iter()
                .any(|skip| ct_lower.starts_with(&skip.to_ascii_lowercase()))
            {
                return true;
            }
        }
        false
    }
}

/// Phase in which the local forwarder applied a proxy rewrite (`D32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyRewritePhase {
    Request,
    Response,
}

/// Target element mutated by the local forwarder (`D32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyRewriteTarget {
    Header,
    Body,
}

/// Change-only provenance record for a single local proxy rewrite (`D32`).
/// Never emitted for unchanged/no-op headers so Inspector payloads stay lean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyRewriteRecord {
    pub phase: ProxyRewritePhase,
    pub target: ProxyRewriteTarget,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewritten: Option<String>,
    pub reason: String,
}

/// A single captured HTTP/WS/SSE exchange stored in the inspector ring buffer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedExchange {
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<Uuid>,
    pub route_id: String,
    #[serde(default)]
    pub scope_key: String,
    #[serde(default)]
    pub kind: TrafficKind,
    pub client_ip: String,
    pub timestamp_unix_ms: i64,
    pub duration_ms: u64,
    pub method: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub request_headers: Vec<(String, String)>,
    pub request_body: Vec<u8>,
    pub status: u16,
    pub response_headers: Vec<(String, String)>,
    pub response_body: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoded_webhook: Option<DecodedWebhook>,
    #[serde(default)]
    pub mocked: bool,
    #[serde(default)]
    pub intercepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakpoint_rule: Option<String>,
    #[serde(default)]
    pub ws_frames: Vec<WsFrameRecord>,
    #[serde(default)]
    pub sse_events: Vec<SseEventRecord>,
    /// Change-only list of request/response mutations performed by Telpora's local forwarder (`D32`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxy_rewrites: Vec<ProxyRewriteRecord>,
}

impl CapturedExchange {
    /// Returns the effective tunnel scope key (falling back to `route_id`).
    #[must_use]
    pub fn effective_scope(&self) -> &str {
        if self.scope_key.trim().is_empty() {
            &self.route_id
        } else {
            &self.scope_key
        }
    }

    /// Produces an AI-safe view with sensitive headers stripped, body secrets redacted,
    /// and payloads framed as untrusted data.
    #[must_use]
    pub fn for_ai(&self) -> SanitizedExchangeForAi {
        let req_text = String::from_utf8_lossy(&self.request_body);
        let resp_text = String::from_utf8_lossy(&self.response_body);
        SanitizedExchangeForAi {
            id: self.id,
            trace_id: self.trace_id,
            route_id: self.route_id.clone(),
            timestamp_unix_ms: self.timestamp_unix_ms,
            duration_ms: self.duration_ms,
            method: self.method.clone(),
            path: self.path.clone(),
            host: self.host.clone(),
            request_headers: redact_headers(&self.request_headers),
            request_body_framed: frame_untrusted_data("http_request_body", &req_text),
            status: self.status,
            response_headers: redact_headers(&self.response_headers),
            response_body_framed: frame_untrusted_data("http_response_body", &resp_text),
            decoded_webhook: self.decoded_webhook.clone(),
        }
    }
}

/// Redacted, untrusted-data-framed representation of a [`CapturedExchange`] safe for AI agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SanitizedExchangeForAi {
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<Uuid>,
    pub route_id: String,
    pub timestamp_unix_ms: i64,
    pub duration_ms: u64,
    pub method: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub request_headers: Vec<(String, String)>,
    pub request_body_framed: String,
    pub status: u16,
    pub response_headers: Vec<(String, String)>,
    pub response_body_framed: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoded_webhook: Option<DecodedWebhook>,
}

/// Rich live event pushed over `telporad` `/v1/events` and `/_inspector/api/events` WebSockets.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InspectorEvent {
    EntryRecorded {
        entry: Box<CapturedExchange>,
    },
    EntryUpdated {
        entry: Box<CapturedExchange>,
    },
    WsFrame {
        entry_id: Uuid,
        frame: WsFrameRecord,
    },
    SseEvent {
        entry_id: Uuid,
        event: SseEventRecord,
    },
    BreakpointHit {
        paused: Box<PausedRequest>,
    },
    BreakpointResolved {
        pause_id: String,
    },
    RulesChanged,
    Cleared {
        tunnel: Option<String>,
    },
    CapturePausedChanged {
        paused_scopes: Vec<String>,
    },
}

/// Filter parameters for querying captured traffic entries.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntryFilter {
    #[serde(default)]
    pub tunnel: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub status_min: Option<u16>,
    #[serde(default)]
    pub status_max: Option<u16>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Aggregate traffic counters exposed by `/v1/inspector/stats`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrafficStats {
    pub total_entries: usize,
    pub errors_4xx: usize,
    pub errors_5xx: usize,
    pub ws_entries: usize,
    pub sse_entries: usize,
    pub mocked_entries: usize,
    pub avg_duration_ms: u64,
    pub paused_breakpoints: usize,
    #[serde(default = "default_true_stat")]
    pub breakpoints_global_enabled: bool,
}

fn default_true_stat() -> bool {
    true
}

/// Payload for replaying a captured or synthetic HTTP request with modified fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayModifiedPayload {
    #[serde(default)]
    pub parent_entry_id: Option<Uuid>,
    pub target_base_url: String,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: Vec<u8>,
}

struct InspectorInner {
    capacity: usize,
    entries: VecDeque<CapturedExchange>,
    decoders: DecoderRegistry,
    skip_body: SkipBodyLogConfig,
    paused_scopes: HashSet<String>,
}

/// Thread-safe, bounded ring-buffer HTTP/WS/SSE inspector with Breakpoints, Local Mocks,
/// Diff, Edit & Replay, 7 Exporters, live broadcast, and mandatory AI output hygiene.
#[derive(Clone)]
pub struct Inspector {
    inner: Arc<RwLock<InspectorInner>>,
    legacy_events: broadcast::Sender<CapturedExchange>,
    rich_events: broadcast::Sender<InspectorEvent>,
    breakpoints: BreakpointManager,
    mocks: MockManager,
    http: reqwest::Client,
}

impl Inspector {
    /// Creates an inspector with all 16 built-in TOML decoders and the given ring-buffer capacity.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self::with_decoders(capacity, DecoderRegistry::with_builtins())
    }

    /// Creates an inspector with a custom [`DecoderRegistry`] and ring-buffer capacity.
    #[must_use]
    pub fn with_decoders(capacity: usize, decoders: DecoderRegistry) -> Self {
        Self::with_config(capacity, SkipBodyLogConfig::default(), decoders)
    }

    /// Creates an inspector with full [`SkipBodyLogConfig`] and [`DecoderRegistry`].
    #[must_use]
    pub fn with_config(
        capacity: usize,
        skip_body: SkipBodyLogConfig,
        decoders: DecoderRegistry,
    ) -> Self {
        let cap = capacity.max(1);
        let (legacy_events, _) = broadcast::channel(256);
        let (rich_events, _) = broadcast::channel(512);
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self {
            inner: Arc::new(RwLock::new(InspectorInner {
                capacity: cap,
                entries: VecDeque::with_capacity(cap.min(1024)),
                decoders,
                skip_body,
                paused_scopes: HashSet::new(),
            })),
            legacy_events,
            rich_events,
            breakpoints: BreakpointManager::default(),
            mocks: MockManager::default(),
            http,
        }
    }

    /// Accesses the attached mid-flight [`BreakpointManager`].
    #[must_use]
    pub fn breakpoints(&self) -> &BreakpointManager {
        &self.breakpoints
    }

    /// Accesses the attached [`MockManager`].
    #[must_use]
    pub fn mocks(&self) -> &MockManager {
        &self.mocks
    }

    /// Hot-reloads the active [`DecoderRegistry`].
    pub fn reload_decoders(&self, decoders: DecoderRegistry) {
        if let Ok(mut guard) = self.inner.write() {
            guard.decoders = decoders;
        }
    }

    /// Returns a cloned snapshot of the active [`DecoderRegistry`].
    #[must_use]
    pub fn decoders(&self) -> DecoderRegistry {
        self.inner
            .read()
            .map(|g| g.decoders.clone())
            .unwrap_or_else(|_| DecoderRegistry::with_builtins())
    }

    /// Pauses or resumes traffic recording for a tunnel `scope_key` (`*` pauses all).
    pub fn set_capture_paused(&self, scope_key: &str, paused: bool) -> Vec<String> {
        let key = scope_key.trim().to_owned();
        let list = if let Ok(mut guard) = self.inner.write() {
            if paused {
                guard.paused_scopes.insert(key);
            } else {
                guard.paused_scopes.remove(&key);
            }
            let mut v: Vec<String> = guard.paused_scopes.iter().cloned().collect();
            v.sort();
            v
        } else {
            Vec::new()
        };
        let _ = self.rich_events.send(InspectorEvent::CapturePausedChanged {
            paused_scopes: list.clone(),
        });
        list
    }

    /// Returns `true` if capture is currently paused for `scope_key` or `route_id`.
    #[must_use]
    pub fn is_capture_paused(&self, route_id: &str, scope_key: &str) -> bool {
        self.inner.read().is_ok_and(|g| {
            g.paused_scopes.contains("*")
                || g.paused_scopes.contains(route_id)
                || (!scope_key.is_empty() && g.paused_scopes.contains(scope_key))
        })
    }

    /// Lists all currently capture-paused scope keys.
    #[must_use]
    pub fn list_paused_capture_scopes(&self) -> Vec<String> {
        self.inner
            .read()
            .map(|g| {
                let mut v: Vec<String> = g.paused_scopes.iter().cloned().collect();
                v.sort();
                v
            })
            .unwrap_or_default()
    }

    /// Emits a `BreakpointHit` push event to all subscribers.
    pub fn emit_breakpoint_hit(&self, paused: PausedRequest) {
        let _ = self.rich_events.send(InspectorEvent::BreakpointHit {
            paused: Box::new(paused),
        });
    }

    /// Emits a `BreakpointResolved` push event to all subscribers.
    pub fn emit_breakpoint_resolved(&self, pause_id: String) {
        let _ = self
            .rich_events
            .send(InspectorEvent::BreakpointResolved { pause_id });
    }

    /// Emits a `RulesChanged` push event when hit counters or one-shot rules update.
    pub fn emit_rules_changed(&self) {
        let _ = self.rich_events.send(InspectorEvent::RulesChanged);
    }

    /// Hydrates persisted traffic entries during daemon startup.
    pub fn hydrate_entries(&self, entries: Vec<CapturedExchange>) {
        if let Ok(mut guard) = self.inner.write() {
            for entry in entries {
                if guard.entries.len() >= guard.capacity {
                    guard.entries.pop_front();
                }
                guard.entries.push_back(entry);
            }
        }
    }

    /// Exports up to `limit` most-recent entries oldest-first for state persistence.
    #[must_use]
    pub fn export_recent_entries(&self, limit: usize) -> Vec<CapturedExchange> {
        let Ok(guard) = self.inner.read() else {
            return Vec::new();
        };
        let skip = guard.entries.len().saturating_sub(limit);
        guard.entries.iter().skip(skip).cloned().collect()
    }

    /// Records a captured exchange, enforcing `SkipBodyLogConfig`, capture-pause state,
    /// decoder matching, and bounded ring-buffer eviction.
    pub fn record(&self, mut exchange: CapturedExchange) {
        if self.is_capture_paused(&exchange.route_id, &exchange.scope_key) {
            return;
        }
        if exchange.scope_key.is_empty() {
            exchange.scope_key = exchange.route_id.clone();
        }

        if let Ok(mut guard) = self.inner.write() {
            let max_bytes = guard.skip_body.max_body_bytes.min(MAX_CAPTURED_BODY_BYTES);
            if guard
                .skip_body
                .should_skip(&exchange.path, &exchange.request_headers)
            {
                exchange.request_body.clear();
            } else if exchange.request_body.len() > max_bytes {
                exchange.request_body.truncate(max_bytes);
            }

            if guard
                .skip_body
                .should_skip(&exchange.path, &exchange.response_headers)
            {
                exchange.response_body.clear();
            } else if exchange.response_body.len() > max_bytes {
                exchange.response_body.truncate(max_bytes);
            }

            if exchange.decoded_webhook.is_none() {
                exchange.decoded_webhook = guard.decoders.decode_with_path(
                    &exchange.path,
                    &exchange.request_headers,
                    &exchange.request_body,
                );
            }
            if guard.entries.len() >= guard.capacity {
                guard.entries.pop_front();
            }
            guard.entries.push_back(exchange.clone());
        }

        let _ = self.legacy_events.send(exchange.clone());
        let _ = self.rich_events.send(InspectorEvent::EntryRecorded {
            entry: Box::new(exchange),
        });
    }

    /// Mutates an existing exchange in-place (e.g., completing status/duration on streaming responses).
    pub fn update_entry<F>(&self, id: Uuid, mutator: F)
    where
        F: FnOnce(&mut CapturedExchange),
    {
        let updated = if let Ok(mut guard) = self.inner.write() {
            if let Some(entry) = guard.entries.iter_mut().find(|e| e.id == id) {
                mutator(entry);
                Some(entry.clone())
            } else {
                None
            }
        } else {
            None
        };
        if let Some(entry) = updated {
            let _ = self.rich_events.send(InspectorEvent::EntryUpdated {
                entry: Box::new(entry),
            });
        }
    }

    /// Appends a WebSocket frame to a captured WS exchange and broadcasts it live.
    pub fn push_ws_frame(&self, entry_id: Uuid, frame: WsFrameRecord) {
        if let Ok(mut guard) = self.inner.write()
            && let Some(entry) = guard.entries.iter_mut().find(|e| e.id == entry_id)
            && entry.ws_frames.len() < 500
        {
            entry.ws_frames.push(frame.clone());
        }
        let _ = self
            .rich_events
            .send(InspectorEvent::WsFrame { entry_id, frame });
    }

    /// Appends a Server-Sent Event to a captured SSE exchange and broadcasts it live.
    pub fn push_sse_event(&self, entry_id: Uuid, event: SseEventRecord) {
        if let Ok(mut guard) = self.inner.write()
            && let Some(entry) = guard.entries.iter_mut().find(|e| e.id == entry_id)
            && entry.sse_events.len() < 1000
        {
            entry.sse_events.push(event.clone());
        }
        let _ = self
            .rich_events
            .send(InspectorEvent::SseEvent { entry_id, event });
    }

    /// Returns all captured exchanges newest-first.
    #[must_use]
    pub fn list(&self) -> Vec<CapturedExchange> {
        let Ok(guard) = self.inner.read() else {
            return Vec::new();
        };
        guard.entries.iter().rev().cloned().collect()
    }

    /// Returns filtered captured exchanges newest-first.
    #[must_use]
    pub fn list_filtered(&self, filter: &EntryFilter) -> Vec<CapturedExchange> {
        let Ok(guard) = self.inner.read() else {
            return Vec::new();
        };
        let search_lower = filter.search.as_deref().map(str::to_ascii_lowercase);
        let iter = guard.entries.iter().rev().filter(|e| {
            if let Some(ref tunnel) = filter.tunnel {
                let t = tunnel.trim();
                if !t.is_empty() && e.effective_scope() != t && e.route_id != t {
                    return false;
                }
            }
            if let Some(ref method) = filter.method {
                let m = method.trim();
                if !m.is_empty() && !e.method.eq_ignore_ascii_case(m) {
                    return false;
                }
            }
            if let Some(min) = filter.status_min
                && e.status < min
            {
                return false;
            }
            if let Some(max) = filter.status_max
                && e.status > max
            {
                return false;
            }
            if let Some(ref prov) = filter.provider {
                let p = prov.trim();
                if !p.is_empty()
                    && e.decoded_webhook
                        .as_ref()
                        .is_none_or(|d| !d.provider.eq_ignore_ascii_case(p))
                {
                    return false;
                }
            }
            if let Some(ref q) = search_lower
                && !q.is_empty()
            {
                let in_path = e.path.to_ascii_lowercase().contains(q);
                let in_host = e
                    .host
                    .as_deref()
                    .is_some_and(|h| h.to_ascii_lowercase().contains(q));
                let in_req = String::from_utf8_lossy(&e.request_body)
                    .to_ascii_lowercase()
                    .contains(q);
                let in_resp = String::from_utf8_lossy(&e.response_body)
                    .to_ascii_lowercase()
                    .contains(q);
                if !in_path && !in_host && !in_req && !in_resp {
                    return false;
                }
            }
            true
        });

        match filter.limit {
            Some(limit) => iter.take(limit).cloned().collect(),
            None => iter.cloned().collect(),
        }
    }

    /// Computes live aggregate statistics across captured entries.
    #[must_use]
    pub fn stats(&self) -> TrafficStats {
        let Ok(guard) = self.inner.read() else {
            return TrafficStats::default();
        };
        let total = guard.entries.len();
        let mut errors_4xx = 0usize;
        let mut errors_5xx = 0usize;
        let mut ws_entries = 0usize;
        let mut sse_entries = 0usize;
        let mut mocked_entries = 0usize;
        let mut total_dur = 0u64;
        for e in &guard.entries {
            if (400..500).contains(&e.status) {
                errors_4xx += 1;
            } else if e.status >= 500 {
                errors_5xx += 1;
            }
            match e.kind {
                TrafficKind::WebSocket => ws_entries += 1,
                TrafficKind::Sse => sse_entries += 1,
                TrafficKind::Http => {}
            }
            if e.mocked {
                mocked_entries += 1;
            }
            total_dur = total_dur.saturating_add(e.duration_ms);
        }
        let avg_duration_ms = if total == 0 {
            0
        } else {
            total_dur / u64::try_from(total).unwrap_or(1)
        };
        TrafficStats {
            total_entries: total,
            errors_4xx,
            errors_5xx,
            ws_entries,
            sse_entries,
            mocked_entries,
            avg_duration_ms,
            paused_breakpoints: self.breakpoints.list_paused().len(),
            breakpoints_global_enabled: self.breakpoints.is_global_enabled(),
        }
    }

    /// Looks up a single captured exchange by ID.
    #[must_use]
    pub fn get(&self, id: Uuid) -> Option<CapturedExchange> {
        let Ok(guard) = self.inner.read() else {
            return None;
        };
        guard.entries.iter().find(|e| e.id == id).cloned()
    }

    /// Clears all captured exchanges from the ring buffer.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.write() {
            guard.entries.clear();
        }
        let _ = self
            .rich_events
            .send(InspectorEvent::Cleared { tunnel: None });
    }

    /// Clears captured exchanges belonging only to a specific tunnel `scope_key` / `route_id`.
    pub fn clear_tunnel(&self, scope: &str) {
        if let Ok(mut guard) = self.inner.write() {
            guard
                .entries
                .retain(|e| e.effective_scope() != scope && e.route_id != scope);
        }
        let _ = self.rich_events.send(InspectorEvent::Cleared {
            tunnel: Some(scope.to_owned()),
        });
    }

    /// Subscribes to live newly-recorded HTTP exchanges (backwards-compatible channel).
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<CapturedExchange> {
        self.legacy_events.subscribe()
    }

    /// Subscribes to rich [`InspectorEvent`] push notifications (entries, WS/SSE, breakpoints).
    #[must_use]
    pub fn subscribe_events(&self) -> broadcast::Receiver<InspectorEvent> {
        self.rich_events.subscribe()
    }

    /// Computes a structured diff between two captured entries by ID.
    pub fn diff(&self, left_id: Uuid, right_id: Uuid) -> Result<EntryDiffResult> {
        let left = self
            .get(left_id)
            .ok_or_else(|| Error::Inspector(format!("left entry '{left_id}' not found")))?;
        let right = self
            .get(right_id)
            .ok_or_else(|| Error::Inspector(format!("right entry '{right_id}' not found")))?;
        Ok(diff_entries(&left, &right))
    }

    /// Replays a previously captured HTTP exchange against `target_base_url`
    /// (e.g. `http://127.0.0.1:3000`) and records the resulting exchange.
    pub async fn replay(&self, id: Uuid, target_base_url: &str) -> Result<CapturedExchange> {
        let original = self
            .get(id)
            .ok_or_else(|| Error::Inspector(format!("captured request '{id}' not found")))?;

        self.replay_modified(ReplayModifiedPayload {
            parent_entry_id: Some(id),
            target_base_url: target_base_url.to_owned(),
            method: original.method,
            path: original.path,
            headers: original.request_headers,
            body: original.request_body,
        })
        .await
    }

    /// Replays an HTTP request with custom modified method, path, headers, or body.
    pub async fn replay_modified(
        &self,
        payload: ReplayModifiedPayload,
    ) -> Result<CapturedExchange> {
        let parent = payload.parent_entry_id.and_then(|id| self.get(id));

        let safe_base = validate_loopback_replay_base(&payload.target_base_url)?;
        let raw_path = payload.path.trim();
        let path = if raw_path.is_empty() {
            "/".to_owned()
        } else if raw_path.starts_with('/') {
            raw_path.to_owned()
        } else {
            format!("/{raw_path}")
        };
        if path.starts_with("//")
            || path.starts_with("/\\")
            || path.contains('\r')
            || path.contains('\n')
            || path.contains('\0')
        {
            return Err(Error::Inspector(
                "invalid replay path: must be a relative origin-form path".into(),
            ));
        }
        let url = format!("{safe_base}{path}");

        let method = reqwest::Method::from_bytes(payload.method.as_bytes())
            .map_err(|e| Error::Inspector(format!("invalid HTTP method: {e}")))?;

        let mut req_builder = self.http.request(method, &url);
        for (name, value) in &payload.headers {
            if is_hop_by_hop_or_host(name) {
                continue;
            }
            req_builder = req_builder.header(name, value);
        }
        if !payload.body.is_empty() {
            req_builder = req_builder.body(payload.body.clone());
        }

        let started = Instant::now();
        let resp = req_builder.send().await?;
        let status = resp.status().as_u16();
        let response_headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    v.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let response_body = resp.bytes().await?.to_vec();
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

        let route_id = parent.as_ref().map_or_else(
            || "replay:custom".to_owned(),
            |p| format!("replay:{}", p.route_id),
        );
        let scope_key = parent
            .as_ref()
            .map_or_else(|| route_id.clone(), |p| p.effective_scope().to_owned());

        let replayed = CapturedExchange {
            id: Uuid::new_v4(),
            trace_id: parent.as_ref().and_then(|p| p.trace_id),
            route_id,
            scope_key,
            kind: TrafficKind::Http,
            client_ip: "127.0.0.1".into(),
            timestamp_unix_ms: now_unix_ms(),
            duration_ms,
            method: payload.method,
            path,
            host: parent.and_then(|p| p.host),
            request_headers: payload.headers,
            request_body: payload.body,
            status,
            response_headers,
            response_body,
            decoded_webhook: None,
            mocked: false,
            intercepted: false,
            breakpoint_rule: None,
            ws_frames: Vec::new(),
            sse_events: Vec::new(),
            proxy_rewrites: Vec::new(),
        };

        self.record(replayed.clone());
        Ok(replayed)
    }

    /// Builds an Axum router exposing the full local Inspector HTTP + WebSocket API:
    /// - `GET /_inspector/api/events` (live WebSocket push stream)
    /// - `GET/DELETE /_inspector/api/requests`
    /// - `GET /_inspector/api/requests/{id}`
    /// - `POST /_inspector/api/requests/{id}/replay`
    /// - `GET /_inspector/api/requests/{id}/export?format=curl|httpie|fetch|har|pest|reqwest|ai`
    /// - `POST /_inspector/api/replay`, `POST /_inspector/api/replay/{id}`, `POST /_inspector/api/replay-modified`
    /// - `POST /_inspector/api/diff`
    /// - `GET/POST /_inspector/api/capture`
    /// - `GET /_inspector/api/stats`
    /// - `GET/POST /_inspector/api/breakpoints`, `DELETE /_inspector/api/breakpoints/{id}`
    /// - `GET /_inspector/api/breakpoints/paused`, `POST /_inspector/api/breakpoints/paused/{id}/resolve`
    /// - `GET/POST /_inspector/api/mocks`, `DELETE /_inspector/api/mocks/{id}`
    pub fn router(&self, default_replay_target: Option<String>) -> Router {
        let state = ApiState {
            inspector: self.clone(),
            default_replay_target,
        };
        Router::new()
            .route("/_inspector/api/events", get(api_events_ws))
            .route(
                "/_inspector/api/requests",
                get(api_list_requests).delete(api_clear),
            )
            .route("/_inspector/api/requests/{id}", get(api_get_request))
            .route(
                "/_inspector/api/requests/{id}/replay",
                post(api_replay_path),
            )
            .route("/_inspector/api/requests/{id}/export", get(api_export))
            .route("/_inspector/api/replay", post(api_replay_body))
            .route("/_inspector/api/replay/{id}", post(api_replay_path))
            .route("/_inspector/api/replay-modified", post(api_replay_modified))
            .route("/_inspector/api/diff", post(api_diff))
            .route(
                "/_inspector/api/capture",
                get(api_capture_list).post(api_capture_toggle),
            )
            .route("/_inspector/api/stats", get(api_stats))
            .route(
                "/_inspector/api/breakpoints",
                get(api_bp_list).post(api_bp_upsert),
            )
            .route(
                "/_inspector/api/breakpoints/status",
                get(api_bp_status_get).put(api_bp_status_set),
            )
            .route("/_inspector/api/breakpoints/preview", post(api_bp_preview))
            .route(
                "/_inspector/api/breakpoints/{id}/reset-hits",
                post(api_bp_reset_hits),
            )
            .route("/_inspector/api/breakpoints/{id}", delete(api_bp_delete))
            .route("/_inspector/api/breakpoints/paused", get(api_bp_paused))
            .route(
                "/_inspector/api/breakpoints/paused/resolve-all",
                post(api_bp_resolve_all),
            )
            .route(
                "/_inspector/api/breakpoints/paused/{id}/resolve",
                post(api_bp_resolve),
            )
            .route(
                "/_inspector/api/mocks",
                get(api_mock_list).post(api_mock_upsert),
            )
            .route("/_inspector/api/mocks/{id}", delete(api_mock_delete))
            .route("/_inspector/api/clear", post(api_clear))
            .layer(axum::middleware::from_fn(enforce_local_inspector_origin))
            .with_state(state)
    }
}

/// Validates that a replay base URL strictly targets loopback (`127.0.0.1` / `localhost` / `[::1]`)
/// over `http://` or `https://` with no embedded credentials (`RUST-C4`).
fn validate_loopback_replay_base(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let parsed = url::Url::parse(trimmed)
        .map_err(|e| Error::Inspector(format!("invalid replay target URL '{raw}': {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Error::Inspector(format!(
            "replay target scheme '{}' not allowed (must be http or https)",
            parsed.scheme()
        )));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::Inspector(
            "replay target URL must not contain embedded credentials".into(),
        ));
    }
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return Err(Error::Inspector("replay target URL is missing host".into()));
    };
    let clean_host = host.trim_matches(|c| c == '[' || c == ']');
    if clean_host != "127.0.0.1"
        && clean_host != "localhost"
        && clean_host != "::1"
        && !clean_host.ends_with(".localhost")
    {
        return Err(Error::Inspector(format!(
            "replay target host '{host}' blocked: Inspector replay is restricted to loopback addresses"
        )));
    }
    if let Some(port) = parsed.port_or_known_default()
        && crate::mcp::is_hard_blocked_port(port)
    {
        return Err(Error::Inspector(format!(
            "replay target port {port} blocked: Inspector replay refuses sensitive local infrastructure ports"
        )));
    }
    let port_suffix = parsed.port().map_or_else(String::new, |p| format!(":{p}"));
    let formatted_host = if clean_host.contains(':') {
        format!("[{clean_host}]")
    } else {
        clean_host.to_owned()
    };
    Ok(format!(
        "{}://{}{}",
        parsed.scheme(),
        formatted_host,
        port_suffix
    ))
}

fn is_loopback_host_header(raw: &str) -> bool {
    let trimmed = raw.trim().to_ascii_lowercase();
    let host = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        trimmed.split(':').next().unwrap_or("")
    };
    host == "127.0.0.1" || host == "localhost" || host == "::1" || host.ends_with(".localhost")
}

fn origin_matches_host(origin_raw: &str, host_header: Option<&str>) -> bool {
    let Ok(parsed) = url::Url::parse(origin_raw.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(origin_host) = parsed.host_str() else {
        return false;
    };
    if !is_loopback_host_header(origin_host) {
        return false;
    }
    // Enforce exact host:port match against the Host header so cross-port localhost pages
    // (e.g. http://127.0.0.1:3000 -> ws://127.0.0.1:4040) cannot hijack Inspector (POST-C6).
    let Some(host_hdr) = host_header else {
        return false;
    };
    let origin_authority = match parsed.port() {
        Some(p) => format!("{origin_host}:{p}"),
        None => origin_host.to_owned(),
    };
    origin_authority.eq_ignore_ascii_case(host_hdr.trim())
}

/// Blocks cross-site & cross-port WebSocket hijacking (CSWSH), DNS rebinding, and cross-site
/// browser requests against `/_inspector/api/*` (`RUST-C4`, `POST-C6`).
async fn enforce_local_inspector_origin(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let host_str = match req.headers().get(axum::http::header::HOST) {
        Some(raw) => match raw.to_str() {
            Ok(s) if is_loopback_host_header(s) => Some(s),
            _ => {
                return (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "error": "non-loopback Host header rejected" })),
                )
                    .into_response();
            }
        },
        None => None,
    };

    if let Some(raw_origin) = req.headers().get(axum::http::header::ORIGIN) {
        let ok = raw_origin
            .to_str()
            .is_ok_and(|o| origin_matches_host(o, host_str));
        if !ok {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": "cross-origin Inspector access rejected" })),
            )
                .into_response();
        }
    }

    if let Some(fetch_site) = req.headers().get("sec-fetch-site") {
        let bad_site = match fetch_site.to_str() {
            Ok(s) => {
                let is_ws = req
                    .headers()
                    .get(axum::http::header::UPGRADE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|u| u.eq_ignore_ascii_case("websocket"));
                if is_ws {
                    !s.eq_ignore_ascii_case("same-origin") && !s.eq_ignore_ascii_case("none")
                } else {
                    s.eq_ignore_ascii_case("cross-site")
                }
            }
            Err(_) => true,
        };
        if bad_site {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": "cross-site Inspector request rejected" })),
            )
                .into_response();
        }
    }

    next.run(req).await
}

#[derive(Clone)]
struct ApiState {
    inspector: Inspector,
    default_replay_target: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ReplayRequestBody {
    id: Uuid,
    #[serde(default)]
    target: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ReplayOptionalTarget {
    #[serde(default)]
    target: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ExportQuery {
    #[serde(default = "default_export_format")]
    format: String,
}

fn default_export_format() -> String {
    "curl".to_owned()
}

#[derive(Debug, Deserialize)]
struct DiffBody {
    left_id: Uuid,
    right_id: Uuid,
}

#[derive(Debug, Deserialize)]
struct CaptureToggleBody {
    scope_key: String,
    paused: bool,
}

#[derive(Debug, Deserialize)]
struct ResolveBpBody {
    resolution: BreakpointResolution,
}

async fn api_events_ws(ws: WebSocketUpgrade, State(state): State<ApiState>) -> Response {
    ws.on_upgrade(move |socket| handle_inspector_ws(socket, state.inspector))
}

async fn handle_inspector_ws(mut socket: WebSocket, inspector: Inspector) {
    let mut rx = inspector.subscribe_events();
    loop {
        let evt = match rx.recv().await {
            Ok(evt) => evt,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
        };
        if let Ok(text) = serde_json::to_string(&evt)
            && socket.send(Message::Text(text.into())).await.is_err()
        {
            break;
        }
    }
}

async fn api_list_requests(
    State(state): State<ApiState>,
    Query(filter): Query<EntryFilter>,
) -> Json<Vec<CapturedExchange>> {
    Json(state.inspector.list_filtered(&filter))
}

async fn api_get_request(State(state): State<ApiState>, Path(id): Path<Uuid>) -> Response {
    match state.inspector.get(id) {
        Some(ex) => Json(ex).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not found"})),
        )
            .into_response(),
    }
}

async fn api_export(
    State(state): State<ApiState>,
    Path(id): Path<Uuid>,
    Query(q): Query<ExportQuery>,
) -> Response {
    let Some(entry) = state.inspector.get(id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "not found"})),
        )
            .into_response();
    };
    match export_entry(&entry, &q.format) {
        Ok((content_type, body)) => Json(serde_json::json!({
            "content_type": content_type,
            "body": body,
        }))
        .into_response(),
        Err(msg) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": msg})),
        )
            .into_response(),
    }
}

async fn api_replay_body(
    State(state): State<ApiState>,
    Json(req): Json<ReplayRequestBody>,
) -> Response {
    let Some(target) = req.target.or(state.default_replay_target) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "missing replay target"})),
        )
            .into_response();
    };
    match state.inspector.replay(req.id, &target).await {
        Ok(ex) => Json(ex).into_response(),
        Err(Error::Inspector(msg)) if msg.contains("not found") => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": msg})),
        )
            .into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

async fn api_replay_path(
    State(state): State<ApiState>,
    Path(id): Path<Uuid>,
    body: Option<Json<ReplayOptionalTarget>>,
) -> Response {
    let target = body
        .and_then(|Json(b)| b.target)
        .or(state.default_replay_target);
    let Some(target) = target else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "missing replay target"})),
        )
            .into_response();
    };
    match state.inspector.replay(id, &target).await {
        Ok(ex) => Json(ex).into_response(),
        Err(Error::Inspector(msg)) if msg.contains("not found") => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": msg})),
        )
            .into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

async fn api_replay_modified(
    State(state): State<ApiState>,
    Json(mut payload): Json<ReplayModifiedPayload>,
) -> Response {
    if payload.target_base_url.trim().is_empty() {
        if let Some(default) = state.default_replay_target {
            payload.target_base_url = default;
        } else {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "missing target_base_url"})),
            )
                .into_response();
        }
    }
    match state.inspector.replay_modified(payload).await {
        Ok(ex) => Json(ex).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

async fn api_diff(State(state): State<ApiState>, Json(body): Json<DiffBody>) -> Response {
    match state.inspector.diff(body.left_id, body.right_id) {
        Ok(result) => Json(result).into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

async fn api_capture_list(State(state): State<ApiState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "paused_scopes": state.inspector.list_paused_capture_scopes()
    }))
}

async fn api_capture_toggle(
    State(state): State<ApiState>,
    Json(body): Json<CaptureToggleBody>,
) -> Json<serde_json::Value> {
    let paused_scopes = state
        .inspector
        .set_capture_paused(&body.scope_key, body.paused);
    Json(serde_json::json!({ "paused_scopes": paused_scopes }))
}

async fn api_stats(State(state): State<ApiState>) -> Json<TrafficStats> {
    Json(state.inspector.stats())
}

async fn api_bp_list(State(state): State<ApiState>) -> Json<Vec<BreakpointRule>> {
    Json(state.inspector.breakpoints().list_rules())
}

async fn api_bp_upsert(
    State(state): State<ApiState>,
    Json(rule): Json<BreakpointRule>,
) -> Response {
    match state.inspector.breakpoints().upsert_rule_validated(rule) {
        Ok(saved) => {
            state.inspector.emit_rules_changed();
            Json(saved).into_response()
        }
        Err(msg) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": msg })),
        )
            .into_response(),
    }
}

async fn api_bp_delete(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    let deleted = state.inspector.breakpoints().delete_rule(&id);
    if deleted {
        state.inspector.emit_rules_changed();
    }
    Json(serde_json::json!({ "deleted": deleted }))
}

async fn api_bp_status_get(State(state): State<ApiState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "enabled": state.inspector.breakpoints().is_global_enabled()
    }))
}

#[derive(Debug, Deserialize)]
struct BpGlobalStatusBody {
    enabled: bool,
}

async fn api_bp_status_set(
    State(state): State<ApiState>,
    Json(body): Json<BpGlobalStatusBody>,
) -> Json<serde_json::Value> {
    state
        .inspector
        .breakpoints()
        .set_global_enabled(body.enabled);
    state.inspector.emit_rules_changed();
    Json(serde_json::json!({ "enabled": body.enabled }))
}

async fn api_bp_preview(
    State(state): State<ApiState>,
    Json(rule): Json<BreakpointRule>,
) -> Response {
    let entries = state.inspector.list();
    match state
        .inspector
        .breakpoints()
        .preview_matches(&rule, &entries)
    {
        Ok(preview) => Json(preview).into_response(),
        Err(msg) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": msg })),
        )
            .into_response(),
    }
}

async fn api_bp_reset_hits(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    if let Some(updated) = state.inspector.breakpoints().reset_rule_hits(&id) {
        state.inspector.emit_rules_changed();
        Json(updated).into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "breakpoint rule not found" })),
        )
            .into_response()
    }
}

#[derive(Debug, Deserialize)]
struct ResolveAllBpBody {
    #[serde(default)]
    action: String,
}

async fn api_bp_resolve_all(
    State(state): State<ApiState>,
    Json(body): Json<ResolveAllBpBody>,
) -> Json<serde_json::Value> {
    let abort = body.action.eq_ignore_ascii_case("abort");
    let ids = state.inspector.breakpoints().resolve_all(abort);
    let count = ids.len();
    for id in ids {
        state.inspector.emit_breakpoint_resolved(id);
    }
    Json(serde_json::json!({ "resolved_count": count }))
}

async fn api_bp_paused(State(state): State<ApiState>) -> Json<Vec<PausedRequest>> {
    Json(state.inspector.breakpoints().list_paused())
}

async fn api_bp_resolve(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<ResolveBpBody>,
) -> Response {
    let resolved = state.inspector.breakpoints().resolve(&id, body.resolution);
    if resolved {
        state.inspector.emit_breakpoint_resolved(id);
        Json(serde_json::json!({ "resolved": true })).into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "paused request not found"})),
        )
            .into_response()
    }
}

async fn api_mock_list(State(state): State<ApiState>) -> Json<Vec<MockRule>> {
    Json(state.inspector.mocks().list())
}

async fn api_mock_upsert(
    State(state): State<ApiState>,
    Json(rule): Json<MockRule>,
) -> Json<MockRule> {
    Json(state.inspector.mocks().upsert(rule))
}

async fn api_mock_delete(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    let deleted = state.inspector.mocks().delete(&id);
    Json(serde_json::json!({ "deleted": deleted }))
}

async fn api_clear(State(state): State<ApiState>) -> StatusCode {
    state.inspector.clear();
    StatusCode::NO_CONTENT
}

fn is_hop_by_hop_or_host(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host" | "connection" | "keep-alive" | "transfer-encoding" | "upgrade" | "content-length"
    )
}

pub(crate) fn now_unix_ms() -> i64 {
    let nanos = OffsetDateTime::now_utc().unix_timestamp_nanos();
    i64::try_from(nanos / 1_000_000).unwrap_or(0)
}
