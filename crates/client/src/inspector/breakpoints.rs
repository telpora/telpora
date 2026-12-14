//! Mid-flight HTTP & WebSocket breakpoint engine:
//! - Two-phase HTTP interception (`Request`, `Response`, `Both`) + step-through (`break_on_response`)
//! - Bidirectional WebSocket message interception (`ClientToServer`, `ServerToClient`)
//! - Composable conditions (`Host`, `Header`, `QueryParam`, `Body`, `JsonPath`, `StatusCode`)
//! - Safe `Glob`, `Regex` (size-limited), `Exact`, and `Prefix` path matching + Quick Filter DSL
//! - Global mute switch, One-Shot / hit-budget auto-disable, per-rule timeouts, RAII cancel cleanup,
//!   binary/size IPC caps, and AI-safe secret redaction.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::inspector::export::{frame_untrusted_data, redact_headers};
use crate::inspector::{CapturedExchange, WsDirection};

/// Default maximum time a paused item waits before applying its timeout action (5 minutes).
pub const DEFAULT_BREAKPOINT_TIMEOUT_SECS: u64 = 300;
/// Maximum bytes embedded inline in [`PausedRequest`] snapshots sent over IPC (256 KiB).
pub const MAX_PAUSED_INLINE_BODY_BYTES: usize = 256 * 1024;
/// Maximum compiled regex memory budget (1 MiB) to guard against pathological patterns.
const REGEX_SIZE_LIMIT_BYTES: usize = 1024 * 1024;

/// Lifecycle phase targeted by a [`BreakpointRule`] or represented by a [`PausedRequest`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BreakpointPhase {
    #[default]
    Request,
    Response,
    Both,
    #[serde(rename = "websocket")]
    WebSocket,
}

/// WebSocket message direction filter for `WebSocket` rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WsDirectionFilter {
    #[default]
    Both,
    ClientToServer,
    ServerToClient,
}

/// Strategy used to compare [`BreakpointRule::path_pattern`] against the request path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathMatchMode {
    #[default]
    Glob,
    Regex,
    Exact,
    Prefix,
}

/// Action taken automatically if a paused item is not resolved before its timeout expires.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeoutAction {
    #[default]
    Continue,
    Abort,
}

/// Target field evaluated by a composable [`BreakpointCondition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionTarget {
    Host,
    Header,
    QueryParam,
    Body,
    JsonPath,
    StatusCode,
}

/// Comparison operator used by a [`BreakpointCondition`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionOperator {
    Exists,
    NotExists,
    Equals,
    NotEquals,
    #[default]
    Contains,
    NotContains,
    Regex,
}

/// Single composable predicate attached to a [`BreakpointRule`] (all conditions are AND-ed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BreakpointCondition {
    pub target: ConditionTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub operator: ConditionOperator,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default)]
    pub case_sensitive: bool,
}

/// Declarative rule matching live HTTP requests, HTTP responses, or WebSocket frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BreakpointRule {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub phase: BreakpointPhase,
    #[serde(default)]
    pub ws_direction: WsDirectionFilter,
    /// Optional tunnel scope key (e.g. `profile:route_id` or subdomain). Empty/None matches all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_key: Option<String>,
    /// Optional HTTP method filter (e.g. `POST`, `PUT`, or comma-separated `POST,PUT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Pattern matched against request path (glob, regex, exact, or prefix).
    pub path_pattern: String,
    #[serde(default)]
    pub path_match_mode: PathMatchMode,
    #[serde(default)]
    pub conditions: Vec<BreakpointCondition>,
    /// When true, skips common binary/static asset responses (images, video, fonts, octet-stream).
    #[serde(default)]
    pub skip_binary_assets: bool,
    /// Optional hit budget (e.g. `Some(1)` for One-Shot). Auto-disables once `hit_count >= max_hits`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hits: Option<u64>,
    #[serde(default)]
    pub hit_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub timeout_action: TimeoutAction,
}

fn default_true() -> bool {
    true
}

impl Default for BreakpointRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            phase: BreakpointPhase::Request,
            ws_direction: WsDirectionFilter::Both,
            scope_key: None,
            method: None,
            path_pattern: "*".to_owned(),
            path_match_mode: PathMatchMode::Glob,
            conditions: Vec::new(),
            skip_binary_assets: false,
            max_hits: None,
            hit_count: 0,
            timeout_secs: None,
            timeout_action: TimeoutAction::Continue,
        }
    }
}

/// Request-phase matching context supplied by the forwarder.
pub struct RequestMatchCtx<'a> {
    pub scope_key: &'a str,
    pub host: Option<&'a str>,
    pub method: &'a str,
    pub path_and_query: &'a str,
    pub headers: &'a [(String, String)],
    pub body: &'a [u8],
}

/// Response-phase matching context supplied by the forwarder.
pub struct ResponseMatchCtx<'a> {
    pub scope_key: &'a str,
    pub host: Option<&'a str>,
    pub method: &'a str,
    pub path_and_query: &'a str,
    pub request_headers: &'a [(String, String)],
    pub request_body: &'a [u8],
    pub status: u16,
    pub response_headers: &'a [(String, String)],
    pub response_body: &'a [u8],
}

/// WebSocket message matching context supplied by the forwarder.
pub struct WsMatchCtx<'a> {
    pub scope_key: &'a str,
    pub host: Option<&'a str>,
    pub path_and_query: &'a str,
    pub request_headers: &'a [(String, String)],
    pub direction: WsDirection,
    pub payload: &'a [u8],
}

/// Result returned when recording a rule hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitOutcome {
    pub hit_count: u64,
    pub auto_disabled: bool,
}

/// Live preview of how a draft [`BreakpointRule`] matches recent captured traffic.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleMatchPreview {
    pub matched_count: usize,
    pub total_count: usize,
    pub samples: Vec<RuleMatchSample>,
}

/// Compact sample entry included in [`RuleMatchPreview`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleMatchSample {
    pub id: Uuid,
    pub method: String,
    pub path: String,
    pub status: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

/// Parsed fields extracted from a quick filter expression (e.g. `POST /api/* status:5xx`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickFilterPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<BreakpointPhase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_match_mode: Option<PathMatchMode>,
    #[serde(default)]
    pub conditions: Vec<BreakpointCondition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hits: Option<u64>,
}

/// Compiles a regex with a bounded memory limit to prevent OOM or catastrophic inputs.
pub fn compile_safe_regex(pattern: &str, case_sensitive: bool) -> Result<Regex, String> {
    RegexBuilder::new(pattern)
        .size_limit(REGEX_SIZE_LIMIT_BYTES)
        .case_insensitive(!case_sensitive)
        .build()
        .map_err(|e| format!("Invalid regex pattern '{pattern}': {e}"))
}

