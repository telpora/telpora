//! Hybrid Multi-Stack Registry, 3-Tier Preset Library, Folder Auto-Detect,
//! Local-Port Health Probes, and `.env` Export Formatting (`D20`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::tunnel::config::{
    ProjectConfig, TunnelConfigEntry, TunnelHeadersConfig, TunnelPolicyConfig,
};

/// Scope of a stack preset in the 3-tier library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetScope {
    System,
    Workspace,
    Local,
}

/// Canonical stack preset record (mirrors `managed/contracts/schemas/presets.json` plus `local`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackPresetRecord {
    pub id: String,
    pub slug: String,
    pub scope: PresetScope,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub toml: String,
    #[serde(default)]
    pub is_featured: bool,
    #[serde(default = "default_sort_order")]
    pub sort_order: u32,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

fn default_category() -> String {
    "fullstack".to_owned()
}

fn default_sort_order() -> u32 {
    100
}

/// Wire payload matching `managed/contracts/schemas/presets.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetCatalogPayload {
    pub presets: Vec<StackPresetRecord>,
}

/// Locally cached remote Cloud preset catalog paired with its HTTP `ETag`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CachedPresetCatalog {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default)]
    pub presets: Vec<StackPresetRecord>,
    #[serde(default)]
    pub fetched_at_ms: i64,
}

/// Hybrid saved stack record persisted in `telporad`'s `state.json`.
///
/// Can be either an app-managed virtual stack (`file_path: None`) or linked to a
/// repository's `telpora.toml` on disk (`file_path: Some("/abs/path/telpora.toml")`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedStack {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub toml: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_slug: Option<String>,
    #[serde(default)]
    pub updated_at_ms: i64,
}

/// Live local-target reachability result for a single tunnel inside a stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetHealth {
    pub key: String,
    pub kind: String,
    pub target: String,
    pub reachable: bool,
    pub detail: String,
}

/// Result of auto-detecting a project folder into a starter stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedStack {
    pub name: String,
    pub description: String,
    pub detected_frameworks: Vec<String>,
    pub toml: String,
    pub config: ProjectConfig,
    pub base_dir: String,
}

