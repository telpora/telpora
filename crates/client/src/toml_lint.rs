//! Single-source TOML schema registry, spanned AST validator, and TypeScript schema generator
//! for Telpora `telpora.toml` (stacks & presets) and custom webhook/AI decoders.
//!
//! - Uses `toml::Spanned` to capture exact UTF-8 byte spans across all TOML syntax forms
//!   (tables, dotted keys, inline tables, and `[[array_of_tables]]`).
//! - Converts spans to UTF-16 code unit offsets for CodeMirror 6 alignment (safe for Unicode).
//! - Shares semantic rules with `tunnel::config` and `decoder` so editor lint and runtime
//!   config loading never disagree.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::decoder::validate_decoder_name;
use crate::tunnel::config::{
    validate_basic_auth_value, validate_bearer_token_value, validate_cidr,
    validate_verify_webhook_value,
};

/// Maximum TOML document size accepted by the live linter (512 KiB).
pub const MAX_TOML_LINT_BYTES: usize = 512 * 1024;

/// Maximum number of diagnostics returned per lint pass.
pub const MAX_TOML_DIAGNOSTICS: usize = 200;

/// Supported TOML document schemas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TomlSchemaKind {
    Stack,
    Preset,
    Decoder,
}

/// Severity level for a TOML diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TomlSeverity {
    Error,
    Warning,
    Info,
}

/// A single structured diagnostic with UTF-16 offsets (for CodeMirror) and 1-based line/col (for CLI).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TomlDiagnostic {
    /// Inclusive UTF-16 code unit offset in the source document.
    pub from: usize,
    /// Exclusive UTF-16 code unit offset in the source document.
    pub to: usize,
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number (UTF-16 code units).
    pub column: usize,
    pub severity: TomlSeverity,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// Value type descriptor shared between the Rust validator and generated TypeScript editor schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TomlKeyType {
    String,
    Integer,
    Boolean,
    #[serde(rename = "string[]")]
    StringArray,
    Table,
    #[serde(rename = "table[]")]
    TableArray,
}

/// Declarative key specification inside a TOML section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TomlKeySpec {
    pub key: String,
    #[serde(rename = "type")]
    pub value_type: TomlKeyType,
    pub description: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}

/// Declarative section specification for a TOML schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TomlSectionSpec {
    /// Exact section path (`""` for root) or wildcard pattern (`"tunnels.*"`, `"tunnels.*.policy"`).
    pub pattern: String,
    pub label: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub allow_dynamic_keys: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub strict_unknown_keys: bool,
    #[serde(default)]
    pub keys: Vec<TomlKeySpec>,
}

/// Complete declarative TOML schema exported to TypeScript and consumed by the Rust validator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TomlEditorSchema {
    pub sections: Vec<TomlSectionSpec>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn key_spec(
    key: &str,
    value_type: TomlKeyType,
    description: &str,
    required: bool,
    default_value: Option<&str>,
    example: Option<&str>,
    values: &[&str],
) -> TomlKeySpec {
    TomlKeySpec {
        key: key.to_owned(),
        value_type,
        description: description.to_owned(),
        required,
        default_value: default_value.map(str::to_owned),
        example: example.map(str::to_owned),
        values: values.iter().map(|v| (*v).to_owned()).collect(),
    }
}