/// Evaluates a simple dot/index JSON path expression (e.g. `$.data.object.status`, `$.items[0].id`).
#[must_use]
pub fn evaluate_json_path(body: &[u8], expr: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_slice(body).ok()?;
    let trimmed = expr.trim();
    let stripped = trimmed
        .strip_prefix("$.")
        .or_else(|| trimmed.strip_prefix('$'))
        .unwrap_or(trimmed);
    if stripped.is_empty() {
        return json_value_to_string(&val);
    }

    let mut current = &val;
    for raw_seg in stripped.split('.') {
        if raw_seg.is_empty() {
            continue;
        }
        // Support `items[0]` or `[0]` syntax cleanly.
        let mut rest = raw_seg;
        while !rest.is_empty() {
            if let Some(bracket) = rest.find('[') {
                if bracket > 0 {
                    let key = &rest[..bracket];
                    current = current.get(key)?;
                }
                let after = &rest[bracket + 1..];
                let end = after.find(']')?;
                let idx_str = after[..end].trim();
                let idx: usize = idx_str.parse().ok()?;
                current = current.get(idx)?;
                rest = &after[end + 1..];
            } else {
                current = current.get(rest)?;
                break;
            }
        }
    }
    json_value_to_string(current)
}

fn json_value_to_string(val: &serde_json::Value) -> Option<String> {
    match val {
        serde_json::Value::Null => Some("null".to_owned()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            serde_json::to_string(val).ok()
        }
    }
}

/// Parses a power-user quick filter string into structured [`BreakpointRule`] fields.
///
/// Supported tokens:
/// - `method:POST` (or standalone `GET`/`POST`/`PUT`/`PATCH`/`DELETE`)
/// - `path:/webhooks/*` or `regex:^/api/v\d+/` (or standalone `/...` token)
/// - `phase:request|response|both|ws`
/// - `host:api.demo.dev`
/// - `status:5xx` / `status:422` / `status:400..499`
/// - `header:x-stripe-sig` or `header:x-github-event=push`
/// - `query:mode=live`
/// - `body:invoice.paid`
/// - `json:type=charge.failed` (or `json:$.data.status=paid`)
/// - `oneshot:true` / `hits:1`
pub fn parse_quick_filter(expr: &str) -> Result<QuickFilterPatch, String> {
    let mut patch = QuickFilterPatch::default();
    let tokens = split_filter_tokens(expr);

    for token in tokens {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((raw_key, raw_val)) = trimmed.split_once(':') {
            let key = raw_key.to_ascii_lowercase();
            let val = unquote(raw_val.trim());
            match key.as_str() {
                "method" | "m" => {
                    patch.method = Some(val.to_ascii_uppercase());
                }
                "path" | "url" | "u" => {
                    patch.path_pattern = Some(val);
                    patch.path_match_mode = Some(PathMatchMode::Glob);
                }
                "regex" | "re" => {
                    compile_safe_regex(&val, true)?;
                    patch.path_pattern = Some(val);
                    patch.path_match_mode = Some(PathMatchMode::Regex);
                }
                "phase" => {
                    patch.phase = Some(match val.to_ascii_lowercase().as_str() {
                        "req" | "request" => BreakpointPhase::Request,
                        "res" | "resp" | "response" => BreakpointPhase::Response,
                        "both" | "all" => BreakpointPhase::Both,
                        "ws" | "websocket" => BreakpointPhase::WebSocket,
                        other => return Err(format!("Unknown phase '{other}'")),
                    });
                }
                "host" => {
                    patch.conditions.push(BreakpointCondition {
                        target: ConditionTarget::Host,
                        name: None,
                        operator: ConditionOperator::Contains,
                        value: Some(val),
                        case_sensitive: false,
                    });
                }
                "status" | "s" => {
                    if patch.phase.is_none() {
                        patch.phase = Some(BreakpointPhase::Response);
                    }
                    patch.conditions.push(BreakpointCondition {
                        target: ConditionTarget::StatusCode,
                        name: None,
                        operator: ConditionOperator::Equals,
                        value: Some(val),
                        case_sensitive: false,
                    });
                }
                "header" | "h" => {
                    if let Some((hname, hval)) = val.split_once('=') {
                        patch.conditions.push(BreakpointCondition {
                            target: ConditionTarget::Header,
                            name: Some(hname.trim().to_owned()),
                            operator: ConditionOperator::Contains,
                            value: Some(unquote(hval.trim())),
                            case_sensitive: false,
                        });
                    } else {
                        patch.conditions.push(BreakpointCondition {
                            target: ConditionTarget::Header,
                            name: Some(val),
                            operator: ConditionOperator::Exists,
                            value: None,
                            case_sensitive: false,
                        });
                    }
                }
                "query" | "q" => {
                    if let Some((qname, qval)) = val.split_once('=') {
                        patch.conditions.push(BreakpointCondition {
                            target: ConditionTarget::QueryParam,
                            name: Some(qname.trim().to_owned()),
                            operator: ConditionOperator::Equals,
                            value: Some(unquote(qval.trim())),
                            case_sensitive: false,
                        });
                    } else {
                        patch.conditions.push(BreakpointCondition {
                            target: ConditionTarget::QueryParam,
                            name: Some(val),
                            operator: ConditionOperator::Exists,
                            value: None,
                            case_sensitive: false,
                        });
                    }
                }
                "body" | "b" => {
                    patch.conditions.push(BreakpointCondition {
                        target: ConditionTarget::Body,
                        name: None,
                        operator: ConditionOperator::Contains,
                        value: Some(val),
                        case_sensitive: false,
                    });
                }
                "json" | "jq" => {
                    if let Some((jpath, jval)) = val.split_once('=') {
                        patch.conditions.push(BreakpointCondition {
                            target: ConditionTarget::JsonPath,
                            name: Some(jpath.trim().to_owned()),
                            operator: ConditionOperator::Equals,
                            value: Some(unquote(jval.trim())),
                            case_sensitive: false,
                        });
                    } else {
                        patch.conditions.push(BreakpointCondition {
                            target: ConditionTarget::JsonPath,
                            name: Some(val),
                            operator: ConditionOperator::Exists,
                            value: None,
                            case_sensitive: false,
                        });
                    }
                }
                "oneshot" => {
                    if matches!(val.to_ascii_lowercase().as_str(), "true" | "1" | "yes") {
                        patch.max_hits = Some(1);
                    }
                }
                "hits" | "max_hits" => {
                    let n: u64 = val
                        .parse()
                        .map_err(|_| format!("Invalid max_hits value '{val}'"))?;
                    patch.max_hits = Some(n.max(1));
                }
                other => return Err(format!("Unknown filter token '{other}:'")),
            }
        } else {
            let upper = trimmed.to_ascii_uppercase();
            if matches!(
                upper.as_str(),
                "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS" | "HEAD"
            ) {
                patch.method = Some(upper);
            } else if trimmed.starts_with('/') || trimmed.contains('*') {
                patch.path_pattern = Some(trimmed.to_owned());
            } else {
                patch.conditions.push(BreakpointCondition {
                    target: ConditionTarget::Body,
                    name: None,
                    operator: ConditionOperator::Contains,
                    value: Some(unquote(trimmed)),
                    case_sensitive: false,
                });
            }
        }
    }

    Ok(patch)
}

