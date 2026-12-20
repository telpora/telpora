//! Docker / Podman Compose (`compose.yml`, `docker-compose.yml`, `podman-compose.yml`)
//! exposed host port detection with `.env` variable interpolation (e.g. Laravel Sail)
//! and OrbStack `dev.orbstack.domains` custom domain label detection.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, parse_dotenv_map, qualify_domain,
    read_config_bounded, site_name_from_domain,
};

const COMPOSE_CANDIDATES: &[&str] = &[
    "compose.yml",
    "compose.yaml",
    "docker-compose.yml",
    "docker-compose.yaml",
    "podman-compose.yml",
    "podman-compose.yaml",
];

/// An exposed host port parsed from a Docker or Podman Compose file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedDockerPort {
    pub service: String,
    pub host_port: u16,
    pub container_port: u16,
}

/// Scans `cwd` for standard Docker/Podman Compose manifests and returns discovered host ports,
/// interpolating variables from `cwd/.env` when present (e.g. Laravel Sail `APP_PORT`).
#[must_use]
pub fn detect_docker_compose_ports(cwd: &Path) -> Vec<DetectedDockerPort> {
    let env_map = parse_dotenv_map(&cwd.join(".env"));
    for name in COMPOSE_CANDIDATES {
        let path = cwd.join(name);
        if let Some(raw) = read_config_bounded(&path) {
            let ports = parse_compose_ports_with_env(&raw, &env_map);
            if !ports.is_empty() {
                return ports;
            }
        }
    }
    Vec::new()
}

/// Detects an OrbStack custom domain (`dev.orbstack.domains`) in a Compose file when
/// OrbStack is installed (`~/.orbstack` exists on macOS).
#[must_use]
pub fn detect_orbstack_compose_site(cwd: &Path) -> Option<LocalSite> {
    let orb_installed = dirs::home_dir().is_some_and(|h| h.join(".orbstack").is_dir());
    detect_orbstack_compose_site_in(cwd, orb_installed)
}

/// Testable variant of [`detect_orbstack_compose_site`].
#[must_use]
pub fn detect_orbstack_compose_site_in(cwd: &Path, orbstack_installed: bool) -> Option<LocalSite> {
    if !orbstack_installed {
        return None;
    }
    for name in COMPOSE_CANDIDATES {
        let path = cwd.join(name);
        if let Some(raw) = read_config_bounded(&path) {
            let domains = parse_orbstack_domains(&raw);
            let mut iter = domains.into_iter();
            if let Some(primary) = iter.next() {
                let (url, port) = build_site_url(&primary, true, 80, 443);
                return Some(LocalSite {
                    provider: LocalProvider::OrbStack,
                    site_name: site_name_from_domain(&primary),
                    domain: primary,
                    extra_domains: iter.collect(),
                    url,
                    tls: true,
                    port,
                    path: crate::clean_canonical(cwd.to_path_buf()),
                    paused: false,
                    explicit: true,
                    detail: Some("Compose".to_owned()),
                });
            }
        }
    }
    None
}

/// Extracts concrete `dev.orbstack.domains` hostnames from Compose labels.
#[must_use]
pub fn parse_orbstack_domains(yaml: &str) -> Vec<String> {
    let mut domains = Vec::new();
    for raw_line in yaml.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        let cleaned = line
            .strip_prefix('-')
            .unwrap_or(line)
            .trim()
            .trim_matches('"')
            .trim_matches('\'');
        let rest = cleaned
            .strip_prefix("dev.orbstack.domains=")
            .or_else(|| cleaned.strip_prefix("dev.orbstack.domains:"));
        if let Some(val) = rest {
            for raw_dom in val.trim().trim_matches('"').trim_matches('\'').split(',') {
                if let Some(q) = qualify_domain(raw_dom, "orb.local")
                    && !domains.contains(&q)
                {
                    domains.push(q);
                }
            }
        }
    }
    domains
}

