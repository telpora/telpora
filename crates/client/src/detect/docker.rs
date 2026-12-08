//! Docker Compose (`compose.yml` / `docker-compose.yml`) exposed host port detection.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// An exposed host port parsed from a Docker Compose file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedDockerPort {
    pub service: String,
    pub host_port: u16,
    pub container_port: u16,
}

/// Scans `cwd` for standard Docker Compose manifests and returns discovered host ports.
#[must_use]
pub fn detect_docker_compose_ports(cwd: &Path) -> Vec<DetectedDockerPort> {
    let candidates = [
        "compose.yml",
        "compose.yaml",
        "docker-compose.yml",
        "docker-compose.yaml",
    ];
    for name in candidates {
        let path = cwd.join(name);
        if let Ok(raw) = fs::read_to_string(&path) {
            let ports = parse_compose_ports(&raw);
            if !ports.is_empty() {
                return ports;
            }
        }
    }
    Vec::new()
}

/// Lightweight indentation-aware parser extracting `services.<name>.ports` mappings
/// (`"8080:80"`, `"127.0.0.1:3000:3000/tcp"`, `${PORT:-8000}:8000`).
#[must_use]
pub fn parse_compose_ports(yaml: &str) -> Vec<DetectedDockerPort> {
    let mut results = Vec::new();
    let mut in_services = false;
    let mut services_indent = 0usize;
    let mut current_service: Option<(String, usize)> = None;
    let mut in_ports = false;
    let mut ports_indent = 0usize;

    for raw_line in yaml.lines() {
        let line_no_comment = raw_line.split('#').next().unwrap_or("");
        let trimmed = line_no_comment.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = line_no_comment.len() - line_no_comment.trim_start().len();

        if trimmed == "services:" {
            in_services = true;
            services_indent = indent;
            current_service = None;
            in_ports = false;
            continue;
        }

        if !in_services {
            continue;
        }

        if indent <= services_indent && trimmed.ends_with(':') {
            in_services = false;
            current_service = None;
            in_ports = false;
            continue;
        }

        if let Some((_, svc_indent)) = current_service
            && indent <= svc_indent
            && trimmed.ends_with(':')
        {
            current_service = None;
            in_ports = false;
        }

        if current_service.is_none() && trimmed.ends_with(':') && !trimmed.starts_with('-') {
            let name = trimmed.trim_end_matches(':').trim().to_owned();
            if !name.is_empty() {
                current_service = Some((name, indent));
                in_ports = false;
            }
            continue;
        }

        if let Some((ref svc_name, svc_indent)) = current_service {
            if indent > svc_indent && trimmed == "ports:" {
                in_ports = true;
                ports_indent = indent;
                continue;
            }
            if in_ports {
                if indent <= ports_indent && !trimmed.starts_with('-') {
                    in_ports = false;
                    continue;
                }
                if let Some(rest) = trimmed.strip_prefix('-') {
                    let spec = rest.trim().trim_matches('"').trim_matches('\'');
                    if let Some((host_port, container_port)) = parse_port_mapping(spec) {
                        results.push(DetectedDockerPort {
                            service: svc_name.clone(),
                            host_port,
                            container_port,
                        });
                    }
                }
            }
        }
    }

    results
}

fn parse_port_mapping(spec: &str) -> Option<(u16, u16)> {
    let without_proto = spec.split('/').next().unwrap_or(spec);
    let parts = split_colon_outside_braces(without_proto);
    match parts.as_slice() {
        [host, container] => Some((parse_port_expr(host)?, parse_port_expr(container)?)),
        [_bind_ip, host, container] => Some((parse_port_expr(host)?, parse_port_expr(container)?)),
        _ => None,
    }
}

fn split_colon_outside_braces(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut brace_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '{' => brace_depth += 1,
            '}' => brace_depth = brace_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            ':' if brace_depth == 0 && bracket_depth == 0 => {
                parts.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

fn parse_port_expr(expr: &str) -> Option<u16> {
    let trimmed = expr.trim();
    if let Ok(port) = trimmed.parse::<u16>() {
        return Some(port);
    }
    // Support `${VAR:-8000}` default syntax.
    if let Some(inner) = trimmed.strip_prefix("${").and_then(|s| s.strip_suffix('}'))
        && let Some((_, default_val)) = inner.split_once(":-")
    {
        return default_val.trim().parse::<u16>().ok();
    }
    None
}