fn split_filter_tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        if let Some(q) = quote {
            current.push(ch);
            if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            current.push(ch);
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn unquote(s: &str) -> String {
    let bytes = s.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        s[1..s.len() - 1].to_owned()
    } else {
        s.to_owned()
    }
}

impl BreakpointRule {
    /// Validates regex patterns and basic rule fields before persistence.
    pub fn validate(&self) -> Result<(), String> {
        if self.path_pattern.trim().is_empty() {
            return Err("Path pattern cannot be empty.".to_owned());
        }
        if self.path_match_mode == PathMatchMode::Regex {
            compile_safe_regex(&self.path_pattern, true)?;
        }
        for cond in &self.conditions {
            if cond.operator == ConditionOperator::Regex {
                let pat = cond.value.as_deref().unwrap_or("");
                if pat.trim().is_empty() {
                    return Err("Regex condition requires a non-empty pattern.".to_owned());
                }
                compile_safe_regex(pat, cond.case_sensitive)?;
            }
        }
        Ok(())
    }

    /// Returns the effective timeout duration for this rule.
    #[must_use]
    pub fn effective_timeout(&self) -> Duration {
        let secs = self
            .timeout_secs
            .unwrap_or(DEFAULT_BREAKPOINT_TIMEOUT_SECS)
            .clamp(1, 3600);
        Duration::from_secs(secs)
    }

    /// Backwards-compatible simple matcher checking enabled + scope + method + path.
    #[must_use]
    pub fn matches(&self, scope_key: &str, method: &str, path: &str) -> bool {
        self.matches_request(&RequestMatchCtx {
            scope_key,
            host: None,
            method,
            path_and_query: path,
            headers: &[],
            body: &[],
        })
    }

    /// Returns `true` when this enabled rule matches an incoming HTTP request.
    #[must_use]
    pub fn matches_request(&self, ctx: &RequestMatchCtx<'_>) -> bool {
        if !self.enabled {
            return false;
        }
        if !matches!(self.phase, BreakpointPhase::Request | BreakpointPhase::Both) {
            return false;
        }
        if !self.matches_scope_method_path(ctx.scope_key, ctx.method, ctx.path_and_query) {
            return false;
        }
        if self.skip_binary_assets && is_static_asset_path(ctx.path_and_query) {
            return false;
        }
        // StatusCode conditions only apply in Response phase; for `Both` rules, ignore StatusCode
        // during Request phase so the request still pauses unless a request-level condition fails.
        for cond in &self.conditions {
            if cond.target == ConditionTarget::StatusCode {
                if self.phase == BreakpointPhase::Request {
                    return false;
                }
                continue;
            }
            if !eval_condition(
                cond,
                ctx.host,
                ctx.path_and_query,
                ctx.headers,
                ctx.body,
                None,
            ) {
                return false;
            }
        }
        true
    }

    /// Returns `true` when this enabled rule matches a buffered HTTP response.
    #[must_use]
    pub fn matches_response(&self, ctx: &ResponseMatchCtx<'_>) -> bool {
        if !self.enabled {
            return false;
        }
        if !matches!(
            self.phase,
            BreakpointPhase::Response | BreakpointPhase::Both
        ) {
            return false;
        }
        if !self.matches_scope_method_path(ctx.scope_key, ctx.method, ctx.path_and_query) {
            return false;
        }
        if self.skip_binary_assets
            && (is_static_asset_path(ctx.path_and_query)
                || is_binary_content_type(ctx.response_headers))
        {
            return false;
        }
        for cond in &self.conditions {
            let matched = match cond.target {
                ConditionTarget::Header => {
                    // For positive operators, match if present/matching on response OR request headers.
                    // For negative operators (`NotExists`, `NotEquals`, `NotContains`), require BOTH
                    // response and request headers to satisfy the negation so a present response header
                    // is never inverted to `true` simply because it was absent from the request.
                    let resp_ok = eval_condition(
                        cond,
                        ctx.host,
                        ctx.path_and_query,
                        ctx.response_headers,
                        ctx.response_body,
                        Some(ctx.status),
                    );
                    let req_ok = eval_condition(
                        cond,
                        ctx.host,
                        ctx.path_and_query,
                        ctx.request_headers,
                        ctx.request_body,
                        Some(ctx.status),
                    );
                    let is_negative = matches!(
                        cond.operator,
                        ConditionOperator::NotExists
                            | ConditionOperator::NotEquals
                            | ConditionOperator::NotContains
                    );
                    if is_negative {
                        resp_ok && req_ok
                    } else {
                        resp_ok || req_ok
                    }
                }
                _ => eval_condition(
                    cond,
                    ctx.host,
                    ctx.path_and_query,
                    ctx.response_headers,
                    ctx.response_body,
                    Some(ctx.status),
                ),
            };
            if !matched {
                return false;
            }
        }
        true
    }

    /// Returns `true` when this enabled rule matches a WebSocket message frame.
    #[must_use]
    pub fn matches_ws(&self, ctx: &WsMatchCtx<'_>) -> bool {
        if !self.enabled || self.phase != BreakpointPhase::WebSocket {
            return false;
        }
        match (self.ws_direction, ctx.direction) {
            (WsDirectionFilter::Both, _) => {}
            (WsDirectionFilter::ClientToServer, WsDirection::ClientToServer) => {}
            (WsDirectionFilter::ServerToClient, WsDirection::ServerToClient) => {}
            _ => return false,
        }
        if !self.matches_scope(ctx.scope_key) {
            return false;
        }
        if !self.matches_path(ctx.path_and_query) {
            return false;
        }
        for cond in &self.conditions {
            if cond.target == ConditionTarget::StatusCode {
                continue;
            }
            if !eval_condition(
                cond,
                ctx.host,
                ctx.path_and_query,
                ctx.request_headers,
                ctx.payload,
                None,
            ) {
                return false;
            }
        }
        true
    }

    fn matches_scope(&self, scope_key: &str) -> bool {
        if let Some(ref rule_scope) = self.scope_key {
            let trimmed = rule_scope.trim();
            if !trimmed.is_empty() && trimmed != "*" && trimmed != scope_key {
                return false;
            }
        }
        true
    }

    fn matches_method(&self, method: &str) -> bool {
        if let Some(ref rule_method) = self.method {
            let trimmed = rule_method.trim();
            if !trimmed.is_empty() && trimmed != "*" {
                let any_match = trimmed
                    .split(',')
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                    .any(|m| m == "*" || m.eq_ignore_ascii_case(method));
                if !any_match {
                    return false;
                }
            }
        }
        true
    }