/// Lightweight indentation-aware parser extracting `services.<name>.ports` mappings
/// (`"8080:80"`, `"127.0.0.1:3000:3000/tcp"`, `${PORT:-8000}:8000`).
#[must_use]
pub fn parse_compose_ports(yaml: &str) -> Vec<DetectedDockerPort> {
    parse_compose_ports_with_env(yaml, &HashMap::new())
}

/// Parses Compose `ports:` mappings while resolving `${VAR}`, `$VAR`, `${VAR:-default}`,
/// and `${VAR-default}` against `env_map`.
#[must_use]
pub fn parse_compose_ports_with_env(
    yaml: &str,
    env_map: &HashMap<String, String>,
) -> Vec<DetectedDockerPort> {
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
                    if let Some((host_port, container_port)) = parse_port_mapping(spec, env_map) {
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

fn parse_port_mapping(spec: &str, env_map: &HashMap<String, String>) -> Option<(u16, u16)> {
    let without_proto = spec.split('/').next().unwrap_or(spec);
    let parts = split_colon_outside_braces(without_proto);
    match parts.as_slice() {
        [host, container] => Some((
            parse_port_expr(host, env_map)?,
            parse_port_expr(container, env_map)?,
        )),
        [_bind_ip, host, container] => Some((
            parse_port_expr(host, env_map)?,
            parse_port_expr(container, env_map)?,
        )),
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

fn parse_port_expr(expr: &str, env_map: &HashMap<String, String>) -> Option<u16> {
    let trimmed = expr.trim();
    if let Ok(port) = trimmed.parse::<u16>() {
        return Some(port);
    }
    if let Some(inner) = trimmed.strip_prefix("${").and_then(|s| s.strip_suffix('}')) {
        if let Some((var_name, default_val)) = inner.split_once(":-") {
            if let Some(v) = env_map.get(var_name.trim()).filter(|v| !v.is_empty())
                && let Ok(p) = v.trim().parse::<u16>()
            {
                return Some(p);
            }
            return default_val.trim().parse::<u16>().ok();
        }
        if let Some((var_name, default_val)) = inner.split_once('-') {
            if let Some(v) = env_map.get(var_name.trim())
                && let Ok(p) = v.trim().parse::<u16>()
            {
                return Some(p);
            }
            return default_val.trim().parse::<u16>().ok();
        }
        return env_map
            .get(inner.trim())
            .and_then(|v| v.trim().parse::<u16>().ok());
    }
    if let Some(var_name) = trimmed.strip_prefix('$') {
        return env_map
            .get(var_name.trim())
            .and_then(|v| v.trim().parse::<u16>().ok());
    }
    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn compose_interpolates_dotenv_for_laravel_sail_and_podman() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join(".env"), "APP_PORT=8085\nVITE_PORT=5179\n").unwrap();
        fs::write(
            tmp.path().join("podman-compose.yml"),
            r#"
services:
  laravel.test:
    ports:
      - '${APP_PORT:-80}:80'
      - '${VITE_PORT:-5173}:${VITE_PORT:-5173}'
"#,
        )
        .unwrap();

        let ports = detect_docker_compose_ports(tmp.path());
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].host_port, 8085);
        assert_eq!(ports[0].container_port, 80);
        assert_eq!(ports[1].host_port, 5179);
    }

    #[test]
    fn orbstack_detects_custom_domain_labels() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(
            tmp.path().join("compose.yml"),
            r#"
services:
  web:
    image: nginx
    labels:
      - dev.orbstack.domains=myapp.local,*.myapp.local,api.myapp.local
"#,
        )
        .unwrap();

        assert!(detect_orbstack_compose_site_in(tmp.path(), false).is_none());
        let hit = detect_orbstack_compose_site_in(tmp.path(), true).unwrap();
        assert_eq!(hit.provider, LocalProvider::OrbStack);
        assert_eq!(hit.domain, "myapp.local");
        assert_eq!(hit.url, "https://myapp.local");
        assert_eq!(hit.extra_domains, vec!["api.myapp.local"]);
    }
}