/// Canonical `telpora.toml` schema (used for both `Stack` and `Preset`).
#[must_use]
pub fn stack_schema() -> TomlEditorSchema {
    TomlEditorSchema {
        sections: vec![
            TomlSectionSpec {
                pattern: String::new(),
                label: "Root".to_owned(),
                description: "Top-level telpora.toml stack configuration.".to_owned(),
                snippet: None,
                allow_dynamic_keys: false,
                strict_unknown_keys: false,
                keys: vec![
                    key_spec(
                        "name",
                        TomlKeyType::String,
                        "Display name for this stack.",
                        false,
                        None,
                        Some("\"my-app\""),
                        &[],
                    ),
                    key_spec(
                        "profile",
                        TomlKeyType::String,
                        "Connection profile name to run this stack against.",
                        false,
                        None,
                        Some("\"cloud\""),
                        &[],
                    ),
                    key_spec(
                        "region",
                        TomlKeyType::String,
                        "Preferred Cloud edge region code for all tunnels in this stack.",
                        false,
                        None,
                        Some("\"sgp\""),
                        &[],
                    ),
                    key_spec(
                        "proxy",
                        TomlKeyType::Table,
                        "Project-wide local proxy behavior defaults ([proxy]).",
                        false,
                        None,
                        None,
                        &[],
                    ),
                    key_spec(
                        "tunnels",
                        TomlKeyType::Table,
                        "Map of named tunnel entries ([tunnels.<name>]).",
                        true,
                        None,
                        None,
                        &[],
                    ),
                ],
            },
            TomlSectionSpec {
                pattern: "proxy".to_owned(),
                label: "[proxy]".to_owned(),
                description: "Project-wide local proxy behavior defaults (overridable per tunnel or CLI)."
                    .to_owned(),
                snippet: Some(
                    "[proxy]\nmode = \"smart\"\nlocal_https = \"auto\"\nrewrite_headers = true\nrewrite_html = false\nupgrade_insecure = false\nwarnings = true"
                        .to_owned(),
                ),
                allow_dynamic_keys: false,
                strict_unknown_keys: true,
                keys: vec![
                    key_spec(
                        "mode",
                        TomlKeyType::String,
                        "Proxy mode: \"smart\" (default) or \"passthrough\" (forward verbatim).",
                        false,
                        Some("\"smart\""),
                        Some("\"smart\""),
                        &["smart", "passthrough"],
                    ),
                    key_spec(
                        "local_https",
                        TomlKeyType::String,
                        "Local HTTPS auto-detection for bare hostnames: \"auto\", \"always\", or \"never\".",
                        false,
                        Some("\"auto\""),
                        Some("\"auto\""),
                        &["auto", "always", "never"],
                    ),
                    key_spec(
                        "rewrite_headers",
                        TomlKeyType::Boolean,
                        "Upgrade same-host Location/Link headers to https:// and add Set-Cookie: Secure.",
                        false,
                        Some("true"),
                        Some("true"),
                        &[],
                    ),
                    key_spec(
                        "rewrite_html",
                        TomlKeyType::Boolean,
                        "Opt-in same-host HTML URL rewrite (may break signed URLs & OAuth redirect_uri).",
                        false,
                        Some("false"),
                        Some("false"),
                        &[],
                    ),
                    key_spec(
                        "upgrade_insecure",
                        TomlKeyType::Boolean,
                        "Opt-in CSP upgrade-insecure-requests injection when upstream omits CSP.",
                        false,
                        Some("false"),
                        Some("false"),
                        &[],
                    ),
                    key_spec(
                        "warnings",
                        TomlKeyType::Boolean,
                        "Emit once-per-project dismissible mixed-content fix warnings.",
                        false,
                        Some("true"),
                        Some("true"),
                        &[],
                    ),
                ],
            },
            TomlSectionSpec {
                pattern: "tunnels.*".to_owned(),
                label: "[tunnels.<name>]".to_owned(),
                description: "A single HTTP, static folder, or TCP tunnel inside the stack."
                    .to_owned(),
                snippet: Some("[tunnels.web]\ntarget = \"3000\"".to_owned()),
                allow_dynamic_keys: false,
                strict_unknown_keys: false,
                keys: vec![
                    key_spec(
                        "target",
                        TomlKeyType::String,
                        "Local port, URL, host:port, or static folder path to expose.",
                        true,
                        None,
                        Some("\"3000\""),
                        &[],
                    ),
                    key_spec(
                        "kind",
                        TomlKeyType::String,
                        "Tunnel protocol: \"http\" (including static folders) or \"tcp\".",
                        false,
                        Some("\"http\""),
                        Some("\"http\""),
                        &["http", "tcp"],
                    ),
                    key_spec(
                        "subdomain",
                        TomlKeyType::String,
                        "Reserved or custom subdomain label.",
                        false,
                        None,
                        Some("\"my-app\""),
                        &[],
                    ),
                    key_spec(
                        "domain",
                        TomlKeyType::String,
                        "Verified custom domain hostname (FQDN).",
                        false,
                        None,
                        Some("\"app.example.com\""),
                        &[],
                    ),
                    key_spec(
                        "port",
                        TomlKeyType::Integer,
                        "Reserved remote TCP port (only for kind = \"tcp\").",
                        false,
                        None,
                        Some("15432"),
                        &[],
                    ),
                    key_spec(
                        "host_header",
                        TomlKeyType::String,
                        "Host header behavior: \"rewrite\", \"preserve\", or a custom hostname.",
                        false,
                        None,
                        Some("\"rewrite\""),
                        &["rewrite", "preserve"],
                    ),
                    key_spec(
                        "spa",
                        TomlKeyType::Boolean,
                        "Fallback missing static routes to index.html (static folders only).",
                        false,
                        Some("false"),
                        Some("true"),
                        &[],
                    ),
                    key_spec(
                        "dir_listing",
                        TomlKeyType::Boolean,
                        "Render HTML directory listing when index.html is absent.",
                        false,
                        Some("false"),
                        Some("false"),
                        &[],
                    ),
                    key_spec(
                        "prevent_cors",
                        TomlKeyType::Boolean,
                        "Inject permissive CORS headers and answer OPTIONS preflights locally.",
                        false,
                        Some("false"),
                        Some("true"),
                        &[],
                    ),
                    key_spec(
                        "env_key",
                        TomlKeyType::String,
                        "Environment variable name exported by Copy .env (e.g. \"API_URL\").",
                        false,
                        None,
                        Some("\"API_URL\""),
                        &[],
                    ),
                    key_spec(
                        "replay_inbox",
                        TomlKeyType::Boolean,
                        "Auto-replay queued Cloud Webhook Inbox deliveries on connect.",
                        false,
                        Some("true"),
                        Some("true"),
                        &[],
                    ),
                    key_spec(
                        "routes",
                        TomlKeyType::TableArray,
                        "Path-prefix route overrides ([[tunnels.<name>.routes]]).",
                        false,
                        None,
                        None,
                        &[],
                    ),
                    key_spec(
                        "headers",
                        TomlKeyType::Table,
                        "Custom request/response header maps ([tunnels.<name>.headers]).",
                        false,
                        None,
                        None,
                        &[],
                    ),
                    key_spec(
                        "policy",
                        TomlKeyType::Table,
                        "Edge access & security policies ([tunnels.<name>.policy]).",
                        false,
                        None,
                        None,
                        &[],
                    ),
                    key_spec(
                        "proxy",
                        TomlKeyType::Table,
                        "Per-tunnel partial proxy overrides ([tunnels.<name>.proxy]).",
                        false,
                        None,
                        None,
                        &[],
                    ),
                ],
            },
            TomlSectionSpec {
                pattern: "tunnels.*.proxy".to_owned(),
                label: "[tunnels.<name>.proxy]".to_owned(),
                description: "Per-tunnel partial proxy overrides (unset keys inherit from [proxy])."
                    .to_owned(),
                snippet: Some("[tunnels.web.proxy]\nrewrite_html = true".to_owned()),
                allow_dynamic_keys: false,
                strict_unknown_keys: true,
                keys: vec![
                    key_spec(
                        "mode",
                        TomlKeyType::String,
                        "Override proxy mode: \"smart\" or \"passthrough\".",
                        false,
                        None,
                        Some("\"passthrough\""),
                        &["smart", "passthrough"],
                    ),
                    key_spec(
                        "local_https",
                        TomlKeyType::String,
                        "Override local HTTPS detection: \"auto\", \"always\", or \"never\".",
                        false,
                        None,
                        Some("\"never\""),
                        &["auto", "always", "never"],
                    ),
                    key_spec(
                        "rewrite_headers",
                        TomlKeyType::Boolean,
                        "Override same-host Location/Link + Set-Cookie: Secure rewrites.",
                        false,
                        None,
                        Some("false"),
                        &[],
                    ),
                    key_spec(
                        "rewrite_html",
                        TomlKeyType::Boolean,
                        "Opt-in same-host HTML URL rewrite (may break signed URLs & OAuth redirect_uri).",
                        false,
                        None,
                        Some("true"),
                        &[],
                    ),
                    key_spec(
                        "upgrade_insecure",
                        TomlKeyType::Boolean,
                        "Opt-in CSP upgrade-insecure-requests injection when upstream omits CSP.",
                        false,
                        None,
                        Some("true"),
                        &[],
                    ),
                    key_spec(
                        "warnings",
                        TomlKeyType::Boolean,
                        "Override once-per-project dismissible mixed-content fix warnings.",
                        false,
                        None,
                        Some("false"),
                        &[],
                    ),
                ],
            },
            TomlSectionSpec {
                pattern: "tunnels.*.routes".to_owned(),
                label: "[[tunnels.<name>.routes]]".to_owned(),
                description: "Path-prefix forwarding override for an HTTP tunnel.".to_owned(),
                snippet: Some(
                    "[[tunnels.web.routes]]\nprefix = \"/api\"\ntarget = \"127.0.0.1:8000\""
                        .to_owned(),
                ),
                allow_dynamic_keys: false,
                strict_unknown_keys: false,
                keys: vec![
                    key_spec(
                        "prefix",
                        TomlKeyType::String,
                        "URL path prefix starting with '/'.",
                        true,
                        None,
                        Some("\"/api\""),
                        &[],
                    ),
                    key_spec(
                        "target",
                        TomlKeyType::String,
                        "Local upstream port or host:port for matching paths.",
                        true,
                        None,
                        Some("\"127.0.0.1:8000\""),
                        &[],
                    ),
                ],
            },
            TomlSectionSpec {
                pattern: "tunnels.*.headers".to_owned(),
                label: "[tunnels.<name>.headers]".to_owned(),
                description:
                    "Request and response header mutations applied by the local forwarder."
                        .to_owned(),
                snippet: Some(
                    "[tunnels.web.headers.request_set]\nX-Forwarded-By = \"telpora\"".to_owned(),
                ),
                allow_dynamic_keys: false,
                strict_unknown_keys: false,
                keys: vec![
                    key_spec(
                        "request_set",
                        TomlKeyType::Table,
                        "Map of request headers to set before forwarding upstream.",
                        false,
                        None,
                        None,
                        &[],
                    ),
                    key_spec(
                        "response_set",
                        TomlKeyType::Table,
                        "Map of response headers to set on replies.",
                        false,
                        None,
                        None,
                        &[],
                    ),
                ],
            },
            TomlSectionSpec {
                pattern: "tunnels.*.headers.request_set".to_owned(),
                label: "[tunnels.<name>.headers.request_set]".to_owned(),
                description: "Dynamic map of HTTP request header names to string values."
                    .to_owned(),
                snippet: Some(
                    "[tunnels.web.headers.request_set]\nX-Custom-Header = \"value\"".to_owned(),
                ),
                allow_dynamic_keys: true,
                strict_unknown_keys: false,
                keys: vec![],
            },
            TomlSectionSpec {
                pattern: "tunnels.*.headers.response_set".to_owned(),
                label: "[tunnels.<name>.headers.response_set]".to_owned(),
                description: "Dynamic map of HTTP response header names to string values."
                    .to_owned(),
                snippet: Some(
                    "[tunnels.web.headers.response_set]\nCache-Control = \"no-store\"".to_owned(),
                ),
                allow_dynamic_keys: true,
                strict_unknown_keys: false,
                keys: vec![],
            },
            TomlSectionSpec {
                pattern: "tunnels.*.policy".to_owned(),
                label: "[tunnels.<name>.policy]".to_owned(),
                description: "Edge access control, authentication, and rate-limiting policies."
                    .to_owned(),
                snippet: Some("[tunnels.web.policy]\nrate_limit_rpm = 120".to_owned()),
                allow_dynamic_keys: false,
                strict_unknown_keys: true,
                keys: vec![
                    key_spec(
                        "allow_cidrs",
                        TomlKeyType::StringArray,
                        "Allowlist of IPv4/IPv6 CIDRs or exact IPs permitted to reach this tunnel.",
                        false,
                        None,
                        Some("[\"203.0.113.0/24\"]"),
                        &[],
                    ),
                    key_spec(
                        "deny_cidrs",
                        TomlKeyType::StringArray,
                        "Denylist of IPv4/IPv6 CIDRs or exact IPs blocked before allowlist checks.",
                        false,
                        None,
                        Some("[\"198.51.100.0/24\"]"),
                        &[],
                    ),
                    key_spec(
                        "allow_presets",
                        TomlKeyType::StringArray,
                        "Cloud IP allowlist preset slugs (e.g. \"stripe\", \"github\").",
                        false,
                        None,
                        Some("[\"stripe\"]"),
                        &[],
                    ),
                    key_spec(
                        "basic_auth",
                        TomlKeyType::String,
                        "HTTP Basic Auth credentials in 'username:password' or 'user:${ENV_VAR}' form.",
                        false,
                        None,
                        Some("\"demo:${DEMO_PASS}\""),
                        &[],
                    ),
                    key_spec(
                        "bearer_token",
                        TomlKeyType::String,
                        "Required Authorization Bearer token (use '${ENV_VAR}' in shared files/presets).",
                        false,
                        None,
                        Some("\"${API_TOKEN}\""),
                        &[],
                    ),
                    key_spec(
                        "email_auth",
                        TomlKeyType::StringArray,
                        "Cloud email OTP allowlist (exact emails or '@domain.com').",
                        false,
                        None,
                        Some("[\"@acme.com\"]"),
                        &[],
                    ),
                    key_spec(
                        "verify_webhook",
                        TomlKeyType::String,
                        "Edge webhook HMAC verification in '<provider>:<secret>' form.",
                        false,
                        None,
                        Some("\"stripe:${STRIPE_WEBHOOK_SECRET}\""),
                        &[],
                    ),
                    key_spec(
                        "rate_limit_rpm",
                        TomlKeyType::Integer,
                        "Maximum requests per minute enforced at the edge (>= 1).",
                        false,
                        None,
                        Some("120"),
                        &[],
                    ),
                    key_spec(
                        "max_payload_bytes",
                        TomlKeyType::Integer,
                        "Maximum request body size in bytes enforced at the edge (>= 1).",
                        false,
                        None,
                        Some("1048576"),
                        &[],
                    ),
                ],
            },
        ],
    }
}

