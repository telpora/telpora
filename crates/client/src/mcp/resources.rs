//! 5 MCP Resources (`telpora://...`) and 4 Workflow Prompts backed live by `telporad`
//! with strict always-redacted AI outputs.

use serde_json::{Value, json};

use crate::daemon::client::DaemonClient;
use crate::inspector::EntryFilter;

/// Lists all 5 read-only MCP resources exposed by `telpora mcp`.
#[must_use]
pub fn list_resources() -> Value {
    json!({
        "resources": [
            {
                "uri": "telpora://tunnels",
                "name": "Active Tunnels",
                "description": "Live list of all active tunnels managed by telporad across profiles.",
                "mimeType": "application/json"
            },
            {
                "uri": "telpora://traffic/recent",
                "name": "Recent Traffic",
                "description": "Most recent captured HTTP/WS/SSE exchanges (strictly secret-redacted and untrusted-data framed).",
                "mimeType": "application/json"
            },
            {
                "uri": "telpora://traffic/errors",
                "name": "Recent 4xx & 5xx Errors",
                "description": "Most recent captured HTTP 4xx and 5xx failures (strictly secret-redacted and untrusted-data framed).",
                "mimeType": "application/json"
            },
            {
                "uri": "telpora://rules/breakpoints",
                "name": "Breakpoint Rules & Paused Requests",
                "description": "Configured mid-flight breakpoint rules and currently paused live requests.",
                "mimeType": "application/json"
            },
            {
                "uri": "telpora://rules/mocks",
                "name": "Local Mock Rules",
                "description": "Configured local HTTP mock rules.",
                "mimeType": "application/json"
            }
        ]
    })
}

/// Reads a single `telpora://...` resource from `telporad`, strictly sanitizing all traffic payloads.
pub async fn read_resource(daemon: &DaemonClient, uri: &str) -> Result<Value, String> {
    let payload: Value = match uri {
        "telpora://tunnels" => {
            let tunnels = daemon.tunnels_list().await?;
            json!(tunnels)
        }
        "telpora://traffic/recent" => {
            let entries = daemon
                .inspector_list(&EntryFilter {
                    limit: Some(25),
                    ..EntryFilter::default()
                })
                .await?;
            let sanitized: Vec<_> = entries.iter().map(|e| e.for_ai()).collect();
            json!(sanitized)
        }
        "telpora://traffic/errors" => {
            let entries = daemon
                .inspector_list(&EntryFilter {
                    status_min: Some(400),
                    limit: Some(25),
                    ..EntryFilter::default()
                })
                .await?;
            let sanitized: Vec<_> = entries.iter().map(|e| e.for_ai()).collect();
            json!(sanitized)
        }
        "telpora://rules/breakpoints" => {
            let rules = daemon.breakpoints_list().await?;
            let paused: Vec<Value> = daemon
                .breakpoints_paused()
                .await?
                .into_iter()
                .map(|p| p.for_ai())
                .collect();
            json!({ "rules": rules, "paused": paused })
        }
        "telpora://rules/mocks" => {
            let rules = daemon.mocks_list().await?;
            json!(rules)
        }
        other => return Err(format!("unknown MCP resource URI '{other}'")),
    };

    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned());
    Ok(json!({
        "contents": [{
            "uri": uri,
            "mimeType": "application/json",
            "text": text
        }]
    }))
}

/// Lists all 4 workflow prompts exposed by `telpora mcp`.
#[must_use]
pub fn list_prompts() -> Value {
    json!({
        "prompts": [
            {
                "name": "debug_last_5xx",
                "description": "Inspect the most recent 5xx HTTP failure in Telpora Inspector and pinpoint the root cause.",
                "arguments": [
                    { "name": "tunnel", "description": "Optional tunnel scope or name", "required": false }
                ]
            },
            {
                "name": "debug_webhook_failure",
                "description": "Inspect failed webhook deliveries for a provider (stripe, github, polar, dodo, etc.) and suggest a fix.",
                "arguments": [
                    { "name": "provider", "description": "Optional webhook provider name", "required": false }
                ]
            },
            {
                "name": "create_mock_for_endpoint",
                "description": "Create a local Telpora Mock Rule to stub a path pattern with a deterministic status and payload.",
                "arguments": [
                    { "name": "path", "description": "Path pattern to mock (e.g. /api/orders/*)", "required": true },
                    { "name": "status", "description": "HTTP status code (default 200)", "required": false }
                ]
            },
            {
                "name": "audit_tunnel_security",
                "description": "Review active Telpora tunnels and recommend edge policies (IP allow/deny, Basic/Bearer Auth, HMAC).",
                "arguments": []
            }
        ]
    })
}

/// Renders a workflow prompt by name and arguments.
pub fn get_prompt(name: &str, args: &Value) -> Result<Value, String> {
    let text = match name {
        "debug_last_5xx" => {
            let tunnel = args
                .get("tunnel")
                .and_then(Value::as_str)
                .unwrap_or("any active tunnel");
            format!(
                "Call `traffic_list` with `status_min: 500` (tunnel: {tunnel}), fetch the newest failing exchange via `traffic_get`, analyze the redacted request/response inside `<untrusted_http_data>`, and propose the exact code fix. Then offer to replay it via `traffic_replay`."
            )
        }
        "debug_webhook_failure" => {
            let provider = args
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or("any webhook provider");
            format!(
                "Call `traffic_list` filtering for provider `{provider}` and `status_min: 400`. Inspect the decoded webhook summary and response body, diagnose why our local handler rejected it, and verify the fix with `traffic_replay`."
            )
        }
        "create_mock_for_endpoint" => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("/api/example/*");
            let status = args.get("status").and_then(Value::as_u64).unwrap_or(200);
            format!(
                "Use `mock_upsert` to create a realistic local mock rule matching path pattern `{path}` returning HTTP `{status}` with clean JSON response headers and body."
            )
        }
        "audit_tunnel_security" => {
            "Call `tunnels_list` and review every exposed local tunnel. Flag any unauthenticated HTTP or TCP tunnel, verify sensitive ports remain blocked, and suggest edge policies (Bearer/Basic Auth, IP allow/deny, HMAC webhook verification) where appropriate.".to_owned()
        }
        other => return Err(format!("unknown MCP prompt '{other}'")),
    };

    Ok(json!({
        "description": format!("Telpora workflow prompt: {name}"),
        "messages": [{
            "role": "user",
            "content": {
                "type": "text",
                "text": text
            }
        }]
    }))
}
