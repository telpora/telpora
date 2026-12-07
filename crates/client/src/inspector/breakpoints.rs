//! Mid-flight HTTP breakpoint engine: pause matching live requests, inspect/mutate headers
//! or body, and resolve via `Continue`, synthetic `Respond`, or `Abort`.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use uuid::Uuid;

/// Default maximum time a paused request waits before auto-continuing unmodified (5 minutes).
pub const DEFAULT_BREAKPOINT_TIMEOUT_SECS: u64 = 300;

/// Declarative rule matching incoming HTTP requests for mid-flight pause.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BreakpointRule {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Optional tunnel scope key (e.g. `profile:route_id` or subdomain). Empty/None matches all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_key: Option<String>,
    /// Optional HTTP method filter (e.g. `POST`, `PUT`). Empty/None matches all methods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Glob pattern against request path (e.g. `/webhooks/*`, `/api/orders/*`).
    pub path_pattern: String,
}

fn default_true() -> bool {
    true
}

impl BreakpointRule {
    /// Returns `true` when this enabled rule matches the given scope, method, and path.
    #[must_use]
    pub fn matches(&self, scope_key: &str, method: &str, path: &str) -> bool {
        if !self.enabled {
            return false;
        }
        if let Some(ref rule_scope) = self.scope_key {
            let trimmed = rule_scope.trim();
            if !trimmed.is_empty() && trimmed != "*" && trimmed != scope_key {
                return false;
            }
        }
        if let Some(ref rule_method) = self.method {
            let trimmed = rule_method.trim();
            if !trimmed.is_empty() && trimmed != "*" && !trimmed.eq_ignore_ascii_case(method) {
                return false;
            }
        }
        let path_only = path.split('?').next().unwrap_or(path);
        glob_matches(&self.path_pattern, path_only)
    }
}

/// Snapshot of a currently paused live HTTP request awaiting resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PausedRequest {
    pub id: String,
    pub rule_id: String,
    pub rule_name: String,
    pub scope_key: String,
    pub route_id: String,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub paused_at_unix_ms: i64,
}

/// Action chosen by a developer or MCP client to release a [`PausedRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BreakpointResolution {
    /// Forward request to local upstream, optionally mutating method, path, headers, or body.
    Continue {
        #[serde(default)]
        method: Option<String>,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        headers: Option<Vec<(String, String)>>,
        #[serde(default)]
        body: Option<Vec<u8>>,
    },
    /// Short-circuit upstream and return a custom HTTP response directly to the visitor.
    Respond {
        status: u16,
        #[serde(default)]
        headers: Vec<(String, String)>,
        #[serde(default)]
        body: Vec<u8>,
    },
    /// Abort the request immediately (returns 502/504 to visitor).
    Abort {
        #[serde(default)]
        reason: Option<String>,
    },
}

struct PendingPause {
    snapshot: PausedRequest,
    responder: oneshot::Sender<BreakpointResolution>,
}

/// Thread-safe registry of breakpoint rules and currently suspended live requests.
#[derive(Clone, Default)]
pub struct BreakpointManager {
    rules: Arc<RwLock<Vec<BreakpointRule>>>,
    paused: Arc<RwLock<HashMap<String, PendingPause>>>,
}

impl BreakpointManager {
    /// Lists all configured breakpoint rules.
    #[must_use]
    pub fn list_rules(&self) -> Vec<BreakpointRule> {
        self.rules.read().map(|g| g.clone()).unwrap_or_default()
    }

    /// Hydrates rules from persisted daemon state.
    pub fn set_rules(&self, rules: Vec<BreakpointRule>) {
        if let Ok(mut guard) = self.rules.write() {
            *guard = rules;
        }
    }

    /// Creates or updates a breakpoint rule. Generates a UUID when `rule.id` is empty.
    pub fn upsert_rule(&self, mut rule: BreakpointRule) -> BreakpointRule {
        if rule.id.trim().is_empty() {
            rule.id = format!("bp_{}", Uuid::new_v4().simple());
        }
        if rule.name.trim().is_empty() {
            rule.name = format!(
                "{} {}",
                rule.method.as_deref().unwrap_or("ANY"),
                rule.path_pattern
            );
        }
        if let Ok(mut guard) = self.rules.write() {
            if let Some(existing) = guard.iter_mut().find(|r| r.id == rule.id) {
                *existing = rule.clone();
            } else {
                guard.push(rule.clone());
            }
        }
        rule
    }