/// Canonical custom webhook / AI protocol decoder TOML schema.
#[must_use]
pub fn decoder_schema() -> TomlEditorSchema {
    let decoder_keys = vec![
        key_spec(
            "name",
            TomlKeyType::String,
            "Unique decoder slug (1..=64 ASCII lowercase letters, digits, '-' or '_').",
            true,
            None,
            Some("\"my-webhook\""),
            &[],
        ),
        key_spec(
            "display_name",
            TomlKeyType::String,
            "Human-readable provider label shown in Traffic Inspector.",
            true,
            None,
            Some("\"My Webhook\""),
            &[],
        ),
        key_spec(
            "category",
            TomlKeyType::String,
            "Decoder category: \"webhook\" or \"ai\".",
            false,
            Some("\"webhook\""),
            Some("\"webhook\""),
            &["webhook", "ai"],
        ),
        key_spec(
            "header_match",
            TomlKeyType::String,
            "Case-insensitive HTTP header name whose presence identifies this provider.",
            false,
            None,
            Some("\"x-my-signature\""),
            &[],
        ),
        key_spec(
            "match_headers",
            TomlKeyType::StringArray,
            "List of alternative HTTP header names that identify this provider.",
            false,
            None,
            Some("[\"x-sig\", \"x-signature\"]"),
            &[],
        ),
        key_spec(
            "path_contains",
            TomlKeyType::String,
            "Request path substring that identifies this provider.",
            false,
            None,
            Some("\"/webhooks/my-app\""),
            &[],
        ),
        key_spec(
            "event_header",
            TomlKeyType::String,
            "HTTP header containing the event type name.",
            false,
            None,
            Some("\"x-my-event\""),
            &[],
        ),
        key_spec(
            "event_json_path",
            TomlKeyType::String,
            "Dot-separated JSON body path for the event type (e.g. \"data.type\").",
            false,
            None,
            Some("\"type\""),
            &[],
        ),
        key_spec(
            "delivery_id_header",
            TomlKeyType::String,
            "HTTP header containing the unique delivery / request ID.",
            false,
            None,
            Some("\"x-delivery-id\""),
            &[],
        ),
        key_spec(
            "delivery_id_json_path",
            TomlKeyType::String,
            "Dot-separated JSON body path for the unique delivery / request ID.",
            false,
            None,
            Some("\"id\""),
            &[],
        ),
        key_spec(
            "summary_json_paths",
            TomlKeyType::StringArray,
            "Dot-separated JSON paths extracted as summary key-value badges in Inspector.",
            false,
            None,
            Some("[\"data.id\", \"data.status\"]"),
            &[],
        ),
    ];

    let mut root_keys = decoder_keys.clone();
    root_keys.push(key_spec(
        "decoders",
        TomlKeyType::TableArray,
        "Array of multiple decoder definitions ([[decoders]]).",
        false,
        None,
        None,
        &[],
    ));

    TomlEditorSchema {
        sections: vec![
            TomlSectionSpec {
                pattern: String::new(),
                label: "Decoder".to_owned(),
                description: "Single custom webhook/AI decoder definition (or [[decoders]] catalog)."
                    .to_owned(),
                snippet: None,
                allow_dynamic_keys: false,
                strict_unknown_keys: false,
                keys: root_keys,
            },
            TomlSectionSpec {
                pattern: "decoders".to_owned(),
                label: "[[decoders]]".to_owned(),
                description: "Entry inside a multi-decoder TOML catalog.".to_owned(),
                snippet: Some(
                    "[[decoders]]\nname = \"my-webhook\"\ndisplay_name = \"My Webhook\"\nheader_match = \"x-my-event\""
                        .to_owned(),
                ),
                allow_dynamic_keys: false,
                strict_unknown_keys: false,
                keys: decoder_keys,
            },
        ],
    }
}