    fn matches_path(&self, path_and_query: &str) -> bool {
        let path_only = path_and_query.split('?').next().unwrap_or(path_and_query);
        match self.path_match_mode {
            PathMatchMode::Glob => glob_matches(&self.path_pattern, path_only),
            PathMatchMode::Exact => path_only == self.path_pattern,
            PathMatchMode::Prefix => path_only.starts_with(&self.path_pattern),
            PathMatchMode::Regex => compile_safe_regex(&self.path_pattern, true)
                .map(|re| re.is_match(path_only))
                .unwrap_or(false),
        }
    }

    fn matches_scope_method_path(&self, scope_key: &str, method: &str, path: &str) -> bool {
        self.matches_scope(scope_key) && self.matches_method(method) && self.matches_path(path)
    }
}

fn eval_condition(
    cond: &BreakpointCondition,
    host: Option<&str>,
    path_and_query: &str,
    headers: &[(String, String)],
    body: &[u8],
    status: Option<u16>,
) -> bool {
    let expected = cond.value.as_deref().unwrap_or("");
    match cond.target {
        ConditionTarget::Host => {
            let candidate = host.or_else(|| {
                headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("host"))
                    .map(|(_, v)| v.as_str())
            });
            compare_option(candidate, cond.operator, expected, cond.case_sensitive)
        }
        ConditionTarget::Header => {
            let Some(name) = cond.name.as_deref().filter(|s| !s.trim().is_empty()) else {
                return false;
            };
            let matches: Vec<&str> = headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case(name.trim()))
                .map(|(_, v)| v.as_str())
                .collect();
            match cond.operator {
                ConditionOperator::Exists => !matches.is_empty(),
                ConditionOperator::NotExists => matches.is_empty(),
                ConditionOperator::NotEquals | ConditionOperator::NotContains => matches
                    .iter()
                    .all(|v| compare_str(v, cond.operator, expected, cond.case_sensitive)),
                _ => matches
                    .iter()
                    .any(|v| compare_str(v, cond.operator, expected, cond.case_sensitive)),
            }
        }
        ConditionTarget::QueryParam => {
            let Some(name) = cond.name.as_deref().filter(|s| !s.trim().is_empty()) else {
                return false;
            };
            let query = path_and_query.split_once('?').map(|(_, q)| q).unwrap_or("");
            let values: Vec<String> = url::form_urlencoded::parse(query.as_bytes())
                .filter(|(k, _)| {
                    if cond.case_sensitive {
                        k == name.trim()
                    } else {
                        k.eq_ignore_ascii_case(name.trim())
                    }
                })
                .map(|(_, v)| v.into_owned())
                .collect();
            match cond.operator {
                ConditionOperator::Exists => !values.is_empty(),
                ConditionOperator::NotExists => values.is_empty(),
                ConditionOperator::NotEquals | ConditionOperator::NotContains => values
                    .iter()
                    .all(|v| compare_str(v, cond.operator, expected, cond.case_sensitive)),
                _ => values
                    .iter()
                    .any(|v| compare_str(v, cond.operator, expected, cond.case_sensitive)),
            }
        }
        ConditionTarget::Body => {
            let text = String::from_utf8_lossy(body);
            let candidate = if body.is_empty() {
                None
            } else {
                Some(text.as_ref())
            };
            compare_option(candidate, cond.operator, expected, cond.case_sensitive)
        }
        ConditionTarget::JsonPath => {
            let Some(expr) = cond.name.as_deref().filter(|s| !s.trim().is_empty()) else {
                return false;
            };
            let extracted = evaluate_json_path(body, expr);
            compare_option(
                extracted.as_deref(),
                cond.operator,
                expected,
                cond.case_sensitive,
            )
        }
        ConditionTarget::StatusCode => {
            let Some(code) = status else {
                return false;
            };
            let matched = match_status_spec(code, expected);
            match cond.operator {
                ConditionOperator::NotEquals | ConditionOperator::NotContains => !matched,
                _ => matched,
            }
        }
    }
}

fn match_status_spec(code: u16, spec: &str) -> bool {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return false;
    }
    for part in trimmed.split(',') {
        let p = part.trim().to_ascii_lowercase();
        if p.len() == 3 && p.ends_with("xx") {
            if let Ok(hundreds) = p[..1].parse::<u16>()
                && code / 100 == hundreds
            {
                return true;
            }
        } else if let Some((lo, hi)) = p.split_once("..").or_else(|| p.split_once('-')) {
            if let (Ok(a), Ok(b)) = (lo.trim().parse::<u16>(), hi.trim().parse::<u16>())
                && code >= a
                && code <= b
            {
                return true;
            }
        } else if let Ok(exact) = p.parse::<u16>()
            && code == exact
        {
            return true;
        }
    }
    false
}

fn compare_option(
    actual: Option<&str>,
    op: ConditionOperator,
    expected: &str,
    case_sensitive: bool,
) -> bool {
    match op {
        ConditionOperator::Exists => actual.is_some(),
        ConditionOperator::NotExists => actual.is_none(),
        ConditionOperator::NotEquals | ConditionOperator::NotContains => match actual {
            Some(v) => compare_str(v, op, expected, case_sensitive),
            None => true,
        },
        _ => match actual {
            Some(v) => compare_str(v, op, expected, case_sensitive),
            None => false,
        },
    }
}

fn compare_str(actual: &str, op: ConditionOperator, expected: &str, case_sensitive: bool) -> bool {
    match op {
        ConditionOperator::Exists => true,
        ConditionOperator::NotExists => false,
        ConditionOperator::Equals => {
            if case_sensitive {
                actual == expected
            } else {
                actual.eq_ignore_ascii_case(expected)
            }
        }
        ConditionOperator::NotEquals => {
            if case_sensitive {
                actual != expected
            } else {
                !actual.eq_ignore_ascii_case(expected)
            }
        }
        ConditionOperator::Contains => {
            if case_sensitive {
                actual.contains(expected)
            } else {
                actual
                    .to_ascii_lowercase()
                    .contains(&expected.to_ascii_lowercase())
            }
        }
        ConditionOperator::NotContains => {
            if case_sensitive {
                !actual.contains(expected)
            } else {
                !actual
                    .to_ascii_lowercase()
                    .contains(&expected.to_ascii_lowercase())
            }
        }
        ConditionOperator::Regex => compile_safe_regex(expected, case_sensitive)
            .map(|re| re.is_match(actual))
            .unwrap_or(false),
    }
}

fn is_static_asset_path(path_and_query: &str) -> bool {
    let path = path_and_query
        .split('?')
        .next()
        .unwrap_or(path_and_query)
        .to_ascii_lowercase();
    matches!(
        path.rsplit_once('.').map(|(_, ext)| ext),
        Some(
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "ico"
                | "svg"
                | "woff"
                | "woff2"
                | "ttf"
                | "eot"
                | "mp4"
                | "webm"
                | "mp3"
                | "pdf"
                | "map"
                | "css"
        )
    )
}

