//! TOML-driven webhook & AI protocol decoders (16 built-in providers + user-supplied
//! `<config_dir>/decoders/*.toml` files with validation, hot-reload, and live sample testing).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Result};

/// Built-in webhook & AI protocol TOML decoder catalog (16 providers: 11 webhooks + 5 AI/Agent).
const BUILTIN_DECODERS_TOML: &str = r#"
[[decoders]]
name = "stripe"
display_name = "Stripe"
category = "webhook"
header_match = "stripe-signature"
event_json_path = "type"
delivery_id_json_path = "id"
summary_json_paths = ["data.object.id", "data.object.status", "data.object.amount"]

[[decoders]]
name = "github"
display_name = "GitHub"
category = "webhook"
header_match = "x-github-event"
event_header = "x-github-event"
delivery_id_header = "x-github-delivery"
summary_json_paths = ["action", "repository.full_name", "sender.login"]

[[decoders]]
name = "polar"
display_name = "Polar"
category = "webhook"
header_match = "webhook-signature"
event_json_path = "type"
delivery_id_header = "webhook-id"
summary_json_paths = ["data.id", "data.status", "data.customer_id"]

[[decoders]]
name = "dodo"
display_name = "Dodo Payments"
category = "webhook"
match_headers = ["dodo-signature", "x-dodo-signature"]
event_json_path = "type"
delivery_id_header = "webhook-id"
summary_json_paths = ["data.subscription_id", "data.payment_id", "data.status"]

[[decoders]]
name = "shopify"
display_name = "Shopify"
category = "webhook"
header_match = "x-shopify-topic"
event_header = "x-shopify-topic"
delivery_id_header = "x-shopify-webhook-id"
summary_json_paths = ["id", "name", "financial_status"]

[[decoders]]
name = "slack"
display_name = "Slack"
category = "webhook"
header_match = "x-slack-signature"
event_json_path = "event.type"
delivery_id_json_path = "event_id"
summary_json_paths = ["type", "team_id", "event.channel"]

[[decoders]]
name = "twilio"
display_name = "Twilio"
category = "webhook"
header_match = "x-twilio-signature"
event_json_path = "SmsStatus"
delivery_id_json_path = "MessageSid"
summary_json_paths = ["CallSid", "CallStatus", "From", "To"]

[[decoders]]
name = "clerk"
display_name = "Clerk"
category = "webhook"
header_match = "svix-signature"
event_json_path = "type"
delivery_id_header = "svix-id"
summary_json_paths = ["data.id", "object"]

[[decoders]]
name = "linear"
display_name = "Linear"
category = "webhook"
header_match = "linear-signature"
event_json_path = "type"
delivery_id_header = "linear-delivery"
summary_json_paths = ["action", "data.identifier", "data.title"]

[[decoders]]
name = "paddle"
display_name = "Paddle"
category = "webhook"
header_match = "paddle-signature"
event_json_path = "event_type"
delivery_id_json_path = "event_id"
summary_json_paths = ["data.id", "data.status", "data.subscription_id"]

[[decoders]]
name = "resend"
display_name = "Resend"
category = "webhook"
header_match = "resend-signature"
event_json_path = "type"
delivery_id_json_path = "data.email_id"
summary_json_paths = ["data.from", "data.subject"]

[[decoders]]
name = "openai"
display_name = "OpenAI API"
category = "ai"
path_contains = "/v1/chat/completions"
event_json_path = "model"
delivery_id_header = "x-request-id"
summary_json_paths = ["model", "stream", "usage.total_tokens"]

[[decoders]]
name = "anthropic"
display_name = "Anthropic API"
category = "ai"
header_match = "anthropic-version"
event_json_path = "model"
delivery_id_header = "request-id"
summary_json_paths = ["model", "max_tokens", "stop_reason"]

[[decoders]]
name = "gemini"
display_name = "Google Gemini"
category = "ai"
path_contains = "generateContent"
event_json_path = "modelVersion"
delivery_id_header = "x-goog-request-params"
summary_json_paths = ["modelVersion", "usageMetadata.totalTokenCount"]

[[decoders]]
name = "mcp"
display_name = "MCP JSON-RPC"
category = "ai"
header_match = "mcp-session-id"
event_json_path = "method"
delivery_id_json_path = "id"
summary_json_paths = ["jsonrpc", "method", "params.name"]