/// Returns the 6 curated offline-first built-in system presets (`D20`).
#[must_use]
pub fn builtin_presets() -> Vec<StackPresetRecord> {
    vec![
        StackPresetRecord {
            id: "builtin:nextjs-api".to_owned(),
            slug: "nextjs-api".to_owned(),
            scope: PresetScope::System,
            name: "Next.js + Backend API".to_owned(),
            description: "Expose a Next.js frontend (:3000) alongside a local API server (:8000) with CORS preflight enabled.".to_owned(),
            category: "fullstack".to_owned(),
            tags: vec!["nextjs".to_owned(), "api".to_owned(), "cors".to_owned()],
            toml: "name = \"nextjs-api\"\n\n[tunnels.web]\nkind = \"http\"\ntarget = \"3000\"\nprevent_cors = true\nenv_key = \"NEXT_PUBLIC_APP_URL\"\n\n[tunnels.api]\nkind = \"http\"\ntarget = \"8000\"\nprevent_cors = true\nenv_key = \"NEXT_PUBLIC_API_URL\"\n".to_owned(),
            is_featured: true,
            sort_order: 10,
            read_only: true,
            updated_at: None,
        },
        StackPresetRecord {
            id: "builtin:laravel-vite".to_owned(),
            slug: "laravel-vite".to_owned(),
            scope: PresetScope::System,
            name: "Laravel + Vite + Reverb".to_owned(),
            description: "Full Laravel dev stack exposing PHP app (:8000), Vite HMR (:5173), and Reverb WebSockets (:8080).".to_owned(),
            category: "fullstack".to_owned(),
            tags: vec!["laravel".to_owned(), "vite".to_owned(), "reverb".to_owned()],
            toml: "name = \"laravel-vite\"\n\n[tunnels.app]\nkind = \"http\"\ntarget = \"8000\"\nenv_key = \"APP_URL\"\n\n[tunnels.vite]\nkind = \"http\"\ntarget = \"5173\"\nprevent_cors = true\nenv_key = \"VITE_DEV_SERVER_URL\"\n\n[tunnels.reverb]\nkind = \"http\"\ntarget = \"8080\"\nenv_key = \"REVERB_PUBLIC_URL\"\n".to_owned(),
            is_featured: true,
            sort_order: 20,
            read_only: true,
            updated_at: None,
        },
        StackPresetRecord {
            id: "builtin:stripe-webhooks".to_owned(),
            slug: "stripe-webhooks".to_owned(),
            scope: PresetScope::System,
            name: "Stripe & GitHub Webhooks".to_owned(),
            description: "Local webhook receiver (:8000) with offline inbox replay enabled and placeholder HMAC secret.".to_owned(),
            category: "webhooks".to_owned(),
            tags: vec!["stripe".to_owned(), "github".to_owned(), "webhooks".to_owned()],
            toml: "name = \"webhooks\"\n\n[tunnels.hooks]\nkind = \"http\"\ntarget = \"8000\"\nreplay_inbox = true\nenv_key = \"WEBHOOK_BASE_URL\"\n\n[tunnels.hooks.policy]\nverify_webhook = \"stripe:${STRIPE_WEBHOOK_SECRET}\"\n".to_owned(),
            is_featured: true,
            sort_order: 30,
            read_only: true,
            updated_at: None,
        },
        StackPresetRecord {
            id: "builtin:ai-webhooks".to_owned(),
            slug: "ai-webhooks".to_owned(),
            scope: PresetScope::System,
            name: "AI Agent + Local LLM".to_owned(),
            description: "Expose an AI agent API (:8000) and local Ollama/vLLM endpoint (:11434) with bearer token placeholder.".to_owned(),
            category: "ai".to_owned(),
            tags: vec!["ai".to_owned(), "ollama".to_owned(), "sse".to_owned(), "mcp".to_owned()],
            toml: "name = \"ai-agent\"\n\n[tunnels.agent]\nkind = \"http\"\ntarget = \"8000\"\nprevent_cors = true\nenv_key = \"AGENT_PUBLIC_URL\"\n\n[tunnels.llm]\nkind = \"http\"\ntarget = \"11434\"\nenv_key = \"LLM_PUBLIC_URL\"\n\n[tunnels.llm.policy]\nbearer_token = \"${LLM_GATEWAY_TOKEN}\"\n".to_owned(),
            is_featured: true,
            sort_order: 40,
            read_only: true,
            updated_at: None,
        },
        StackPresetRecord {
            id: "builtin:postgres-redis".to_owned(),
            slug: "postgres-redis".to_owned(),
            scope: PresetScope::System,
            name: "PostgreSQL + Redis TCP".to_owned(),
            description: "Dedicated L4 TCP tunnels for sharing local PostgreSQL (:5432) and Redis (:6379) instances.".to_owned(),
            category: "databases".to_owned(),
            tags: vec!["postgres".to_owned(), "redis".to_owned(), "tcp".to_owned()],
            toml: "name = \"databases\"\n\n[tunnels.postgres]\nkind = \"tcp\"\ntarget = \"127.0.0.1:5432\"\nenv_key = \"PUBLIC_POSTGRES_ADDR\"\n\n[tunnels.redis]\nkind = \"tcp\"\ntarget = \"127.0.0.1:6379\"\nenv_key = \"PUBLIC_REDIS_ADDR\"\n".to_owned(),
            is_featured: false,
            sort_order: 50,
            read_only: true,
            updated_at: None,
        },
        StackPresetRecord {
            id: "builtin:static-spa".to_owned(),
            slug: "static-spa".to_owned(),
            scope: PresetScope::System,
            name: "Static Build / SPA Preview".to_owned(),
            description: "Serve a local ./dist folder directly with SPA index.html fallback for instant client demos.".to_owned(),
            category: "static".to_owned(),
            tags: vec!["static".to_owned(), "spa".to_owned(), "preview".to_owned()],
            toml: "name = \"static-preview\"\n\n[tunnels.site]\nkind = \"http\"\ntarget = \"./dist\"\nspa = true\nenv_key = \"PREVIEW_URL\"\n".to_owned(),
            is_featured: false,
            sort_order: 60,
            read_only: true,
            updated_at: None,
        },
    ]
}