/// Renders the checked-in TypeScript module `packages/shared/src/toml-schemas.generated.ts`
/// directly from the authoritative Rust schema registry.
#[must_use]
pub fn render_ts_schemas() -> String {
    let stack_json = serde_json::to_string_pretty(&stack_schema())
        .expect("stack_schema serialization must succeed");
    let decoder_json = serde_json::to_string_pretty(&decoder_schema())
        .expect("decoder_schema serialization must succeed");

    format!(
        "// @generated by `telpora-client::toml_lint::render_ts_schemas()` — DO NOT EDIT BY HAND.\n\
// Regenerate via `cargo test -p telpora-client --lib toml_lint::tests::generated_ts_toml_schemas_are_in_sync`.\n\n\
export type TomlKeyType = \"string\" | \"integer\" | \"boolean\" | \"string[]\" | \"table\" | \"table[]\";\n\n\
export interface TomlKeySpec {{\n\
  key: string;\n\
  type: TomlKeyType;\n\
  description: string;\n\
  required?: boolean;\n\
  default_value?: string;\n\
  example?: string;\n\
  values?: string[];\n\
}}\n\n\
export interface TomlSectionSpec {{\n\
  pattern: string;\n\
  label: string;\n\
  description: string;\n\
  snippet?: string;\n\
  allow_dynamic_keys?: boolean;\n\
  strict_unknown_keys?: boolean;\n\
  keys: TomlKeySpec[];\n\
}}\n\n\
export interface TomlEditorSchema {{\n\
  sections: TomlSectionSpec[];\n\
}}\n\n\
export const STACK_TOML_SCHEMA: TomlEditorSchema = {stack_json};\n\n\
export const DECODER_TOML_SCHEMA: TomlEditorSchema = {decoder_json};\n"
    )
}

// ---------------------------------------------------------------------------
// Spanned TOML AST (handles standard tables, dotted keys, inline tables, arrays)
// ---------------------------------------------------------------------------

type SpannedTable = BTreeMap<toml::Spanned<String>, toml::Spanned<SpannedValue>>;

#[derive(Debug)]
enum SpannedValue {
    String(String),
    Integer(i64),
    Float,
    Boolean,
    Datetime,
    Array(Vec<toml::Spanned<SpannedValue>>),
    Table(SpannedTable),
}

impl SpannedValue {
    fn type_label(&self) -> &'static str {
        match self {
            Self::String(_) => "string",
            Self::Integer(_) => "integer",
            Self::Float => "float",
            Self::Boolean => "boolean",
            Self::Datetime => "datetime",
            Self::Array(_) => "array",
            Self::Table(_) => "table",
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(n) => Some(*n),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[toml::Spanned<SpannedValue>]> {
        match self {
            Self::Array(arr) => Some(arr.as_slice()),
            _ => None,
        }
    }

    fn as_table(&self) -> Option<&SpannedTable> {
        match self {
            Self::Table(tbl) => Some(tbl),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for SpannedValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct SpannedValueVisitor;

        impl<'de> Visitor<'de> for SpannedValueVisitor {
            type Value = SpannedValue;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("any valid TOML value")
            }

            fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
                Ok(SpannedValue::Boolean)
            }

            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(SpannedValue::Integer(v))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                i64::try_from(v)
                    .map(SpannedValue::Integer)
                    .map_err(|_| E::custom("integer out of range"))
            }

            fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
                Ok(SpannedValue::Float)
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(SpannedValue::String(v.to_owned()))
            }

            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(SpannedValue::String(v))
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::new();
                while let Some(elem) = seq.next_element::<toml::Spanned<SpannedValue>>()? {
                    out.push(elem);
                }
                Ok(SpannedValue::Array(out))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut out = BTreeMap::new();
                while let Some(k) = map.next_key::<toml::Spanned<String>>()? {
                    if k.get_ref() == "$__toml_private_datetime" {
                        let _ = map.next_value::<serde::de::IgnoredAny>()?;
                        return Ok(SpannedValue::Datetime);
                    }
                    let v = map.next_value::<toml::Spanned<SpannedValue>>()?;
                    out.insert(k, v);
                }
                Ok(SpannedValue::Table(out))
            }
        }

        deserializer.deserialize_any(SpannedValueVisitor)
    }
}

// ---------------------------------------------------------------------------
// UTF-8 byte offset -> UTF-16 offset + 1-based line/column mapping
// ---------------------------------------------------------------------------

struct SourceIndex<'a> {
    src: &'a str,
}

impl<'a> SourceIndex<'a> {
    fn new(src: &'a str) -> Self {
        Self { src }
    }

    fn clamp_char_boundary(&self, byte_offset: usize) -> usize {
        let mut idx = byte_offset.min(self.src.len());
        while idx > 0 && !self.src.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }

    fn span_to_location(&self, span: Range<usize>) -> (usize, usize, usize, usize) {
        let start_b = self.clamp_char_boundary(span.start);
        let end_b = self.clamp_char_boundary(span.end.max(start_b));

        let prefix = &self.src[..start_b];
        let from_utf16 = prefix.encode_utf16().count();
        let span_utf16 = self.src[start_b..end_b].encode_utf16().count();
        let to_utf16 = from_utf16 + span_utf16;

        let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
        let last_nl = prefix.rfind('\n').map_or(0, |pos| pos + 1);
        let column = self.src[last_nl..start_b].encode_utf16().count() + 1;

        (from_utf16, to_utf16, line, column)
    }
}

struct LintCollector<'a> {
    index: SourceIndex<'a>,
    diagnostics: Vec<TomlDiagnostic>,
    truncated: bool,
}

impl<'a> LintCollector<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            index: SourceIndex::new(src),
            diagnostics: Vec::new(),
            truncated: false,
        }
    }

    fn push(
        &mut self,
        span: Range<usize>,
        severity: TomlSeverity,
        message: impl Into<String>,
        hint: Option<String>,
    ) {
        if self.diagnostics.len() >= MAX_TOML_DIAGNOSTICS {
            self.truncated = true;
            return;
        }
        let (from, to, line, column) = self.index.span_to_location(span);
        self.diagnostics.push(TomlDiagnostic {
            from,
            to,
            line,
            column,
            severity,
            message: message.into(),
            hint,
        });
    }

    fn finish(mut self) -> Vec<TomlDiagnostic> {
        if self.truncated {
            self.diagnostics.push(TomlDiagnostic {
                from: 0,
                to: 0,
                line: 1,
                column: 1,
                severity: TomlSeverity::Info,
                message: format!(
                    "Diagnostic output capped at {MAX_TOML_DIAGNOSTICS} items; fix earlier errors to see more."
                ),
                hint: None,
            });
        }
        self.diagnostics
    }
}

// ---------------------------------------------------------------------------
// Public Validator Entry Point
// ---------------------------------------------------------------------------

/// Validates a TOML string against the specified schema (`Stack`, `Preset`, or `Decoder`)
/// and returns structured diagnostics with UTF-16 offsets and 1-based line/column positions.
#[must_use]
pub fn validate_toml(kind: TomlSchemaKind, raw: &str) -> Vec<TomlDiagnostic> {
    if raw.len() > MAX_TOML_LINT_BYTES {
        return vec![TomlDiagnostic {
            from: 0,
            to: 0,
            line: 1,
            column: 1,
            severity: TomlSeverity::Error,
            message: format!(
                "TOML document exceeds maximum supported size of {} KiB ({} bytes).",
                MAX_TOML_LINT_BYTES / 1024,
                raw.len()
            ),
            hint: None,
        }];
    }

    let mut collector = LintCollector::new(raw);

    let root: SpannedTable = match toml::from_str(raw) {
        Ok(tbl) => tbl,
        Err(err) => {
            let span = err.span().unwrap_or(0..0);
            collector.push(span, TomlSeverity::Error, err.message().to_owned(), None);
            return collector.finish();
        }
    };

    match kind {
        TomlSchemaKind::Stack => validate_stack_table(&root, false, &mut collector),
        TomlSchemaKind::Preset => validate_stack_table(&root, true, &mut collector),
        TomlSchemaKind::Decoder => validate_decoder_root(&root, &mut collector),
    }

    collector.finish()
}