[[decoders]]
name = "a2a"
display_name = "A2A Agent Protocol"
category = "ai"
path_contains = "/.well-known/agent.json"
event_json_path = "method"
delivery_id_json_path = "id"
summary_json_paths = ["name", "version", "params.id"]
"#;

/// Declarative TOML decoder specification for a webhook or AI protocol provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookDecoderSpec {
    pub name: String,
    pub display_name: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub header_match: Option<String>,
    #[serde(default)]
    pub match_headers: Vec<String>,
    #[serde(default)]
    pub path_contains: Option<String>,
    #[serde(default)]
    pub event_header: Option<String>,
    #[serde(default)]
    pub event_json_path: Option<String>,
    #[serde(default, alias = "id_header")]
    pub delivery_id_header: Option<String>,
    #[serde(default, alias = "id_json_path")]
    pub delivery_id_json_path: Option<String>,
    #[serde(default)]
    pub summary_json_paths: Vec<String>,
}

fn default_category() -> String {
    "webhook".to_owned()
}

/// Summary metadata for listing built-in & custom decoders in CLI/Desktop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecoderSummary {
    pub name: String,
    pub display_name: String,
    pub category: String,
    pub builtin: bool,
    pub header_match: Option<String>,
    pub path_contains: Option<String>,
    pub raw_toml: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DecoderCatalogFile {
    #[serde(default)]
    decoders: Vec<WebhookDecoderSpec>,
}

/// Decoded webhook or AI protocol summary attached to a captured inspector exchange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodedWebhook {
    pub provider: String,
    pub display_name: String,
    #[serde(default = "default_category")]
    pub category: String,
    pub event_type: Option<String>,
    pub delivery_id: Option<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    #[serde(default)]
    pub summary: Vec<(String, String)>,
}

/// Registry holding built-in and custom user TOML decoders.
#[derive(Debug, Clone, Default)]
pub struct DecoderRegistry {
    specs: Vec<WebhookDecoderSpec>,
    builtin_names: Vec<String>,
}

impl DecoderRegistry {
    /// Default directory for user-supplied custom decoders (`<config_dir>/telpora/decoders/`).
    pub fn default_custom_dir() -> Result<PathBuf> {
        Ok(crate::resolve_config_dir()?.join("decoders"))
    }

    /// Creates an empty registry.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Creates a registry preloaded with all 16 built-in TOML decoders.
    #[must_use]
    pub fn with_builtins() -> Self {
        let mut reg = Self::empty();
        reg.load_toml_str(BUILTIN_DECODERS_TOML)
            .expect("built-in TOML decoder catalog must be valid");
        reg.builtin_names = reg.specs.iter().map(|s| s.name.clone()).collect();
        reg
    }

    /// Loads built-in decoders plus all custom `*.toml` decoders from the default user directory.
    #[must_use]
    pub fn load_default() -> Self {
        let mut reg = Self::with_builtins();
        if let Ok(dir) = Self::default_custom_dir() {
            let _ = reg.load_toml_dir(&dir);
        }
        reg
    }

    /// Registers or replaces a decoder spec by `name`.
    pub fn register(&mut self, spec: WebhookDecoderSpec) {
        if let Some(existing) = self.specs.iter_mut().find(|s| s.name == spec.name) {
            *existing = spec;
        } else {
            self.specs.push(spec);
        }
    }

    /// Parses a TOML string containing either `[[decoders]]` or a single decoder table.
    pub fn parse_toml_str(toml_src: &str) -> Result<Vec<WebhookDecoderSpec>> {
        if let Ok(catalog) = toml::from_str::<DecoderCatalogFile>(toml_src)
            && !catalog.decoders.is_empty()
        {
            for spec in &catalog.decoders {
                validate_spec(spec)?;
            }
            return Ok(catalog.decoders);
        }
        let single: WebhookDecoderSpec = toml::from_str(toml_src)
            .map_err(|e| Error::Decoder(format!("invalid decoder TOML: {e}")))?;
        validate_spec(&single)?;
        Ok(vec![single])
    }

    /// Loads one or more decoder specs from a TOML string into this registry.
    pub fn load_toml_str(&mut self, toml_src: &str) -> Result<usize> {
        let specs = Self::parse_toml_str(toml_src)?;
        let count = specs.len();
        for spec in specs {
            self.register(spec);
        }
        Ok(count)
    }

