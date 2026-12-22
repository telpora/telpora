//! Actionable, once-per-project mixed-content proxy warnings (`D32`).
//!
//! All framework snippets are strictly loopback-scoped (`127.0.0.1` / `::1`) — never
//! recommending wildcard `trustProxies('*')`. Sample URLs always strip query strings and
//! fragments so auth tokens or signed query parameters never leak into warnings or logs.

use std::path::Path;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::detect::site::detect_project_framework;

/// Structured warning emitted at most once per `(project_key, target_host)` when an HTTP-only
/// upstream emits `http://<public-host>` URLs over an HTTPS tunnel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyWarningPayload {
    pub id: String,
    pub tunnel_id: String,
    pub dismiss_key: String,
    pub framework: String,
    pub title: String,
    pub fix_snippet: String,
    pub file_hint: String,
    /// Query- and fragment-stripped sample URL (`scheme://host/path`).
    pub sample_url: String,
}

/// Framework-specific 1-line loopback proxy trust remediation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameworkProxyFix {
    pub framework: &'static str,
    pub fix_snippet: &'static str,
    pub file_hint: &'static str,
}

/// Strips `?query` and `#fragment` from a URL so tokens/secrets never leak into warnings or logs.
#[must_use]
pub fn strip_url_query_and_fragment(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(mut parsed) = Url::parse(trimmed) {
        parsed.set_query(None);
        parsed.set_fragment(None);
        return parsed.into();
    }
    let without_frag = trimmed.split('#').next().unwrap_or(trimmed);
    without_frag
        .split('?')
        .next()
        .unwrap_or(without_frag)
        .to_owned()
}

/// Computes a stable dismissal key scoped to `(project_or_target, target_host)`.
#[must_use]
pub fn warning_dismiss_key(cwd: Option<&str>, target_host: &str) -> String {
    let scope = cwd
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(target_host);
    format!(
        "mixed_content:{}:{}",
        scope,
        target_host.to_ascii_lowercase()
    )
}

/// Detects the upstream framework from `cwd` (preferred) or response header hints.
#[must_use]
pub fn detect_framework_hint(
    cwd: Option<&Path>,
    resp_headers: &[(String, String)],
) -> Option<String> {
    if let Some(dir) = cwd
        && let Some(fw) = detect_project_framework(dir)
    {
        return Some(fw);
    }

    let mut is_php = false;
    for (k, v) in resp_headers {
        let kl = k.to_ascii_lowercase();
        let vl = v.to_ascii_lowercase();
        if kl == "x-inertia" || kl.starts_with("x-inertia-") {
            return Some("laravel".to_owned());
        }
        if kl == "set-cookie" && vl.contains("xsrf-token=") {
            return Some("laravel".to_owned());
        }
        if kl == "x-drupal-cache" || kl == "x-drupal-dynamic-cache" {
            return Some("drupal".to_owned());
        }
        if kl == "x-powered-by" {
            if vl.contains("express") {
                return Some("express".to_owned());
            }
            if vl.contains("php") {
                is_php = true;
            }
        }
        if kl == "x-pingback" && vl.contains("xmlrpc.php") {
            return Some("wordpress".to_owned());
        }
        if kl == "x-runtime"
            && resp_headers
                .iter()
                .any(|(hk, _)| hk.eq_ignore_ascii_case("x-request-id"))
        {
            // Common Rails pattern only when PHP wasn't seen.
            if !is_php {
                return Some("rails".to_owned());
            }
        }
    }

    if is_php {
        return Some("php".to_owned());
    }
    None
}

/// Returns the exact 1-line loopback-scoped proxy trust fix for a framework.
/// Never recommends wildcard `trustProxies('*')`.
#[must_use]
pub fn framework_proxy_fix(framework: Option<&str>) -> FrameworkProxyFix {
    match framework.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("laravel") => FrameworkProxyFix {
            framework: "laravel",
            fix_snippet: "$middleware->trustProxies(at: ['127.0.0.1', '::1']);",
            file_hint: "bootstrap/app.php",
        },
        Some("symfony") => FrameworkProxyFix {
            framework: "symfony",
            fix_snippet: "TRUSTED_PROXIES=127.0.0.1,::1",
            file_hint: ".env.local",
        },
        Some("django") => FrameworkProxyFix {
            framework: "django",
            fix_snippet: "SECURE_PROXY_SSL_HEADER = (\"HTTP_X_FORWARDED_PROTO\", \"https\")",
            file_hint: "settings.py",
        },
        Some("rails") => FrameworkProxyFix {
            framework: "rails",
            fix_snippet: "config.assume_ssl = true",
            file_hint: "config/environments/development.rb",
        },
        Some("wordpress") => FrameworkProxyFix {
            framework: "wordpress",
            fix_snippet: "if (($_SERVER['HTTP_X_FORWARDED_PROTO'] ?? '') === 'https') { $_SERVER['HTTPS'] = 'on'; }",
            file_hint: "wp-config.php",
        },
        Some("express" | "node" | "nextjs" | "nuxt") => FrameworkProxyFix {
            framework: "express",
            fix_snippet: "app.set('trust proxy', 'loopback');",
            file_hint: "server entry",
        },
        _ => FrameworkProxyFix {
            framework: "generic",
            fix_snippet: "Trust X-Forwarded-Proto: https from loopback (127.0.0.1, ::1) or enable local HTTPS",
            file_hint: "reverse proxy / app config",
        },
    }
}

/// Builds a complete [`ProxyWarningPayload`] with query-stripped `sample_url`.
#[must_use]
pub fn build_mixed_content_warning(
    tunnel_id: &str,
    cwd: Option<&str>,
    target_host: &str,
    resp_headers: &[(String, String)],
    raw_sample_url: &str,
) -> ProxyWarningPayload {
    let detected = detect_framework_hint(cwd.map(Path::new), resp_headers);
    let fix = framework_proxy_fix(detected.as_deref());
    let dismiss_key = warning_dismiss_key(cwd, target_host);
    let sample_url = strip_url_query_and_fragment(raw_sample_url);

    ProxyWarningPayload {
        id: format!("proxy-warning:{tunnel_id}"),
        tunnel_id: tunnel_id.to_owned(),
        dismiss_key,
        framework: fix.framework.to_owned(),
        title: format!(
            "Upstream emitted http:// URLs over HTTPS tunnel ({})",
            fix.framework
        ),
        fix_snippet: fix.fix_snippet.to_owned(),
        file_hint: fix.file_hint.to_owned(),
        sample_url,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_query_and_fragment_removes_tokens() {
        assert_eq!(
            strip_url_query_and_fragment(
                "http://rlmvervo.tlpr.cc/build/assets/app.css?token=secret123&sig=abc#top"
            ),
            "http://rlmvervo.tlpr.cc/build/assets/app.css"
        );
    }

    #[test]
    fn no_framework_fix_recommends_wildcard_trust_proxies() {
        for fw in [
            Some("laravel"),
            Some("symfony"),
            Some("django"),
            Some("rails"),
            Some("wordpress"),
            Some("express"),
            Some("unknown"),
            None,
        ] {
            let fix = framework_proxy_fix(fw);
            assert!(
                !fix.fix_snippet.contains("'*'") && !fix.fix_snippet.contains("\"*\""),
                "wildcard trustProxies forbidden for {fw:?}: {}",
                fix.fix_snippet
            );
        }
    }
}