// ---------------------------------------------------------------------------
// Stack & Preset Validation
// ---------------------------------------------------------------------------

fn find_section<'a>(schema: &'a TomlEditorSchema, pattern: &str) -> &'a TomlSectionSpec {
    schema
        .sections
        .iter()
        .find(|s| s.pattern == pattern)
        .expect("schema section must exist")
}

fn validate_stack_table(root: &SpannedTable, preset_mode: bool, out: &mut LintCollector<'_>) {
    let schema = stack_schema();
    let root_sec = find_section(&schema, "");
    check_table_keys(root, root_sec, out);

    let root_proxy_sec = find_section(&schema, "proxy");
    if let Some(proxy_val) = get_table_entry(root, "proxy")
        && let Some(p_tbl) = proxy_val.get_ref().as_table()
    {
        check_table_keys(p_tbl, root_proxy_sec, out);
    }

    let Some(tunnels_val) = get_table_entry(root, "tunnels") else {
        out.push(
            0..0,
            TomlSeverity::Error,
            "telpora.toml must define at least one [tunnels.<name>] entry",
            Some("Add a section like [tunnels.web] with target = \"3000\".".to_owned()),
        );
        return;
    };

    let Some(tunnels_tbl) = tunnels_val.get_ref().as_table() else {
        return; // Type error already reported by check_table_keys
    };

    if tunnels_tbl.is_empty() {
        out.push(
            tunnels_val.span(),
            TomlSeverity::Error,
            "telpora.toml must define at least one [tunnels.<name>] entry",
            Some("Add a section like [tunnels.web] with target = \"3000\".".to_owned()),
        );
        return;
    }

    let tunnel_sec = find_section(&schema, "tunnels.*");
    let routes_sec = find_section(&schema, "tunnels.*.routes");
    let headers_sec = find_section(&schema, "tunnels.*.headers");
    let req_set_sec = find_section(&schema, "tunnels.*.headers.request_set");
    let res_set_sec = find_section(&schema, "tunnels.*.headers.response_set");
    let policy_sec = find_section(&schema, "tunnels.*.policy");
    let tunnel_proxy_sec = find_section(&schema, "tunnels.*.proxy");

    for (t_key, t_val) in tunnels_tbl {
        if t_key.get_ref().trim().is_empty() {
            out.push(
                t_key.span(),
                TomlSeverity::Error,
                "tunnel key must not be empty",
                None,
            );
        }
        let Some(t_tbl) = t_val.get_ref().as_table() else {
            out.push(
                t_val.span(),
                TomlSeverity::Error,
                format!(
                    "tunnels.{} must be a table, got {}",
                    t_key.get_ref(),
                    t_val.get_ref().type_label()
                ),
                None,
            );
            continue;
        };

        check_table_keys(t_tbl, tunnel_sec, out);

        // Required: target
        match get_table_entry(t_tbl, "target") {
            None => out.push(
                t_key.span(),
                TomlSeverity::Error,
                format!(
                    "tunnels.{} is missing required key 'target'",
                    t_key.get_ref()
                ),
                Some("Add e.g. target = \"3000\" or target = \"./dist\".".to_owned()),
            ),
            Some(target_val) => {
                if let Some(s) = target_val.get_ref().as_str()
                    && s.trim().is_empty()
                {
                    out.push(
                        target_val.span(),
                        TomlSeverity::Error,
                        format!("tunnels.{}.target must not be empty", t_key.get_ref()),
                        None,
                    );
                }
            }
        }

        // kind: "http" | "tcp"
        let mut is_tcp = false;
        if let Some(kind_val) = get_table_entry(t_tbl, "kind")
            && let Some(s) = kind_val.get_ref().as_str()
        {
            let lower = s.trim().to_ascii_lowercase();
            if lower == "tcp" {
                is_tcp = true;
            } else if lower != "http" {
                out.push(
                    kind_val.span(),
                    TomlSeverity::Error,
                    format!(
                        "tunnels.{}.kind must be 'http' or 'tcp', got '{s}'",
                        t_key.get_ref()
                    ),
                    Some("Use \"http\" or \"tcp\".".to_owned()),
                );
            }
        }

        // port: u16 + only valid on TCP
        if let Some((port_k, port_v)) = get_table_kv(t_tbl, "port") {
            if let Some(n) = port_v.get_ref().as_i64()
                && !(1..=65535).contains(&n)
            {
                out.push(
                    port_v.span(),
                    TomlSeverity::Error,
                    format!("port must be between 1 and 65535, got {n}"),
                    None,
                );
            }
            if !is_tcp {
                out.push(
                    port_k.span(),
                    TomlSeverity::Warning,
                    "'port' only applies when kind = \"tcp\"",
                    Some("Set kind = \"tcp\" or remove 'port'.".to_owned()),
                );
            }
        }

        // HTTP-only fields on TCP tunnel
        if is_tcp {
            for http_only in [
                "subdomain",
                "domain",
                "host_header",
                "spa",
                "dir_listing",
                "prevent_cors",
                "routes",
                "headers",
                "proxy",
            ] {
                if let Some((k, _)) = get_table_kv(t_tbl, http_only) {
                    out.push(
                        k.span(),
                        TomlSeverity::Warning,
                        format!("'{http_only}' is ignored on TCP tunnels (kind = \"tcp\")"),
                        None,
                    );
                }
            }
        }

        // routes
        if let Some(routes_val) = get_table_entry(t_tbl, "routes")
            && let Some(arr) = routes_val.get_ref().as_array()
        {
            for item in arr {
                let Some(r_tbl) = item.get_ref().as_table() else {
                    out.push(
                        item.span(),
                        TomlSeverity::Error,
                        format!(
                            "route entry must be a table, got {}",
                            item.get_ref().type_label()
                        ),
                        None,
                    );
                    continue;
                };
                check_table_keys(r_tbl, routes_sec, out);
                match get_table_entry(r_tbl, "prefix") {
                    None => out.push(
                        item.span(),
                        TomlSeverity::Error,
                        "route entry is missing required key 'prefix'",
                        Some("Add e.g. prefix = \"/api\".".to_owned()),
                    ),
                    Some(pv) => {
                        if let Some(s) = pv.get_ref().as_str()
                            && !s.trim().starts_with('/')
                        {
                            out.push(
                                pv.span(),
                                TomlSeverity::Error,
                                "route 'prefix' must start with '/'",
                                None,
                            );
                        }
                    }
                }
                match get_table_entry(r_tbl, "target") {
                    None => out.push(
                        item.span(),
                        TomlSeverity::Error,
                        "route entry is missing required key 'target'",
                        Some("Add e.g. target = \"127.0.0.1:8000\".".to_owned()),
                    ),
                    Some(tv) => {
                        if let Some(s) = tv.get_ref().as_str()
                            && s.trim().is_empty()
                        {
                            out.push(
                                tv.span(),
                                TomlSeverity::Error,
                                "route 'target' must not be empty",
                                None,
                            );
                        }
                    }
                }
            }
        }

        // headers (dynamic string maps under request_set / response_set)
        if let Some(headers_val) = get_table_entry(t_tbl, "headers")
            && let Some(h_tbl) = headers_val.get_ref().as_table()
        {
            check_table_keys(h_tbl, headers_sec, out);
            if let Some(rs_val) = get_table_entry(h_tbl, "request_set")
                && let Some(rs_tbl) = rs_val.get_ref().as_table()
            {
                check_dynamic_string_map(rs_tbl, req_set_sec, out);
            }
            if let Some(rs_val) = get_table_entry(h_tbl, "response_set")
                && let Some(rs_tbl) = rs_val.get_ref().as_table()
            {
                check_dynamic_string_map(rs_tbl, res_set_sec, out);
            }
        }

        // policy (strict unknown keys — ANY unknown key in policy is an Error)
        if let Some(policy_val) = get_table_entry(t_tbl, "policy")
            && let Some(p_tbl) = policy_val.get_ref().as_table()
        {
            check_table_keys(p_tbl, policy_sec, out);
            validate_policy_table(p_tbl, preset_mode, out);
        }

        // per-tunnel proxy overrides (strict unknown keys)
        if let Some(proxy_val) = get_table_entry(t_tbl, "proxy")
            && let Some(p_tbl) = proxy_val.get_ref().as_table()
        {
            check_table_keys(p_tbl, tunnel_proxy_sec, out);
        }
    }
}