    /// Loads all `*.toml` decoder files from `dir` (if present).
    pub fn load_toml_dir(&mut self, dir: &Path) -> Result<usize> {
        if !dir.exists() {
            return Ok(0);
        }
        let mut loaded = 0usize;
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
            .filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
            })
            .collect();
        entries.sort();

        for path in entries {
            let Ok(raw) = fs::read_to_string(&path) else {
                tracing::warn!(path = %path.display(), "skipping unreadable custom decoder file");
                continue;
            };
            match self.load_toml_str(&raw) {
                Ok(n) => loaded += n,
                Err(err) => {
                    tracing::warn!(path = %path.display(), error = %err, "skipping malformed custom decoder file");
                }
            }
        }
        Ok(loaded)
    }

    /// Saves a validated custom decoder TOML file into `dir/<name>.toml`.
    pub fn save_custom_to_dir(dir: &Path, name: &str, toml_src: &str) -> Result<PathBuf> {
        let specs = Self::parse_toml_str(toml_src)?;
        let safe = sanitize_decoder_filename(name)?;
        if specs.is_empty() {
            return Err(Error::Decoder("TOML contains no decoder specs".into()));
        }
        let target = dir.join(format!("{safe}.toml"));
        crate::write_config_file_atomic(&target, toml_src.as_bytes())?;
        Ok(target)
    }

    /// Deletes a custom decoder file `dir/<name>.toml`.
    pub fn delete_custom_from_dir(dir: &Path, name: &str) -> Result<bool> {
        let safe = sanitize_decoder_filename(name)?;
        let target = dir.join(format!("{safe}.toml"));
        if target.exists() {
            fs::remove_file(&target)?;
            return Ok(true);
        }
        // Fallback (`POST-M30`): if the file was saved under a filename differing from its TOML `name`,
        // locate and delete the matching `.toml` spec in `dir`.
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("toml") {
                    continue;
                }
                if let Ok(raw) = fs::read_to_string(&p)
                    && let Ok(spec) = toml::from_str::<WebhookDecoderSpec>(&raw)
                    && spec.name.eq_ignore_ascii_case(name.trim())
                {
                    fs::remove_file(&p)?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Returns all loaded specs.
    #[must_use]
    pub fn specs(&self) -> &[WebhookDecoderSpec] {
        &self.specs
    }

    /// Returns summaries of all loaded decoders (attaching raw TOML for custom files in `custom_dir`).
    #[must_use]
    pub fn summaries(&self, custom_dir: Option<&Path>) -> Vec<DecoderSummary> {
        self.specs
            .iter()
            .map(|spec| {
                let builtin = self.builtin_names.iter().any(|b| b == &spec.name);
                let raw_toml = if !builtin {
                    custom_dir.and_then(|d| {
                        let safe = sanitize_decoder_filename(&spec.name).ok();
                        let candidates = [
                            Some(d.join(format!("{}.toml", spec.name))),
                            safe.map(|s| d.join(format!("{s}.toml"))),
                        ];
                        for cand in candidates.into_iter().flatten() {
                            if let Ok(text) = fs::read_to_string(&cand) {
                                return Some(text);
                            }
                        }
                        if let Ok(entries) = fs::read_dir(d) {
                            for entry in entries.flatten() {
                                let p = entry.path();
                                let ext_ok = p
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"));
                                if ext_ok
                                    && let Ok(text) = fs::read_to_string(&p)
                                    && let Ok(specs) = Self::parse_toml_str(&text)
                                    && specs.iter().any(|s| s.name == spec.name)
                                {
                                    return Some(text);
                                }
                            }
                        }
                        None
                    })
                } else {
                    toml::to_string_pretty(spec).ok()
                };
                DecoderSummary {
                    name: spec.name.clone(),
                    display_name: spec.display_name.clone(),
                    category: spec.category.clone(),
                    builtin,
                    header_match: spec.header_match.clone(),
                    path_contains: spec.path_contains.clone(),
                    raw_toml,
                }
            })
            .collect()
    }

    /// Attempts to decode an HTTP request using headers and body (legacy path-agnostic API).
    #[must_use]
    pub fn decode(&self, headers: &[(String, String)], body: &[u8]) -> Option<DecodedWebhook> {
        self.decode_with_path("", headers, body)
    }

    /// Attempts to decode an HTTP request using path, headers, and body.
    #[must_use]
    pub fn decode_with_path(
        &self,
        path: &str,
        headers: &[(String, String)],
        body: &[u8],
    ) -> Option<DecodedWebhook> {
        let json_body: Option<Value> = serde_json::from_slice(body).ok();

        for spec in &self.specs {
            let header_ok = spec
                .header_match
                .as_deref()
                .is_some_and(|h| find_header(headers, h).is_some())
                || spec
                    .match_headers
                    .iter()
                    .any(|h| find_header(headers, h).is_some());
            let path_ok = spec
                .path_contains
                .as_deref()
                .is_some_and(|needle| !path.is_empty() && path.contains(needle));

            // Also match JSON-RPC MCP requests by body shape when header isn't set.
            let mcp_jsonrpc_ok = spec.name == "mcp"
                && json_body.as_ref().is_some_and(|v| {
                    v.get("jsonrpc").and_then(Value::as_str) == Some("2.0")
                        && v.get("method").and_then(Value::as_str).is_some_and(|m| {
                            m.starts_with("tools/")
                                || m.starts_with("resources/")
                                || m.starts_with("prompts/")
                                || m == "initialize"
                        })
                });

            if !header_ok && !path_ok && !mcp_jsonrpc_ok {
                continue;
            }

            let event_type = spec
                .event_header
                .as_deref()
                .and_then(|h| find_header(headers, h).map(str::to_owned))
                .or_else(|| {
                    spec.event_json_path
                        .as_deref()
                        .and_then(|p| json_body.as_ref().and_then(|v| lookup_json_path(v, p)))
                });

            let delivery_id = spec
                .delivery_id_header
                .as_deref()
                .and_then(|h| find_header(headers, h).map(str::to_owned))
                .or_else(|| {
                    spec.delivery_id_json_path
                        .as_deref()
                        .and_then(|p| json_body.as_ref().and_then(|v| lookup_json_path(v, p)))
                });

            let mut summary = Vec::new();
            let mut fields = BTreeMap::new();
            if let Some(root) = &json_body {
                for p in &spec.summary_json_paths {
                    if let Some(val) = lookup_json_path(root, p) {
                        fields.insert(p.clone(), val.clone());
                        summary.push((p.clone(), val));
                    }
                }
            }

            return Some(DecodedWebhook {
                provider: spec.name.clone(),
                display_name: spec.display_name.clone(),
                category: spec.category.clone(),
                event_type,
                delivery_id,
                fields,
                summary,
            });
        }

        None
    }
}

/// Validates a decoder specification's required fields and matchers (shared with `toml_lint`).
pub fn validate_decoder_spec(spec: &WebhookDecoderSpec) -> Result<()> {
    if spec.name.trim().is_empty() {
        return Err(Error::Decoder("decoder 'name' must not be empty".into()));
    }
    if spec.display_name.trim().is_empty() {
        return Err(Error::Decoder(
            "decoder 'display_name' must not be empty".into(),
        ));
    }
    if spec.header_match.is_none() && spec.match_headers.is_empty() && spec.path_contains.is_none()
    {
        return Err(Error::Decoder(format!(
            "decoder '{}' must define at least 'header_match', 'match_headers', or 'path_contains'",
            spec.name
        )));
    }
    Ok(())
}

/// Validates and normalizes a decoder slug (`1..=64` ASCII `[a-z0-9_-]`, shared with `toml_lint`).
pub fn validate_decoder_name(name: &str) -> Result<String> {
    let trimmed = name.trim().to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(Error::Decoder(
            "decoder name must be 1..=64 ASCII alphanumeric, '-' or '_' characters".into(),
        ));
    }
    Ok(trimmed)
}

fn validate_spec(spec: &WebhookDecoderSpec) -> Result<()> {
    validate_decoder_spec(spec)
}

fn sanitize_decoder_filename(name: &str) -> Result<String> {
    validate_decoder_name(name)
}

fn find_header<'a>(headers: &'a [(String, String)], target: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(target))
        .map(|(_, v)| v.as_str())
}

fn lookup_json_path(root: &Value, path: &str) -> Option<String> {
    let mut current = root;
    for segment in path.split('.') {
        current = current.get(segment)?;
    }
    match current {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}