fn is_binary_content_type(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(k, v)| {
        if !k.eq_ignore_ascii_case("content-type") {
            return false;
        }
        let lower = v.to_ascii_lowercase();
        lower.starts_with("image/")
            || lower.starts_with("video/")
            || lower.starts_with("audio/")
            || lower.starts_with("font/")
            || lower.contains("application/octet-stream")
            || lower.contains("application/wasm")
            || lower.contains("application/pdf")
    })
}

/// Checks whether a byte buffer is likely binary (non-UTF-8 or contains NUL bytes) and returns
/// `(inline_bytes, total_len, truncated, is_binary)` safe for IPC transport.
#[must_use]
pub fn prepare_inline_body(
    raw: &[u8],
    headers: &[(String, String)],
) -> (Vec<u8>, usize, bool, bool) {
    let total_len = raw.len();
    let is_binary = is_binary_content_type(headers)
        || raw.iter().take(4096).any(|&b| b == 0)
        || std::str::from_utf8(raw).is_err();
    if is_binary {
        return (Vec::new(), total_len, total_len > 0, true);
    }
    if total_len > MAX_PAUSED_INLINE_BODY_BYTES {
        let mut end = MAX_PAUSED_INLINE_BODY_BYTES;
        while end > 0 && !std::str::from_utf8(&raw[..end]).is_ok() {
            end -= 1;
        }
        return (raw[..end].to_vec(), total_len, true, false);
    }
    (raw.to_vec(), total_len, false, false)
}

/// Snapshot of a currently paused live HTTP request, HTTP response, or WebSocket frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PausedRequest {
    pub id: String,
    pub rule_id: String,
    pub rule_name: String,
    #[serde(default)]
    pub phase: BreakpointPhase,
    pub scope_key: String,
    pub route_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel_name: Option<String>,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    #[serde(default)]
    pub body_size_bytes: usize,
    #[serde(default)]
    pub body_truncated: bool,
    #[serde(default)]
    pub body_is_binary: bool,
    pub paused_at_unix_ms: i64,
    #[serde(default)]
    pub expires_at_unix_ms: i64,
    // Response-phase snapshot fields (populated when `phase == BreakpointPhase::Response`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_status: Option<u16>,
    #[serde(default)]
    pub response_headers: Vec<(String, String)>,
    #[serde(default)]
    pub response_body: Vec<u8>,
    #[serde(default)]
    pub response_body_size_bytes: usize,
    #[serde(default)]
    pub response_body_truncated: bool,
    #[serde(default)]
    pub response_body_is_binary: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_decoded_from: Option<String>,
    // WebSocket-phase snapshot fields (populated when `phase == BreakpointPhase::WebSocket`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_direction: Option<WsDirection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_opcode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_entry_id: Option<Uuid>,
}

impl PausedRequest {
    /// Produces a secret-redacted, UTF-8 stringified view safe for MCP AI agents.
    #[must_use]
    pub fn for_ai(&self) -> serde_json::Value {
        let req_body = if self.body_is_binary {
            format!("<binary {} bytes>", self.body_size_bytes)
        } else {
            let text = String::from_utf8_lossy(&self.body);
            frame_untrusted_data("paused_request_body", &text)
        };
        let resp_body = if self.phase == BreakpointPhase::Response {
            if self.response_body_is_binary {
                Some(format!("<binary {} bytes>", self.response_body_size_bytes))
            } else {
                let text = String::from_utf8_lossy(&self.response_body);
                Some(frame_untrusted_data("paused_response_body", &text))
            }
        } else {
            None
        };

        serde_json::json!({
            "id": self.id,
            "rule_id": self.rule_id,
            "rule_name": self.rule_name,
            "phase": self.phase,
            "scope_key": self.scope_key,
            "host": self.host,
            "tunnel_name": self.tunnel_name,
            "method": self.method,
            "path": self.path,
            "headers": redact_headers(&self.headers),
            "body_framed": req_body,
            "body_size_bytes": self.body_size_bytes,
            "body_truncated": self.body_truncated,
            "body_is_binary": self.body_is_binary,
            "paused_at_unix_ms": self.paused_at_unix_ms,
            "expires_at_unix_ms": self.expires_at_unix_ms,
            "response_status": self.response_status,
            "response_headers": redact_headers(&self.response_headers),
            "response_body_framed": resp_body,
            "ws_direction": self.ws_direction,
            "ws_opcode": self.ws_opcode,
            "ws_seq": self.ws_seq,
        })
    }
}

/// Action chosen by a developer or MCP client to release a [`PausedRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BreakpointResolution {
    /// Forward HTTP request to local upstream, optionally mutating fields or stepping into response.
    Continue {
        #[serde(default)]
        method: Option<String>,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        headers: Option<Vec<(String, String)>>,
        #[serde(default)]
        body: Option<Vec<u8>>,
        #[serde(default)]
        break_on_response: bool,
        #[serde(default)]
        delay_ms: Option<u64>,
    },
    /// Release a paused HTTP response back to the visitor, optionally mutating status/headers/body.
    ContinueResponse {
        #[serde(default)]
        status: Option<u16>,
        #[serde(default)]
        headers: Option<Vec<(String, String)>>,
        #[serde(default)]
        body: Option<Vec<u8>>,
        #[serde(default)]
        delay_ms: Option<u64>,
    },
    /// Short-circuit upstream and return a custom HTTP response directly to the visitor.
    Respond {
        status: u16,
        #[serde(default)]
        headers: Vec<(String, String)>,
        #[serde(default)]
        body: Vec<u8>,
        #[serde(default)]
        delay_ms: Option<u64>,
    },
    /// Forward a paused WebSocket frame, optionally mutating its payload.
    ContinueWsFrame {
        #[serde(default)]
        payload: Option<Vec<u8>>,
        #[serde(default)]
        is_binary: Option<bool>,
        #[serde(default)]
        delay_ms: Option<u64>,
    },
    /// Silently drop a single paused WebSocket frame without closing the socket.
    DropWsFrame,
    /// Abort the HTTP request (default `502` or custom status) or close the WebSocket connection.
    Abort {
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        status: Option<u16>,
    },
}

impl BreakpointResolution {
    /// Constructs an unmodified passthrough resolution appropriate for the given phase.
    #[must_use]
    pub fn passthrough_for(phase: BreakpointPhase) -> Self {
        match phase {
            BreakpointPhase::Response => Self::ContinueResponse {
                status: None,
                headers: None,
                body: None,
                delay_ms: None,
            },
            BreakpointPhase::WebSocket => Self::ContinueWsFrame {
                payload: None,
                is_binary: None,
                delay_ms: None,
            },
            BreakpointPhase::Request | BreakpointPhase::Both => Self::Continue {
                method: None,
                path: None,
                headers: None,
                body: None,
                break_on_response: false,
                delay_ms: None,
            },
        }
    }
}