fn validate_policy_table(p_tbl: &SpannedTable, preset_mode: bool, out: &mut LintCollector<'_>) {
    for cidr_field in ["allow_cidrs", "deny_cidrs"] {
        if let Some(arr_val) = get_table_entry(p_tbl, cidr_field)
            && let Some(arr) = arr_val.get_ref().as_array()
        {
            for item in arr {
                if let Some(s) = item.get_ref().as_str()
                    && let Err(msg) = validate_cidr(s)
                {
                    out.push(item.span(), TomlSeverity::Error, msg, None);
                }
            }
        }
    }

    if let Some(val) = get_table_entry(p_tbl, "rate_limit_rpm")
        && let Some(n) = val.get_ref().as_i64()
        && (n < 1 || n > i64::from(u32::MAX))
    {
        out.push(
            val.span(),
            TomlSeverity::Error,
            format!("rate_limit_rpm must be >= 1, got {n}"),
            None,
        );
    }

    if let Some(val) = get_table_entry(p_tbl, "max_payload_bytes")
        && let Some(n) = val.get_ref().as_i64()
        && n < 1
    {
        out.push(
            val.span(),
            TomlSeverity::Error,
            format!("max_payload_bytes must be >= 1, got {n}"),
            None,
        );
    }

    if let Some(val) = get_table_entry(p_tbl, "basic_auth")
        && let Some(s) = val.get_ref().as_str()
    {
        match validate_basic_auth_value(s, preset_mode) {
            Ok(Some(warn)) => out.push(val.span(), TomlSeverity::Warning, warn, None),
            Ok(None) => {}
            Err(err) => out.push(val.span(), TomlSeverity::Error, err, None),
        }
    }

    if let Some(val) = get_table_entry(p_tbl, "bearer_token")
        && let Some(s) = val.get_ref().as_str()
    {
        match validate_bearer_token_value(s, preset_mode) {
            Ok(Some(warn)) => out.push(val.span(), TomlSeverity::Warning, warn, None),
            Ok(None) => {}
            Err(err) => out.push(val.span(), TomlSeverity::Error, err, None),
        }
    }

    if let Some(val) = get_table_entry(p_tbl, "verify_webhook")
        && let Some(s) = val.get_ref().as_str()
    {
        match validate_verify_webhook_value(s, preset_mode) {
            Ok(Some(warn)) => out.push(val.span(), TomlSeverity::Warning, warn, None),
            Ok(None) => {}
            Err(err) => out.push(val.span(), TomlSeverity::Error, err, None),
        }
    }

    if let Some(arr_val) = get_table_entry(p_tbl, "email_auth")
        && let Some(arr) = arr_val.get_ref().as_array()
    {
        for item in arr {
            if let Some(s) = item.get_ref().as_str() {
                let t = s.trim();
                if t.is_empty() || !t.contains('@') {
                    out.push(
                        item.span(),
                        TomlSeverity::Warning,
                        format!("email_auth entry '{t}' should be an email or '@domain.com'"),
                        None,
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Decoder Validation (single table OR [[decoders]] array)
// ---------------------------------------------------------------------------

fn validate_decoder_root(root: &SpannedTable, out: &mut LintCollector<'_>) {
    let schema = decoder_schema();
    let root_sec = find_section(&schema, "");
    let entry_sec = find_section(&schema, "decoders");

    if let Some(decoders_val) = get_table_entry(root, "decoders") {
        // Multi-decoder catalog format: [[decoders]]
        for k in root.keys() {
            if k.get_ref() != "decoders" {
                out.push(
                    k.span(),
                    TomlSeverity::Warning,
                    format!(
                        "top-level key '{}' is ignored when [[decoders]] array is present",
                        k.get_ref()
                    ),
                    None,
                );
            }
        }
        let Some(arr) = decoders_val.get_ref().as_array() else {
            out.push(
                decoders_val.span(),
                TomlSeverity::Error,
                format!(
                    "'decoders' must be an array of tables ([[decoders]]), got {}",
                    decoders_val.get_ref().type_label()
                ),
                None,
            );
            return;
        };
        if arr.is_empty() {
            out.push(
                decoders_val.span(),
                TomlSeverity::Error,
                "[[decoders]] must contain at least one decoder entry",
                None,
            );
            return;
        }
        for item in arr {
            let Some(tbl) = item.get_ref().as_table() else {
                out.push(
                    item.span(),
                    TomlSeverity::Error,
                    format!(
                        "[[decoders]] entry must be a table, got {}",
                        item.get_ref().type_label()
                    ),
                    None,
                );
                continue;
            };
            validate_single_decoder_table(tbl, item.span(), entry_sec, out);
        }
    } else {
        validate_single_decoder_table(root, 0..0, root_sec, out);
    }
}

fn validate_single_decoder_table(
    tbl: &SpannedTable,
    block_span: Range<usize>,
    section: &TomlSectionSpec,
    out: &mut LintCollector<'_>,
) {
    // Handle serde aliases (`id_header`, `id_json_path`) with Info hints before general key check.
    for (k, v) in tbl {
        match k.get_ref().as_str() {
            "id_header" => {
                out.push(
                    k.span(),
                    TomlSeverity::Info,
                    "'id_header' is a legacy alias for 'delivery_id_header'",
                    Some("Prefer 'delivery_id_header'.".to_owned()),
                );
                if v.get_ref().as_str().is_none() {
                    out.push(
                        v.span(),
                        TomlSeverity::Error,
                        format!(
                            "'id_header' must be a string, got {}",
                            v.get_ref().type_label()
                        ),
                        None,
                    );
                }
            }
            "id_json_path" => {
                out.push(
                    k.span(),
                    TomlSeverity::Info,
                    "'id_json_path' is a legacy alias for 'delivery_id_json_path'",
                    Some("Prefer 'delivery_id_json_path'.".to_owned()),
                );
                if v.get_ref().as_str().is_none() {
                    out.push(
                        v.span(),
                        TomlSeverity::Error,
                        format!(
                            "'id_json_path' must be a string, got {}",
                            v.get_ref().type_label()
                        ),
                        None,
                    );
                }
            }
            _ => {}
        }
    }

    check_table_keys_with_ignored(tbl, section, &["id_header", "id_json_path"], out);

    // name (required + slug format)
    match get_table_entry(tbl, "name") {
        None => out.push(
            block_span.clone(),
            TomlSeverity::Error,
            "decoder is missing required key 'name'",
            Some("Add e.g. name = \"my-webhook\".".to_owned()),
        ),
        Some(nv) => {
            if let Some(s) = nv.get_ref().as_str()
                && let Err(err) = validate_decoder_name(s)
            {
                out.push(nv.span(), TomlSeverity::Error, err.to_string(), None);
            }
        }
    }

    // display_name (required)
    match get_table_entry(tbl, "display_name") {
        None => out.push(
            block_span.clone(),
            TomlSeverity::Error,
            "decoder is missing required key 'display_name'",
            Some("Add e.g. display_name = \"My Webhook\".".to_owned()),
        ),
        Some(dv) => {
            if let Some(s) = dv.get_ref().as_str()
                && s.trim().is_empty()
            {
                out.push(
                    dv.span(),
                    TomlSeverity::Error,
                    "decoder 'display_name' must not be empty",
                    None,
                );
            }
        }
    }

    // category: "webhook" | "ai"
    if let Some(cv) = get_table_entry(tbl, "category")
        && let Some(s) = cv.get_ref().as_str()
    {
        let lower = s.trim().to_ascii_lowercase();
        if lower != "webhook" && lower != "ai" {
            out.push(
                cv.span(),
                TomlSeverity::Warning,
                format!("unrecognized decoder category '{s}' (expected \"webhook\" or \"ai\")"),
                None,
            );
        }
    }

    // At least one matcher required: header_match, non-empty match_headers, or path_contains
    let has_header_match = get_table_entry(tbl, "header_match")
        .and_then(|v| v.get_ref().as_str())
        .is_some_and(|s| !s.trim().is_empty());
    let has_path_contains = get_table_entry(tbl, "path_contains")
        .and_then(|v| v.get_ref().as_str())
        .is_some_and(|s| !s.trim().is_empty());
    let has_match_headers = get_table_entry(tbl, "match_headers")
        .and_then(|v| v.get_ref().as_array())
        .is_some_and(|arr| {
            arr.iter().any(|item| {
                item.get_ref()
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty())
            })
        });

    if !has_header_match && !has_match_headers && !has_path_contains {
        out.push(
            block_span,
            TomlSeverity::Error,
            "decoder must define at least one of 'header_match', 'match_headers', or 'path_contains'",
            Some("Add e.g. header_match = \"x-my-signature\".".to_owned()),
        );
    }

    // Warn on empty strings inside match_headers / summary_json_paths
    for arr_key in ["match_headers", "summary_json_paths"] {
        if let Some(av) = get_table_entry(tbl, arr_key)
            && let Some(arr) = av.get_ref().as_array()
        {
            for item in arr {
                if let Some(s) = item.get_ref().as_str()
                    && s.trim().is_empty()
                {
                    out.push(
                        item.span(),
                        TomlSeverity::Warning,
                        format!("'{arr_key}' contains an empty string"),
                        None,
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Generic Schema Key & Type Checking + Levenshtein Typo Escalation
// ---------------------------------------------------------------------------

fn get_table_entry<'a>(
    tbl: &'a SpannedTable,
    key: &str,
) -> Option<&'a toml::Spanned<SpannedValue>> {
    tbl.iter().find(|(k, _)| k.get_ref() == key).map(|(_, v)| v)
}

fn get_table_kv<'a>(
    tbl: &'a SpannedTable,
    key: &str,
) -> Option<(&'a toml::Spanned<String>, &'a toml::Spanned<SpannedValue>)> {
    tbl.iter().find(|(k, _)| k.get_ref() == key)
}

fn check_dynamic_string_map(
    tbl: &SpannedTable,
    section: &TomlSectionSpec,
    out: &mut LintCollector<'_>,
) {
    debug_assert!(section.allow_dynamic_keys);
    for (k, v) in tbl {
        if k.get_ref().trim().is_empty() {
            out.push(
                k.span(),
                TomlSeverity::Error,
                "header name must not be empty",
                None,
            );
        }
        if v.get_ref().as_str().is_none() {
            out.push(
                v.span(),
                TomlSeverity::Error,
                format!(
                    "header '{}' value must be a string, got {}",
                    k.get_ref(),
                    v.get_ref().type_label()
                ),
                None,
            );
        }
    }
}

fn check_table_keys(tbl: &SpannedTable, section: &TomlSectionSpec, out: &mut LintCollector<'_>) {
    check_table_keys_with_ignored(tbl, section, &[], out);
}

fn check_table_keys_with_ignored(
    tbl: &SpannedTable,
    section: &TomlSectionSpec,
    ignored_keys: &[&str],
    out: &mut LintCollector<'_>,
) {
    if section.allow_dynamic_keys {
        return;
    }

    for (k, v) in tbl {
        let key_name = k.get_ref().as_str();
        if ignored_keys.contains(&key_name) {
            continue;
        }
        if let Some(spec) = section.keys.iter().find(|s| s.key == key_name) {
            check_value_type(key_name, v, spec.value_type, out);
        } else {
            let closest = closest_known_key(key_name, &section.keys);
            let is_close_typo = closest.is_some();
            let severity = if section.strict_unknown_keys || is_close_typo {
                TomlSeverity::Error
            } else {
                TomlSeverity::Warning
            };
            let hint = closest
                .map(|c| format!("Did you mean '{c}'?"))
                .or_else(|| {
                    if section.strict_unknown_keys {
                        Some("Unknown keys inside [policy] are rejected to prevent silent misconfiguration.".to_owned())
                    } else {
                        None
                    }
                });
            out.push(
                k.span(),
                severity,
                format!("unknown key '{key_name}' in {}", section.label),
                hint,
            );
        }
    }
}

fn check_value_type(
    key_name: &str,
    val: &toml::Spanned<SpannedValue>,
    expected: TomlKeyType,
    out: &mut LintCollector<'_>,
) {
    match expected {
        TomlKeyType::String => {
            if !matches!(val.get_ref(), SpannedValue::String(_)) {
                out.push(
                    val.span(),
                    TomlSeverity::Error,
                    format!(
                        "'{key_name}' must be a string, got {}",
                        val.get_ref().type_label()
                    ),
                    None,
                );
            }
        }
        TomlKeyType::Integer => {
            if !matches!(val.get_ref(), SpannedValue::Integer(_)) {
                out.push(
                    val.span(),
                    TomlSeverity::Error,
                    format!(
                        "'{key_name}' must be an integer, got {}",
                        val.get_ref().type_label()
                    ),
                    None,
                );
            }
        }
        TomlKeyType::Boolean => {
            if !matches!(val.get_ref(), SpannedValue::Boolean) {
                out.push(
                    val.span(),
                    TomlSeverity::Error,
                    format!(
                        "'{key_name}' must be a boolean (true or false), got {}",
                        val.get_ref().type_label()
                    ),
                    None,
                );
            }
        }
        TomlKeyType::StringArray => match val.get_ref() {
            SpannedValue::Array(items) => {
                for item in items {
                    if !matches!(item.get_ref(), SpannedValue::String(_)) {
                        out.push(
                            item.span(),
                            TomlSeverity::Error,
                            format!(
                                "items in '{key_name}' must be strings, got {}",
                                item.get_ref().type_label()
                            ),
                            None,
                        );
                    }
                }
            }
            other => {
                out.push(
                    val.span(),
                    TomlSeverity::Error,
                    format!(
                        "'{key_name}' must be an array of strings, got {}",
                        other.type_label()
                    ),
                    None,
                );
            }
        },
        TomlKeyType::Table => {
            if !matches!(val.get_ref(), SpannedValue::Table(_)) {
                out.push(
                    val.span(),
                    TomlSeverity::Error,
                    format!(
                        "'{key_name}' must be a table, got {}",
                        val.get_ref().type_label()
                    ),
                    None,
                );
            }
        }
        TomlKeyType::TableArray => {
            if !matches!(val.get_ref(), SpannedValue::Array(_)) {
                out.push(
                    val.span(),
                    TomlSeverity::Error,
                    format!(
                        "'{key_name}' must be an array of tables, got {}",
                        val.get_ref().type_label()
                    ),
                    None,
                );
            }
        }
    }
}

/// Returns the closest known key if its Levenshtein edit distance is <= 2.
fn closest_known_key<'a>(needle: &str, keys: &'a [TomlKeySpec]) -> Option<&'a str> {
    let needle_lower = needle.to_ascii_lowercase();
    let mut best: Option<(&'a str, usize)> = None;
    for spec in keys {
        let d = levenshtein(&needle_lower, &spec.key.to_ascii_lowercase());
        if d <= 2 && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((spec.key.as_str(), d));
        }
    }
    best.map(|(k, _)| k)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0usize; b_chars.len() + 1];

    for (i, &ac) in a_chars.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b_chars.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_chars.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_stack_dotted_keys_inline_tables_and_dynamic_headers_have_zero_diagnostics() {
        let raw = r#"
name = "demo"
region = "sgp"

tunnels.api.target = "127.0.0.1:8000"
tunnels.api.subdomain = "api-demo"
tunnels.api.headers = { request_set = { X-Custom-Id = "123", X-Env = "dev" }, response_set = { Cache-Control = "no-store" } }

[tunnels.api.policy]
allow_cidrs = ["203.0.113.0/24", "198.51.100.7"]
basic_auth = "admin:${ADMIN_PASS}"
verify_webhook = "stripe:${STRIPE_SECRET}"
rate_limit_rpm = 120
"#;
        let diags = validate_toml(TomlSchemaKind::Stack, raw);
        assert!(diags.is_empty(), "expected 0 diagnostics, got {diags:?}");
        let preset_diags = validate_toml(TomlSchemaKind::Preset, raw);
        assert!(
            preset_diags.is_empty(),
            "expected 0 preset diagnostics, got {preset_diags:?}"
        );
    }

    #[test]
    fn unknown_key_policy_and_close_typo_are_errors_while_far_unknown_is_warning() {
        let raw = r#"
future_extension_field = "ok"

[tunnels.web]
target = "3000"
subdoamin = "demo"

[tunnels.web.policy]
allow_cidr = ["10.0.0.0/8"]
totally_made_up_policy = true
"#;
        let diags = validate_toml(TomlSchemaKind::Stack, raw);

        // 1. Far unknown key at root -> Warning
        let root_warn = diags
            .iter()
            .find(|d| d.message.contains("future_extension_field"))
            .expect("expected root unknown key warning");
        assert_eq!(root_warn.severity, TomlSeverity::Warning);

        // 2. Close typo `subdoamin` -> Error with suggestion
        let typo_err = diags
            .iter()
            .find(|d| d.message.contains("subdoamin"))
            .expect("expected typo diagnostic");
        assert_eq!(typo_err.severity, TomlSeverity::Error);
        assert_eq!(typo_err.hint.as_deref(), Some("Did you mean 'subdomain'?"));

        // 3. Typo inside policy `allow_cidr` -> Error with suggestion
        let policy_typo = diags
            .iter()
            .find(|d| d.message.contains("allow_cidr"))
            .expect("expected policy typo error");
        assert_eq!(policy_typo.severity, TomlSeverity::Error);
        assert_eq!(
            policy_typo.hint.as_deref(),
            Some("Did you mean 'allow_cidrs'?")
        );

        // 4. Far unknown key inside policy -> STILL Error (fail closed)
        let policy_unknown = diags
            .iter()
            .find(|d| d.message.contains("totally_made_up_policy"))
            .expect("expected policy unknown error");
        assert_eq!(policy_unknown.severity, TomlSeverity::Error);
    }

    #[test]
    fn preset_rejects_plaintext_and_partial_placeholder_secrets_while_stack_warns() {
        let raw = r#"
[tunnels.api]
target = "3000"

[tunnels.api.policy]
basic_auth = "admin:supersecret"
bearer_token = "tok_live_${SUFFIX}"
verify_webhook = "stripe:whsec_${SUFFIX}"
"#;
        let stack_diags = validate_toml(TomlSchemaKind::Stack, raw);
        assert_eq!(stack_diags.len(), 3);
        assert!(
            stack_diags
                .iter()
                .all(|d| d.severity == TomlSeverity::Warning),
            "expected stack plaintext secrets to warn, got {stack_diags:?}"
        );

        let preset_diags = validate_toml(TomlSchemaKind::Preset, raw);
        assert_eq!(preset_diags.len(), 3);
        assert!(
            preset_diags
                .iter()
                .all(|d| d.severity == TomlSeverity::Error),
            "expected preset plaintext/partial secrets to error, got {preset_diags:?}"
        );
    }

    #[test]
    fn unicode_utf16_offsets_align_accurately() {
        // Emoji 🚀 is 4 UTF-8 bytes but 2 UTF-16 code units; Bengali 'ক' is 3 UTF-8 bytes but 1 UTF-16 unit.
        let raw = "# 🚀 বাংলা\n[tunnels.web]\ntarget = \"3000\"\nspa = \"yes\"\n";
        let diags = validate_toml(TomlSchemaKind::Stack, raw);
        assert_eq!(diags.len(), 1);
        let d = &diags[0];
        assert_eq!(d.severity, TomlSeverity::Error);
        assert_eq!(d.line, 4);
        let utf16_units: Vec<u16> = raw.encode_utf16().collect();
        let slice = String::from_utf16(&utf16_units[d.from..d.to]).unwrap();
        assert_eq!(slice, "\"yes\"");
    }

    #[test]
    fn decoder_validates_single_and_repeated_blocks_and_aliases() {
        let catalog = r#"
[[decoders]]
name = "custom-a"
display_name = "Custom A"
header_match = "x-a-sig"
id_header = "x-a-id"

[[decoders]]
name = "custom-b"
display_name = "Custom B"
"#;
        let diags = validate_toml(TomlSchemaKind::Decoder, catalog);
        assert!(
            diags
                .iter()
                .any(|d| d.severity == TomlSeverity::Info && d.message.contains("id_header")),
            "expected Info hint for legacy alias id_header, got {diags:?}"
        );
        assert!(
            diags
                .iter()
                .any(|d| d.severity == TomlSeverity::Error && d.message.contains("header_match")),
            "expected missing matcher Error on second [[decoders]] block, got {diags:?}"
        );
    }

    #[test]
    fn rejects_oversized_input_immediately() {
        let huge = "a".repeat(MAX_TOML_LINT_BYTES + 1);
        let diags = validate_toml(TomlSchemaKind::Stack, &huge);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].severity, TomlSeverity::Error);
        assert!(diags[0].message.contains("exceeds maximum"));
    }

    #[test]
    fn generated_ts_toml_schemas_are_in_sync() {
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let ts_path = manifest_dir.join("../../packages/shared/src/toml-schemas.generated.ts");
        let expected = render_ts_schemas();
        if std::env::var("TELPORA_UPDATE_TOML_SCHEMAS").as_deref() == Ok("1") {
            std::fs::write(&ts_path, &expected).expect("failed writing generated TS schemas");
            return;
        }
        let actual = std::fs::read_to_string(&ts_path).unwrap_or_else(|e| {
            panic!(
                "missing generated schema at {}: {e}. Run TELPORA_UPDATE_TOML_SCHEMAS=1 cargo test -p telpora-client --lib toml_lint::tests::generated_ts_toml_schemas_are_in_sync",
                ts_path.display()
            )
        });
        assert_eq!(
            actual, expected,
            "packages/shared/src/toml-schemas.generated.ts is out of sync with Rust schema registry. Regenerate with TELPORA_UPDATE_TOML_SCHEMAS=1 cargo test -p telpora-client --lib toml_lint::tests::generated_ts_toml_schemas_are_in_sync"
        );
    }
}
