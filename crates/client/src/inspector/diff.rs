//! Structured HTTP request/response header diff and line-by-line body diff between two
//! captured [`CapturedExchange`] entries.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};

use crate::inspector::CapturedExchange;

/// Change kind for a single header or body diff line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffChangeKind {
    Unchanged,
    Added,
    Removed,
    Changed,
}

/// Header-level comparison entry between left and right exchanges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeaderDiffEntry {
    pub name: String,
    pub kind: DiffChangeKind,
    pub left: Option<String>,
    pub right: Option<String>,
}

/// Single line inside a unified body diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyDiffLine {
    pub kind: DiffChangeKind,
    pub text: String,
}

/// Complete structured comparison between two captured traffic entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryDiffResult {
    pub left_id: String,
    pub right_id: String,
    pub method_changed: bool,
    pub left_method: String,
    pub right_method: String,
    pub path_changed: bool,
    pub left_path: String,
    pub right_path: String,
    pub status_changed: bool,
    pub left_status: u16,
    pub right_status: u16,
    pub duration_delta_ms: i64,
    pub request_headers: Vec<HeaderDiffEntry>,
    pub response_headers: Vec<HeaderDiffEntry>,
    pub request_body_lines: Vec<BodyDiffLine>,
    pub response_body_lines: Vec<BodyDiffLine>,
}

/// Computes a structured header + pretty-printed line-by-line body diff between `left` and `right`.
#[must_use]
pub fn diff_entries(left: &CapturedExchange, right: &CapturedExchange) -> EntryDiffResult {
    let left_req_body = normalize_body_for_diff(&left.request_body);
    let right_req_body = normalize_body_for_diff(&right.request_body);
    let left_resp_body = normalize_body_for_diff(&left.response_body);
    let right_resp_body = normalize_body_for_diff(&right.response_body);

    EntryDiffResult {
        left_id: left.id.to_string(),
        right_id: right.id.to_string(),
        method_changed: left.method != right.method,
        left_method: left.method.clone(),
        right_method: right.method.clone(),
        path_changed: left.path != right.path,
        left_path: left.path.clone(),
        right_path: right.path.clone(),
        status_changed: left.status != right.status,
        left_status: left.status,
        right_status: right.status,
        duration_delta_ms: i64::try_from(right.duration_ms).unwrap_or(i64::MAX)
            - i64::try_from(left.duration_ms).unwrap_or(i64::MAX),
        request_headers: diff_headers(&left.request_headers, &right.request_headers),
        response_headers: diff_headers(&left.response_headers, &right.response_headers),
        request_body_lines: diff_lines(&left_req_body, &right_req_body),
        response_body_lines: diff_lines(&left_resp_body, &right_resp_body),
    }
}

fn diff_headers(left: &[(String, String)], right: &[(String, String)]) -> Vec<HeaderDiffEntry> {
    let mut left_map: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in left {
        left_map.insert(k.to_ascii_lowercase(), v.clone());
    }
    let mut right_map: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in right {
        right_map.insert(k.to_ascii_lowercase(), v.clone());
    }

    let mut keys: Vec<String> = left_map.keys().chain(right_map.keys()).cloned().collect();
    keys.sort();
    keys.dedup();

    keys.into_iter()
        .map(|name| match (left_map.get(&name), right_map.get(&name)) {
            (Some(l), Some(r)) if l == r => HeaderDiffEntry {
                name,
                kind: DiffChangeKind::Unchanged,
                left: Some(l.clone()),
                right: Some(r.clone()),
            },
            (Some(l), Some(r)) => HeaderDiffEntry {
                name,
                kind: DiffChangeKind::Changed,
                left: Some(l.clone()),
                right: Some(r.clone()),
            },
            (Some(l), None) => HeaderDiffEntry {
                name,
                kind: DiffChangeKind::Removed,
                left: Some(l.clone()),
                right: None,
            },
            (None, Some(r)) => HeaderDiffEntry {
                name,
                kind: DiffChangeKind::Added,
                left: None,
                right: Some(r.clone()),
            },
            (None, None) => unreachable!(),
        })
        .collect()
}

fn normalize_body_for_diff(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let raw = String::from_utf8_lossy(bytes);
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Ok(pretty) = serde_json::to_string_pretty(&json)
    {
        return pretty;
    }
    raw.into_owned()
}

fn diff_lines(left: &str, right: &str) -> Vec<BodyDiffLine> {
    if left.is_empty() && right.is_empty() {
        return Vec::new();
    }
    let diff = TextDiff::from_lines(left, right);
    diff.iter_all_changes()
        .map(|change| {
            let kind = match change.tag() {
                ChangeTag::Equal => DiffChangeKind::Unchanged,
                ChangeTag::Insert => DiffChangeKind::Added,
                ChangeTag::Delete => DiffChangeKind::Removed,
            };
            BodyDiffLine {
                kind,
                text: change.value().trim_end_matches('\n').to_owned(),
            }
        })
        .collect()
}