/// Merges 3-tier presets cleanly:
/// - Remote `system` presets override bundled offline presets by slug (falling back to bundled offline).
/// - Remote `workspace` presets appear under `PresetScope::Workspace`.
/// - Local presets appear under `PresetScope::Local`.
#[must_use]
pub fn merge_presets(
    remote: Option<&[StackPresetRecord]>,
    local: &[StackPresetRecord],
) -> Vec<StackPresetRecord> {
    let mut result = Vec::new();
    let mut remote_system_slugs = HashSet::new();

    if let Some(remote_items) = remote {
        for item in remote_items {
            if item.scope == PresetScope::System {
                remote_system_slugs.insert(item.slug.clone());
            }
            result.push(item.clone());
        }
    }

    // Keep offline built-ins when no remote catalog is present or for slugs not supplied remotely.
    for builtin in builtin_presets() {
        if !remote_system_slugs.contains(&builtin.slug) {
            result.push(builtin);
        }
    }

    for item in local {
        let mut owned = item.clone();
        owned.scope = PresetScope::Local;
        owned.read_only = false;
        result.push(owned);
    }

    result.sort_by(|a, b| {
        scope_rank(a.scope)
            .cmp(&scope_rank(b.scope))
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    result
}

const fn scope_rank(scope: PresetScope) -> u8 {
    match scope {
        PresetScope::Workspace => 0,
        PresetScope::Local => 1,
        PresetScope::System => 2,
    }
}

/// Validates and normalizes a preset slug (`lowercase-kebab-case`).
pub fn normalize_preset_slug(raw: &str) -> Result<String, String> {
    let slug = raw.trim().to_ascii_lowercase();
    if slug.is_empty() || slug.len() > 80 {
        return Err("slug must be between 1 and 80 characters".to_owned());
    }
    let valid = slug
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--");
    if !valid {
        return Err("slug must use lowercase letters, numbers, and single hyphens".to_owned());
    }
    Ok(slug)
}

/// Scans a local project folder (`package.json`, `composer.json`, `docker-compose.yml`,
/// `Cargo.toml`, `.env`) and synthesizes a ready-to-launch [`DetectedStack`].
pub fn detect_project_stack(dir: &Path) -> Result<DetectedStack, String> {
    if !dir.is_dir() {
        return Err(format!("'{}' is not a directory", dir.display()));
    }

    let folder_name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(sanitize_stack_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "my-project".to_owned());

    let env_ports = parse_dotenv_ports(&dir.join(".env"));
    let mut tunnels: BTreeMap<String, TunnelConfigEntry> = BTreeMap::new();
    let mut frameworks: Vec<String> = Vec::new();

    // 0. Local dev environment site detection (Lerd, Yerd, Herd, Valet, DDEV, Lando, LocalWP, etc.)
    let local_site = crate::detect::detect_local_site(dir).filter(|s| !s.paused);
    if let Some(ref site) = local_site {
        frameworks.push(site.provider.display_name().to_owned());
        tunnels.insert(
            "app".to_owned(),
            http_entry(&site.url, false, Some("APP_URL")),
        );
    }

    // 1. package.json (Next.js, Vite, Nuxt, Astro, Express/Node)
    let pkg_path = dir.join("package.json");
    if let Ok(raw) = fs::read_to_string(&pkg_path)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
    {
        let has_dep = |name: &str| {
            val.get("dependencies").and_then(|d| d.get(name)).is_some()
                || val
                    .get("devDependencies")
                    .and_then(|d| d.get(name))
                    .is_some()
        };
        if has_dep("next") {
            frameworks.push("Next.js".to_owned());
            let port = env_ports.get("PORT").copied().unwrap_or(3000);
            tunnels.insert(
                "web".to_owned(),
                http_entry(&port.to_string(), true, Some("NEXT_PUBLIC_APP_URL")),
            );
        } else if has_dep("vite") {
            frameworks.push("Vite".to_owned());
            tunnels.insert(
                "vite".to_owned(),
                http_entry("5173", true, Some("VITE_DEV_SERVER_URL")),
            );
        } else if has_dep("nuxt") {
            frameworks.push("Nuxt".to_owned());
            tunnels.insert(
                "web".to_owned(),
                http_entry("3000", true, Some("NUXT_PUBLIC_SITE_URL")),
            );
        } else if has_dep("astro") {
            frameworks.push("Astro".to_owned());
            tunnels.insert("web".to_owned(), http_entry("4321", true, Some("SITE_URL")));
        } else if has_dep("express") || has_dep("fastify") || has_dep("hono") {
            frameworks.push("Node API".to_owned());
            let port = env_ports.get("PORT").copied().unwrap_or(3000);
            tunnels.insert(
                "api".to_owned(),
                http_entry(&port.to_string(), true, Some("API_PUBLIC_URL")),
            );
        }
    }

    // 2. composer.json (Laravel + optional Reverb)
    let composer_path = dir.join("composer.json");
    if let Ok(raw) = fs::read_to_string(&composer_path)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
    {
        let has_req = |name: &str| val.get("require").and_then(|d| d.get(name)).is_some();
        if has_req("laravel/framework") {
            frameworks.push("Laravel".to_owned());
            tunnels
                .entry("app".to_owned())
                .or_insert_with(|| http_entry("8000", false, Some("APP_URL")));
            if has_req("laravel/reverb") {
                frameworks.push("Reverb".to_owned());
                let port = env_ports.get("REVERB_PORT").copied().unwrap_or(8080);
                tunnels.insert(
                    "reverb".to_owned(),
                    http_entry(&port.to_string(), false, Some("REVERB_PUBLIC_URL")),
                );
            }
        }
    }

    // 3. Cargo.toml (Rust backend)
    let cargo_path = dir.join("Cargo.toml");
    if let Ok(raw) = fs::read_to_string(&cargo_path) {
        let lower = raw.to_ascii_lowercase();
        if lower.contains("axum") || lower.contains("actix-web") || lower.contains("rocket") {
            frameworks.push("Rust API".to_owned());
            let port = env_ports.get("PORT").copied().unwrap_or(8080);
            tunnels
                .entry("api".to_owned())
                .or_insert_with(|| http_entry(&port.to_string(), true, Some("API_PUBLIC_URL")));
        }
    }

    // 4. docker-compose.yml / compose.yml (Postgres / Redis / MySQL TCP)
    for compose_name in [
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yml",
        "compose.yaml",
    ] {
        let compose_path = dir.join(compose_name);
        if let Ok(raw) = fs::read_to_string(&compose_path) {
            let lower = raw.to_ascii_lowercase();
            if lower.contains("postgres") {
                frameworks.push("PostgreSQL".to_owned());
                tunnels
                    .entry("postgres".to_owned())
                    .or_insert_with(|| tcp_entry("127.0.0.1:5432", Some("PUBLIC_POSTGRES_ADDR")));
            }
            if lower.contains("redis") {
                frameworks.push("Redis".to_owned());
                tunnels
                    .entry("redis".to_owned())
                    .or_insert_with(|| tcp_entry("127.0.0.1:6379", Some("PUBLIC_REDIS_ADDR")));
            }
            if lower.contains("mysql") || lower.contains("mariadb") {
                frameworks.push("MySQL".to_owned());
                tunnels
                    .entry("mysql".to_owned())
                    .or_insert_with(|| tcp_entry("127.0.0.1:3306", Some("PUBLIC_MYSQL_ADDR")));
            }
            break;
        }
    }

    // 5. Fallback: static ./dist or ./build or default HTTP :3000
    if tunnels.is_empty() {
        if dir.join("dist").is_dir() {
            frameworks.push("Static ./dist".to_owned());
            let mut entry = http_entry("./dist", false, Some("PREVIEW_URL"));
            entry.spa = true;
            tunnels.insert("site".to_owned(), entry);
        } else if dir.join("index.html").is_file() {
            frameworks.push("Static Folder".to_owned());
            let mut entry = http_entry(".", false, Some("PREVIEW_URL"));
            entry.spa = true;
            tunnels.insert("site".to_owned(), entry);
        } else {
            let port = env_ports.get("PORT").copied().unwrap_or(3000);
            tunnels.insert(
                "app".to_owned(),
                http_entry(&port.to_string(), true, Some("APP_URL")),
            );
        }
    }

    let config = ProjectConfig {
        name: Some(folder_name.clone()),
        profile: None,
        region: None,
        proxy: Default::default(),
        tunnels,
    };
    let toml = config.to_toml_string()?;
    let description = if frameworks.is_empty() {
        format!("Auto-detected stack from {}", dir.display())
    } else {
        format!("Detected {} in {}", frameworks.join(" + "), folder_name)
    };

    Ok(DetectedStack {
        name: folder_name,
        description,
        detected_frameworks: frameworks,
        toml,
        config,
        base_dir: dir.display().to_string(),
    })
}

/// Concurrently checks whether each local target inside `config` is currently listening
/// (or exists on disk for static folders), with a fast 150ms TCP timeout per service.
pub async fn probe_stack_targets(
    config: &ProjectConfig,
    base_dir: Option<&Path>,
) -> Vec<TargetHealth> {
    let mut handles = Vec::with_capacity(config.tunnels.len());
    for (key, entry) in &config.tunnels {
        let key = key.clone();
        let kind = entry.kind.clone();
        let target = entry.target.clone();
        let base = base_dir.map(Path::to_path_buf);

        handles.push(tokio::spawn(async move {
            probe_single_target(key, kind, target, base.as_deref()).await
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(item) = h.await {
            results.push(item);
        }
    }
    results
}

async fn probe_single_target(
    key: String,
    kind: String,
    target: String,
    base_dir: Option<&Path>,
) -> TargetHealth {
    let trimmed = target.trim();

    // Check static directory targets first (including Windows C:\ / C:/ and relative paths).
    if !kind.eq_ignore_ascii_case("tcp") && crate::looks_like_filesystem_path(trimmed) {
        let candidate = {
            let p = Path::new(trimmed);
            if p.is_absolute() {
                p.to_path_buf()
            } else if let Some(b) = base_dir {
                b.join(p)
            } else {
                p.to_path_buf()
            }
        };
        let exists = candidate.is_dir();
        return TargetHealth {
            key,
            kind: "static".to_owned(),
            target,
            reachable: exists,
            detail: if exists {
                format!("Folder ready ({})", candidate.display())
            } else {
                format!("Folder not found ({})", candidate.display())
            },
        };
    }

    let addrs = resolve_probe_addrs(trimmed);
    if addrs.is_empty() {
        return TargetHealth {
            key,
            kind,
            target,
            reachable: false,
            detail: "Invalid local target address".to_owned(),
        };
    }

    for addr in &addrs {
        if let Ok(Ok(_)) = timeout(Duration::from_millis(150), TcpStream::connect(addr)).await {
            return TargetHealth {
                key,
                kind,
                target,
                reachable: true,
                detail: format!("Listening on {addr}"),
            };
        }
    }

    TargetHealth {
        key,
        kind,
        target,
        reachable: false,
        detail: format!("Not listening on {}", addrs[0]),
    }
}

fn resolve_probe_addrs(raw: &str) -> Vec<String> {
    if let Ok(port) = raw.parse::<u16>() {
        return vec![format!("127.0.0.1:{port}"), format!("[::1]:{port}")];
    }
    if let Ok(url) = url::Url::parse(raw)
        && let Some(host) = url.host_str()
        && let Some(port) = url.port_or_known_default()
    {
        return vec![format!("{host}:{port}")];
    }
    let host_only = raw.split('/').next().unwrap_or(raw).trim();
    if !host_only.contains(':') && !host_only.is_empty() {
        let port = if crate::detect::has_local_tls_cert(host_only) {
            443
        } else {
            80
        };
        return vec![format!("{host_only}:{port}")];
    }
    if raw.contains(':') {
        return vec![raw.to_owned()];
    }
    Vec::new()
}

/// Formats ready-to-paste `.env` export lines for a running stack's public URLs.
#[must_use]
pub fn format_stack_env_exports(config: &ProjectConfig, public_urls: &[String]) -> String {
    let mut lines = Vec::new();
    for (idx, (key, entry)) in config.tunnels.iter().enumerate() {
        let Some(url) = public_urls.get(idx) else {
            continue;
        };
        let raw_env_name = entry
            .env_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{key}_URL"));
        let mut env_name: String = raw_env_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect();
        if env_name.is_empty() || env_name.as_bytes()[0].is_ascii_digit() {
            env_name.insert(0, '_');
        }
        let clean_url = url.trim().replace(['\r', '\n', '\0'], "");
        let formatted_val = if clean_url
            .chars()
            .any(|c| c.is_whitespace() || c == '#' || c == '"' || c == '\'')
        {
            format!(
                "\"{}\"",
                clean_url.replace('\\', "\\\\").replace('"', "\\\"")
            )
        } else {
            clean_url
        };
        lines.push(format!("{env_name}={formatted_val}"));
    }
    lines.join("\n")
}

fn http_entry(target: &str, prevent_cors: bool, env_key: Option<&str>) -> TunnelConfigEntry {
    TunnelConfigEntry {
        kind: "http".to_owned(),
        target: target.to_owned(),
        subdomain: None,
        domain: None,
        port: None,
        host_header: None,
        spa: false,
        dir_listing: false,
        prevent_cors,
        env_key: env_key.map(str::to_owned),
        replay_inbox: true,
        routes: Vec::new(),
        headers: TunnelHeadersConfig::default(),
        policy: TunnelPolicyConfig::default(),
        proxy: None,
    }
}

fn tcp_entry(target: &str, env_key: Option<&str>) -> TunnelConfigEntry {
    TunnelConfigEntry {
        kind: "tcp".to_owned(),
        target: target.to_owned(),
        subdomain: None,
        domain: None,
        port: None,
        host_header: None,
        spa: false,
        dir_listing: false,
        prevent_cors: false,
        env_key: env_key.map(str::to_owned),
        replay_inbox: false,
        routes: Vec::new(),
        headers: TunnelHeadersConfig::default(),
        policy: TunnelPolicyConfig::default(),
        proxy: None,
    }
}

fn sanitize_stack_name(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned()
}

fn parse_dotenv_ports(path: &Path) -> HashMap<String, u16> {
    let mut map = HashMap::new();
    let Ok(raw) = fs::read_to_string(path) else {
        return map;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=')
            && let Ok(port) = v.trim().trim_matches('"').trim_matches('\'').parse::<u16>()
        {
            map.insert(k.trim().to_owned(), port);
        }
    }
    map
}