struct PendingPause {
    snapshot: PausedRequest,
    responder: oneshot::Sender<BreakpointResolution>,
}

/// RAII cleanup guard ensuring cancelled futures (e.g. client disconnect) never leave zombie entries.
struct PauseCleanupGuard<F: FnOnce(String)> {
    paused: Arc<RwLock<HashMap<String, PendingPause>>>,
    pause_id: String,
    armed: bool,
    on_cleanup: Option<F>,
}

impl<F: FnOnce(String)> Drop for PauseCleanupGuard<F> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let removed = self
            .paused
            .write()
            .ok()
            .and_then(|mut g| g.remove(&self.pause_id))
            .is_some();
        if removed && let Some(cb) = self.on_cleanup.take() {
            cb(self.pause_id.clone());
        }
    }
}

/// Thread-safe registry of breakpoint rules, global mute state, and suspended live items.
#[derive(Clone)]
pub struct BreakpointManager {
    rules: Arc<RwLock<Vec<BreakpointRule>>>,
    paused: Arc<RwLock<HashMap<String, PendingPause>>>,
    global_enabled: Arc<AtomicBool>,
}

impl Default for BreakpointManager {
    fn default() -> Self {
        Self {
            rules: Arc::new(RwLock::new(Vec::new())),
            paused: Arc::new(RwLock::new(HashMap::new())),
            global_enabled: Arc::new(AtomicBool::new(true)),
        }
    }
}

impl BreakpointManager {
    /// Returns whether breakpoint interception is globally enabled (not muted).
    #[must_use]
    pub fn is_global_enabled(&self) -> bool {
        self.global_enabled.load(Ordering::Relaxed)
    }

    /// Sets the global breakpoint master toggle (preserves per-rule `enabled` states).
    pub fn set_global_enabled(&self, enabled: bool) {
        self.global_enabled.store(enabled, Ordering::Relaxed);
    }

    /// Returns `true` if breakpoints are globally enabled and at least one enabled rule
    /// targets `Response` or `Both`.
    #[must_use]
    pub fn has_active_response_rules(&self) -> bool {
        if !self.is_global_enabled() {
            return false;
        }
        self.rules.read().is_ok_and(|g| {
            g.iter().any(|r| {
                r.enabled && matches!(r.phase, BreakpointPhase::Response | BreakpointPhase::Both)
            })
        })
    }

    /// Returns `true` if breakpoints are globally enabled and at least one enabled rule
    /// targets `WebSocket`.
    #[must_use]
    pub fn has_active_ws_rules(&self) -> bool {
        if !self.is_global_enabled() {
            return false;
        }
        self.rules.read().is_ok_and(|g| {
            g.iter()
                .any(|r| r.enabled && r.phase == BreakpointPhase::WebSocket)
        })
    }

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

    /// Creates or updates a breakpoint rule after validating regex patterns.
    pub fn upsert_rule_validated(&self, rule: BreakpointRule) -> Result<BreakpointRule, String> {
        rule.validate()?;
        Ok(self.upsert_rule(rule))
    }