    /// Deletes a breakpoint rule by ID. Returns `true` if a rule was removed.
    pub fn delete_rule(&self, id: &str) -> bool {
        self.rules
            .write()
            .map(|mut g| {
                let before = g.len();
                g.retain(|r| r.id != id);
                g.len() < before
            })
            .unwrap_or(false)
    }

    /// Finds the first enabled breakpoint rule matching `(scope_key, method, path)`.
    #[must_use]
    pub fn find_match(&self, scope_key: &str, method: &str, path: &str) -> Option<BreakpointRule> {
        self.rules
            .read()
            .ok()?
            .iter()
            .find(|r| r.matches(scope_key, method, path))
            .cloned()
    }

    /// Lists all currently paused live requests.
    #[must_use]
    pub fn list_paused(&self) -> Vec<PausedRequest> {
        self.paused
            .read()
            .map(|g| {
                let mut items: Vec<PausedRequest> =
                    g.values().map(|p| p.snapshot.clone()).collect();
                items.sort_by_key(|p| p.paused_at_unix_ms);
                items
            })
            .unwrap_or_default()
    }

    /// Registers a paused request and returns `(PausedRequest, Receiver)` to await resolution.
    #[allow(clippy::too_many_arguments)]
    pub fn register_pause(
        &self,
        rule: &BreakpointRule,
        scope_key: String,
        route_id: String,
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        paused_at_unix_ms: i64,
    ) -> (PausedRequest, oneshot::Receiver<BreakpointResolution>) {
        let id = format!("pause_{}", Uuid::new_v4().simple());
        let snapshot = PausedRequest {
            id: id.clone(),
            rule_id: rule.id.clone(),
            rule_name: rule.name.clone(),
            scope_key,
            route_id,
            method,
            path,
            headers,
            body,
            paused_at_unix_ms,
        };
        let (tx, rx) = oneshot::channel();
        if let Ok(mut guard) = self.paused.write() {
            guard.insert(
                id,
                PendingPause {
                    snapshot: snapshot.clone(),
                    responder: tx,
                },
            );
        }
        (snapshot, rx)
    }

    /// Awaits resolution on `rx`, cleaning up the paused entry on timeout or cancellation.
    pub async fn wait_for_resolution(
        &self,
        pause_id: &str,
        rx: oneshot::Receiver<BreakpointResolution>,
        timeout: Duration,
    ) -> BreakpointResolution {
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(resolution)) => resolution,
            _ => {
                if let Ok(mut guard) = self.paused.write() {
                    guard.remove(pause_id);
                }
                BreakpointResolution::Continue {
                    method: None,
                    path: None,
                    headers: None,
                    body: None,
                }
            }
        }
    }

    /// Resolves a currently paused request by ID. Returns `true` if found and released.
    pub fn resolve(&self, pause_id: &str, resolution: BreakpointResolution) -> bool {
        let entry = self
            .paused
            .write()
            .ok()
            .and_then(|mut guard| guard.remove(pause_id));
        if let Some(pending) = entry {
            let _ = pending.responder.send(resolution);
            true
        } else {
            false
        }
    }

    /// Releases all currently paused requests as unmodified `Continue` (used during daemon shutdown).
    pub fn release_all(&self) {
        let drained: Vec<PendingPause> = self
            .paused
            .write()
            .map(|mut guard| guard.drain().map(|(_, v)| v).collect())
            .unwrap_or_default();
        for pending in drained {
            let _ = pending.responder.send(BreakpointResolution::Continue {
                method: None,
                path: None,
                headers: None,
                body: None,
            });
        }
    }
}

/// Simple wildcard glob matcher supporting `*` (any sequence) and `?` (single char).
#[must_use]
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None::<usize>, 0usize);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}
