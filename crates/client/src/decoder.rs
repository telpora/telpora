//! TOML-driven webhook decoders (built-in Stripe, GitHub, Polar, Dodo, Slack + custom TOML loader).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Result};

const BUILTIN_DECODERS_TOML: &str = r#"
[[decoders]]
name = "stripe"
display_name = "Stripe"
match_headers = ["stripe-signature"]
event_json_path = "type"
id_json_path = "id"
summary_json_paths = ["api_version", "livemode", "data.object.id"]

[[decoders]]
name = "github"
display_name = "GitHub"
match_headers = ["x-github-event"]
event_header = "x-github-event"
id_header = "x-github-delivery"
summary_json_paths = ["action", "repository.full_name", "sender.login"]

[[decoders]]
name = "polar"
display_name = "Polar"
match_headers = ["webhook-signature", "webhook-id"]
event_json_path = "type"
id_header = "webhook-id"
summary_json_paths = ["data.id", "data.status"]

[[decoders]]
name = "dodo"
display_name = "Dodo Payments"
match_headers = ["x-dodo-signature"]
event_json_path = "type"
id_json_path = "business_id"
summary_json_paths = ["data.payment_id", "data.subscription_id", "data.status"]

[[decoders]]
name = "slack"
display_name = "Slack"
match_headers = ["x-slack-signature"]
event_json_path = "event.type"
id_json_path = "event_id"
summary_json_paths = ["type", "team_id", "event.channel"]
"#;

/// Declarative TOML specification for a webhook provider decoder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookDecoderSpec {
    pub name: String,
    pub display_name: String,
    /// All listed headers must be present (case-insensitive) for this decoder to match.
    pub match_headers: Vec<String>,
    #[serde(default)]
    pub event_header: Option<String>,
    #[serde(default)]
    pub event_json_path: Option<String>,
    #[serde(default)]
    pub id_header: Option<String>,
    #[serde(default)]
    pub id_json_path: Option<String>,
    #[serde(default)]
    pub summary_json_paths: Vec<String>,
}

/// Decoded webhook summary attached to an inspected HTTP exchange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodedWebhook {
    pub provider: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_id: Option<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct DecodersBundle {
    decoders: Vec<WebhookDecoderSpec>,
}

/// Registry of TOML-driven webhook decoders.
#[derive(Debug, Clone, Default)]
pub struct DecoderRegistry {
    specs: Vec<WebhookDecoderSpec>,
}

impl DecoderRegistry {
    /// Creates an empty decoder registry.
    #[must_use]
    pub fn empty() -> Self {
        Self { specs: Vec::new() }
    }

    /// Creates a registry preloaded with built-in TOML decoders (Stripe, GitHub, Polar, Dodo, Slack).
    #[must_use]
    pub fn with_builtins() -> Self {
        let mut reg = Self::empty();
        // Built-in TOML is compile-time constant and verified by tests.
        let _ = reg.load_toml_str(BUILTIN_DECODERS_TOML);
        reg
    }

    /// Registers a single decoder spec (replaces any existing spec with the same `name`).
    pub fn register(&mut self, spec: WebhookDecoderSpec) {
        if let Some(existing) = self.specs.iter_mut().find(|s| s.name == spec.name) {
            *existing = spec;
        } else {
            self.specs.push(spec);
        }
    }

    /// Loads one or more decoders from a TOML string.
    ///
    /// Supports either a multi-decoder `[[decoders]]` array or a single top-level decoder table.
    pub fn load_toml_str(&mut self, toml_src: &str) -> Result<usize> {
        if let Ok(bundle) = toml::from_str::<DecodersBundle>(toml_src) {
            let count = bundle.decoders.len();
            for spec in bundle.decoders {
                self.validate_and_register(spec)?;
            }
            return Ok(count);
        }
        let single: WebhookDecoderSpec = toml::from_str(toml_src)?;
        self.validate_and_register(single)?;
        Ok(1)
    }

    /// Loads all `*.toml` decoder files from `dir` in sorted filename order.
    pub fn load_toml_dir(&mut self, dir: &Path) -> Result<usize> {
        if !dir.exists() {
            return Ok(0);
        }
        let mut paths = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                paths.push(path);
            }
        }
        paths.sort();

        let mut loaded = 0;
        for path in paths {
            let raw = fs::read_to_string(&path)?;
            loaded += self.load_toml_str(&raw)?;
        }
        Ok(loaded)
    }

    /// Returns all currently registered decoder specs.
    #[must_use]
    pub fn specs(&self) -> &[WebhookDecoderSpec] {
        &self.specs
    }

    /// Attempts to decode an HTTP request using the first matching webhook decoder.
    #[must_use]
    pub fn decode(&self, headers: &[(String, String)], body: &[u8]) -> Option<DecodedWebhook> {
        let json_body: Option<Value> = serde_json::from_slice(body).ok();

        for spec in &self.specs {
            if spec.match_headers.is_empty() {
                continue;
            }
            let matched = spec
                .match_headers
                .iter()
                .all(|required| find_header(headers, required).is_some());
            if !matched {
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
                .id_header
                .as_deref()
                .and_then(|h| find_header(headers, h).map(str::to_owned))
                .or_else(|| {
                    spec.id_json_path
                        .as_deref()
                        .and_then(|p| json_body.as_ref().and_then(|v| lookup_json_path(v, p)))
                });

            let mut fields = BTreeMap::new();
            if let Some(ref val) = json_body {
                for path in &spec.summary_json_paths {
                    if let Some(extracted) = lookup_json_path(val, path) {
                        fields.insert(path.clone(), extracted);
                    }
                }
            }

            return Some(DecodedWebhook {
                provider: spec.name.clone(),
                display_name: spec.display_name.clone(),
                event_type,
                delivery_id,
                fields,
            });
        }
        None
    }

    fn validate_and_register(&mut self, spec: WebhookDecoderSpec) -> Result<()> {
        if spec.name.trim().is_empty() {
            return Err(Error::Decoder("decoder 'name' must not be empty".into()));
        }
        if spec.match_headers.is_empty() {
            return Err(Error::Decoder(format!(
                "decoder '{}' must define at least one match_headers entry",
                spec.name
            )));
        }
        self.register(spec);
        Ok(())
    }
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn lookup_json_path(root: &Value, path: &str) -> Option<String> {
    let mut cur = root;
    for segment in path.split('.') {
        cur = cur.get(segment)?;
    }
    match cur {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}