    /// Creates or updates a breakpoint rule. Generates a UUID when `rule.id` is empty.
    pub fn upsert_rule(&self, mut rule: BreakpointRule) -> BreakpointRule {
        if rule.id.trim().is_empty() {
            rule.id = format!("bp_{}", Uuid::new_v4().simple());
        }
        if rule.name.trim().is_empty() {
            rule.name = match rule.phase {
                BreakpointPhase::WebSocket => format!("WS {}", rule.path_pattern),
                _ => format!(
                    "{} {}",
                    rule.method.as_deref().unwrap_or("ANY"),
                    rule.path_pattern
                ),
            };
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

    /// Increments `hit_count` for `rule_id` and auto-disables when `max_hits` is reached.
    pub fn record_hit(&self, rule_id: &str) -> HitOutcome {
        if let Ok(mut guard) = self.rules.write()
            && let Some(rule) = guard.iter_mut().find(|r| r.id == rule_id)
        {
            rule.hit_count = rule.hit_count.saturating_add(1);
            let auto_disabled = rule
                .max_hits
                .is_some_and(|max| max > 0 && rule.hit_count >= max);
            if auto_disabled {
                rule.enabled = false;
            }
            return HitOutcome {
                hit_count: rule.hit_count,
                auto_disabled,
            };
        }
        HitOutcome {
            hit_count: 0,
            auto_disabled: false,
        }
    }

    /// Resets `hit_count` to `0` and re-enables the rule.
    pub fn reset_rule_hits(&self, id: &str) -> Option<BreakpointRule> {
        let mut guard = self.rules.write().ok()?;
        let rule = guard.iter_mut().find(|r| r.id == id)?;
        rule.hit_count = 0;
        rule.enabled = true;
        Some(rule.clone())
    }

    /// Backwards-compatible request match lookup.
    #[must_use]
    pub fn find_match(&self, scope_key: &str, method: &str, path: &str) -> Option<BreakpointRule> {
        self.find_request_match(&RequestMatchCtx {
            scope_key,
            host: None,
            method,
            path_and_query: path,
            headers: &[],
            body: &[],
        })
    }

    /// Finds the first enabled rule matching an incoming HTTP request.
    #[must_use]
    pub fn find_request_match(&self, ctx: &RequestMatchCtx<'_>) -> Option<BreakpointRule> {
        if !self.is_global_enabled() {
            return None;
        }
        self.rules
            .read()
            .ok()?
            .iter()
            .find(|r| r.matches_request(ctx))
            .cloned()
    }

    /// Finds the first enabled rule matching a buffered HTTP response.
    #[must_use]
    pub fn find_response_match(&self, ctx: &ResponseMatchCtx<'_>) -> Option<BreakpointRule> {
        if !self.is_global_enabled() {
            return None;
        }
        self.rules
            .read()
            .ok()?
            .iter()
            .find(|r| r.matches_response(ctx))
            .cloned()
    }

    /// Finds the first enabled rule matching a WebSocket message frame.
    #[must_use]
    pub fn find_ws_match(&self, ctx: &WsMatchCtx<'_>) -> Option<BreakpointRule> {
        if !self.is_global_enabled() {
            return None;
        }
        self.rules
            .read()
            .ok()?
            .iter()
            .find(|r| r.matches_ws(ctx))
            .cloned()
    }

    /// Evaluates a draft rule against captured traffic entries for live Rule Sheet preview.
    pub fn preview_matches(
        &self,
        rule: &BreakpointRule,
        entries: &[CapturedExchange],
    ) -> Result<RuleMatchPreview, String> {
        rule.validate()?;
        let mut preview_rule = rule.clone();
        preview_rule.enabled = true;

        let mut matched_count = 0usize;
        let mut samples = Vec::new();
        for entry in entries.iter().rev() {
            let matched = match preview_rule.phase {
                BreakpointPhase::Request => preview_rule.matches_request(&RequestMatchCtx {
                    scope_key: &entry.scope_key,
                    host: entry.host.as_deref(),
                    method: &entry.method,
                    path_and_query: &entry.path,
                    headers: &entry.request_headers,
                    body: &entry.request_body,
                }),
                BreakpointPhase::Response => preview_rule.matches_response(&ResponseMatchCtx {
                    scope_key: &entry.scope_key,
                    host: entry.host.as_deref(),
                    method: &entry.method,
                    path_and_query: &entry.path,
                    request_headers: &entry.request_headers,
                    request_body: &entry.request_body,
                    status: entry.status,
                    response_headers: &entry.response_headers,
                    response_body: &entry.response_body,
                }),
                BreakpointPhase::Both => {
                    preview_rule.matches_request(&RequestMatchCtx {
                        scope_key: &entry.scope_key,
                        host: entry.host.as_deref(),
                        method: &entry.method,
                        path_and_query: &entry.path,
                        headers: &entry.request_headers,
                        body: &entry.request_body,
                    }) || preview_rule.matches_response(&ResponseMatchCtx {
                        scope_key: &entry.scope_key,
                        host: entry.host.as_deref(),
                        method: &entry.method,
                        path_and_query: &entry.path,
                        request_headers: &entry.request_headers,
                        request_body: &entry.request_body,
                        status: entry.status,
                        response_headers: &entry.response_headers,
                        response_body: &entry.response_body,
                    })
                }
                BreakpointPhase::WebSocket => {
                    entry.kind == crate::inspector::TrafficKind::WebSocket
                        && preview_rule.matches_scope(&entry.scope_key)
                        && preview_rule.matches_path(&entry.path)
                }
            };
            if matched {
                matched_count += 1;
                if samples.len() < 5 {
                    samples.push(RuleMatchSample {
                        id: entry.id,
                        method: entry.method.clone(),
                        path: entry.path.clone(),
                        status: entry.status,
                        host: entry.host.clone(),
                    });
                }
            }
        }
        Ok(RuleMatchPreview {
            matched_count,
            total_count: entries.len(),
            samples,
        })
    }

    /// Lists all currently paused live items, oldest first.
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

    /// Registers a prepared [`PausedRequest`] snapshot and returns `(snapshot, receiver)`.
    pub fn register_pause_item(
        &self,
        mut snapshot: PausedRequest,
    ) -> (PausedRequest, oneshot::Receiver<BreakpointResolution>) {
        if snapshot.id.trim().is_empty() {
            snapshot.id = format!("pause_{}", Uuid::new_v4().simple());
        }
        let id = snapshot.id.clone();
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

    /// Backwards-compatible helper registering a request-phase pause.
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
        let (inline_body, body_size_bytes, body_truncated, body_is_binary) =
            prepare_inline_body(&body, &headers);
        let timeout_ms = i64::try_from(rule.effective_timeout().as_millis()).unwrap_or(300_000);
        let host = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("host"))
            .map(|(_, v)| v.clone());
        let snapshot = PausedRequest {
            id: format!("pause_{}", Uuid::new_v4().simple()),
            rule_id: rule.id.clone(),
            rule_name: rule.name.clone(),
            phase: BreakpointPhase::Request,
            scope_key,
            route_id,
            host,
            tunnel_name: None,
            method,
            path,
            headers,
            body: inline_body,
            body_size_bytes,
            body_truncated,
            body_is_binary,
            paused_at_unix_ms,
            expires_at_unix_ms: paused_at_unix_ms.saturating_add(timeout_ms),
            response_status: None,
            response_headers: Vec::new(),
            response_body: Vec::new(),
            response_body_size_bytes: 0,
            response_body_truncated: false,
            response_body_is_binary: false,
            response_decoded_from: None,
            ws_direction: None,
            ws_opcode: None,
            ws_seq: None,
            ws_entry_id: None,
        };
        self.register_pause_item(snapshot)
    }

    /// Awaits resolution on `rx`, automatically cleaning up on timeout OR future cancellation (RAII).
    pub async fn wait_for_resolution_with_cleanup<F>(
        &self,
        pause_id: &str,
        phase: BreakpointPhase,
        rx: oneshot::Receiver<BreakpointResolution>,
        timeout: Duration,
        timeout_action: TimeoutAction,
        on_cleanup: F,
    ) -> BreakpointResolution
    where
        F: FnOnce(String),
    {
        let mut guard = PauseCleanupGuard {
            paused: Arc::clone(&self.paused),
            pause_id: pause_id.to_owned(),
            armed: true,
            on_cleanup: Some(on_cleanup),
        };

        let result = match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(resolution)) => resolution,
            _ => match timeout_action {
                TimeoutAction::Continue => BreakpointResolution::passthrough_for(phase),
                TimeoutAction::Abort => BreakpointResolution::Abort {
                    reason: Some("breakpoint timed out".to_owned()),
                    status: Some(504),
                },
            },
        };

