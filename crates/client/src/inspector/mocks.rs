//! Local HTTP Mock rule engine: short-circuit matching tunnel requests with custom status,
//! headers, body, and optional simulated latency without hitting localhost.

use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::inspector::breakpoints::glob_matches;

/// Declarative local mock rule evaluated prior to forwarding upstream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MockRule {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Optional tunnel scope key filter (`None` or `*` matches all tunnels).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_key: Option<String>,
    /// Optional HTTP method filter (`None` or `*` matches all methods).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Glob pattern against request path (e.g. `/api/orders/*`).
    pub path_pattern: String,
    /// HTTP status code returned by the mock (default 200).
    #[serde(default = "default_status")]
    pub status: u16,
    /// Response headers returned by the mock.
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    /// UTF-8 response body returned by the mock.
    #[serde(default)]
    pub body: String,
    /// Optional artificial latency in milliseconds before responding.
    #[serde(default)]
    pub delay_ms: u64,
}

fn default_true() -> bool {
    true
}

fn default_status() -> u16 {
    200
}

impl MockRule {
    /// Returns `true` when this enabled mock rule matches `(scope_key, method, path)`.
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

/// Thread-safe store for local mock rules.
#[derive(Clone, Default)]
pub struct MockManager {
    rules: Arc<RwLock<Vec<MockRule>>>,
}

impl MockManager {
    /// Lists all configured mock rules.
    #[must_use]
    pub fn list(&self) -> Vec<MockRule> {
        self.rules.read().map(|g| g.clone()).unwrap_or_default()
    }

    /// Replaces all rules (used during daemon startup hydration).
    pub fn set_rules(&self, rules: Vec<MockRule>) {
        if let Ok(mut guard) = self.rules.write() {
            *guard = rules;
        }
    }

    /// Creates or updates a mock rule. Assigns a UUID when `rule.id` is empty.
    pub fn upsert(&self, mut rule: MockRule) -> MockRule {
        if rule.id.trim().is_empty() {
            rule.id = format!("mock_{}", Uuid::new_v4().simple());
        }
        if rule.name.trim().is_empty() {
            rule.name = format!(
                "{} {} -> {}",
                rule.method.as_deref().unwrap_or("ANY"),
                rule.path_pattern,
                rule.status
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

    /// Deletes a mock rule by ID. Returns `true` if a rule was removed.
    pub fn delete(&self, id: &str) -> bool {
        self.rules
            .write()
            .map(|mut g| {
                let before = g.len();
                g.retain(|r| r.id != id);
                g.len() < before
            })
            .unwrap_or(false)
    }

    /// Finds the first enabled mock rule matching `(scope_key, method, path)`.
    #[must_use]
    pub fn find_match(&self, scope_key: &str, method: &str, path: &str) -> Option<MockRule> {
        self.rules
            .read()
            .ok()?
            .iter()
            .find(|r| r.matches(scope_key, method, path))
            .cloned()
    }
}