        // Remove if still present (timeout path), then disarm RAII drop so caller handles emit once.
        if let Ok(mut map) = self.paused.write() {
            map.remove(pause_id);
        }
        guard.armed = false;
        result
    }

    /// Backwards-compatible await helper defaulting to `TimeoutAction::Continue`.
    pub async fn wait_for_resolution(
        &self,
        pause_id: &str,
        rx: oneshot::Receiver<BreakpointResolution>,
        timeout: Duration,
    ) -> BreakpointResolution {
        self.wait_for_resolution_with_cleanup(
            pause_id,
            BreakpointPhase::Request,
            rx,
            timeout,
            TimeoutAction::Continue,
            |_| {},
        )
        .await
    }

    /// Resolves a currently paused item by ID. Returns `true` if found and released.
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

    /// Releases all currently paused items with either passthrough (`abort = false`) or `Abort`.
    /// Returns the IDs of all released items so callers can broadcast resolution events.
    pub fn resolve_all(&self, abort: bool) -> Vec<String> {
        let drained: Vec<PendingPause> = self
            .paused
            .write()
            .map(|mut guard| guard.drain().map(|(_, v)| v).collect())
            .unwrap_or_default();
        let mut ids = Vec::with_capacity(drained.len());
        for pending in drained {
            ids.push(pending.snapshot.id.clone());
            let resolution = if abort {
                BreakpointResolution::Abort {
                    reason: Some("dropped via batch action".to_owned()),
                    status: None,
                }
            } else {
                BreakpointResolution::passthrough_for(pending.snapshot.phase)
            };
            let _ = pending.responder.send(resolution);
        }
        ids
    }

    /// Releases all currently paused items as unmodified passthrough (used during daemon shutdown).
    pub fn release_all(&self) {
        let _ = self.resolve_all(false);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn base_rule(path: &str) -> BreakpointRule {
        BreakpointRule {
            id: "bp_1".into(),
            name: "test".into(),
            enabled: true,
            phase: BreakpointPhase::Request,
            ws_direction: WsDirectionFilter::Both,
            scope_key: None,
            method: None,
            path_pattern: path.into(),
            path_match_mode: PathMatchMode::Glob,
            conditions: Vec::new(),
            skip_binary_assets: false,
            max_hits: None,
            hit_count: 0,
            timeout_secs: None,
            timeout_action: TimeoutAction::Continue,
        }
    }

    #[test]
    fn legacy_rule_json_deserializes_with_defaults() {
        let legacy = r#"{
            "id": "bp_old",
            "name": "POST /webhooks/*",
            "enabled": true,
            "method": "POST",
            "path_pattern": "/webhooks/*"
        }"#;
        let rule: BreakpointRule = serde_json::from_str(legacy).expect("legacy json");
        assert_eq!(rule.phase, BreakpointPhase::Request);
        assert_eq!(rule.path_match_mode, PathMatchMode::Glob);
        assert_eq!(rule.timeout_action, TimeoutAction::Continue);
        assert!(rule.conditions.is_empty());
        assert_eq!(rule.max_hits, None);
    }

    #[test]
    fn path_match_modes_and_regex_validation() {
        let mut r = base_rule(r"^/api/v\d+/orders$");
        r.path_match_mode = PathMatchMode::Regex;
        assert!(r.validate().is_ok());
        assert!(r.matches("s", "GET", "/api/v2/orders?foo=1"));
        assert!(!r.matches("s", "GET", "/api/vX/orders"));

        let mut bad = base_rule("[unclosed");
        bad.path_match_mode = PathMatchMode::Regex;
        assert!(bad.validate().is_err());

        let mut exact = base_rule("/health");
        exact.path_match_mode = PathMatchMode::Exact;
        assert!(exact.matches("s", "GET", "/health"));
        assert!(!exact.matches("s", "GET", "/health/live"));

        let mut prefix = base_rule("/webhooks/");
        prefix.path_match_mode = PathMatchMode::Prefix;
        assert!(prefix.matches("s", "POST", "/webhooks/stripe"));
        assert!(!prefix.matches("s", "POST", "/api/webhooks/stripe"));
    }

    #[test]
    fn composable_conditions_host_header_query_jsonpath_status() {
        let mut rule = base_rule("/webhooks/*");
        rule.phase = BreakpointPhase::Response;
        rule.conditions = vec![
            BreakpointCondition {
                target: ConditionTarget::Host,
                name: None,
                operator: ConditionOperator::Equals,
                value: Some("pay.demo.dev".into()),
                case_sensitive: false,
            },
            BreakpointCondition {
                target: ConditionTarget::Header,
                name: Some("x-stripe-sig".into()),
                operator: ConditionOperator::Exists,
                value: None,
                case_sensitive: false,
            },
            BreakpointCondition {
                target: ConditionTarget::QueryParam,
                name: Some("env".into()),
                operator: ConditionOperator::Equals,
                value: Some("live".into()),
                case_sensitive: false,
            },
            BreakpointCondition {
                target: ConditionTarget::JsonPath,
                name: Some("$.data.items[0].status".into()),
                operator: ConditionOperator::Equals,
                value: Some("failed".into()),
                case_sensitive: false,
            },
            BreakpointCondition {
                target: ConditionTarget::StatusCode,
                name: None,
                operator: ConditionOperator::Equals,
                value: Some("4xx,500".into()),
                case_sensitive: false,
            },
        ];

        let body = br#"{"data":{"items":[{"status":"failed"}]}}"#;
        let headers = vec![("X-Stripe-Sig".into(), "t=1".into())];
        assert!(rule.matches_response(&ResponseMatchCtx {
            scope_key: "s",
            host: Some("pay.demo.dev"),
            method: "POST",
            path_and_query: "/webhooks/stripe?env=live",
            request_headers: &headers,
            request_body: b"",
            status: 422,
            response_headers: &[],
            response_body: body,
        }));

        // Fails if status is 200
        assert!(!rule.matches_response(&ResponseMatchCtx {
            scope_key: "s",
            host: Some("pay.demo.dev"),
            method: "POST",
            path_and_query: "/webhooks/stripe?env=live",
            request_headers: &headers,
            request_body: b"",
            status: 200,
            response_headers: &[],
            response_body: body,
        }));
    }

    #[test]
    fn quick_filter_parser_handles_power_tokens() {
        let patch = parse_quick_filter(
            r#"POST /webhooks/* host:api.dev status:5xx header:x-sig query:mode=live json:$.type="invoice.failed" oneshot:true"#,
        )
        .expect("parse quick filter");
        assert_eq!(patch.method.as_deref(), Some("POST"));
        assert_eq!(patch.path_pattern.as_deref(), Some("/webhooks/*"));
        assert_eq!(patch.phase, Some(BreakpointPhase::Response));
        assert_eq!(patch.max_hits, Some(1));
        assert_eq!(patch.conditions.len(), 5);
    }

    #[test]
    fn one_shot_auto_disables_and_global_mute_preserves_rule_state() {
        let mgr = BreakpointManager::default();
        let mut rule = base_rule("/api/*");
        rule.max_hits = Some(1);
        let saved = mgr.upsert_rule(rule);

        assert!(mgr.find_match("s", "GET", "/api/x").is_some());
        mgr.set_global_enabled(false);
        assert!(mgr.find_match("s", "GET", "/api/x").is_none());
        assert!(mgr.list_rules()[0].enabled); // per-rule state preserved!

        mgr.set_global_enabled(true);
        let outcome = mgr.record_hit(&saved.id);
        assert_eq!(outcome.hit_count, 1);
        assert!(outcome.auto_disabled);
        assert!(mgr.find_match("s", "GET", "/api/x").is_none());

        let reset = mgr.reset_rule_hits(&saved.id).expect("reset");
        assert_eq!(reset.hit_count, 0);
        assert!(reset.enabled);
    }

    #[test]
    fn paused_request_for_ai_redacts_secrets_and_stringifies_utf8() {
        let mgr = BreakpointManager::default();
        let rule = base_rule("/api/*");
        let (paused, _rx) = mgr.register_pause(
            &rule,
            "s".into(),
            "r".into(),
            "POST".into(),
            "/api/login".into(),
            vec![
                ("Authorization".into(), "Bearer super_secret_token".into()),
                ("Cookie".into(), "session=abc123".into()),
                ("Content-Type".into(), "application/json".into()),
            ],
            br#"{"token":"tlp_usr_secret1234567890"}"#.to_vec(),
            1000,
        );
        let ai = paused.for_ai();
        let serialized = ai.to_string();
        assert!(!serialized.contains("super_secret_token"));
        assert!(!serialized.contains("session=abc123"));
        assert!(!serialized.contains("tlp_usr_secret1234567890"));
        assert!(ai.get("body_framed").and_then(|v| v.as_str()).is_some());
    }
}
