//! Caddyfile / FrankenPHP local site block parser and project-level detector.
//!
//! Verified against official Caddy v2 Caddyfile syntax (`caddyserver.com/docs/caddyfile`):
//! - Skips global options blocks (`{ ... }`), named snippets (`(name) { ... }`), and comments (`#`).
//! - Parses site addresses (`https://app.test`, `http://app.test`, `app.localhost`,
//!   `localhost:8080`, `mysite.servbay.local`), `root [*] <dir>`, and `tls ...`.
//! - Reused by `servbay.rs` for ServBay's auto-generated Caddyfiles.

use std::path::{Path, PathBuf};

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, read_config_bounded, site_name_from_domain,
};

/// A parsed site block from a Caddyfile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCaddySite {
    pub domains: Vec<String>,
    pub root: Option<PathBuf>,
    pub port: Option<u16>,
    pub explicit_http: bool,
    pub tls: bool,
}

/// Parses concrete site blocks from a Caddyfile string.
#[must_use]
pub fn parse_caddyfile_sites(raw: &str) -> Vec<ParsedCaddySite> {
    let mut out = Vec::new();
    let mut depth: usize = 0;
    let mut in_site = false;
    let mut skip_block = false;
    let mut current = ParsedCaddySite {
        domains: Vec::new(),
        root: None,
        port: None,
        explicit_http: false,
        tls: false,
    };

    for raw_line in raw.lines() {
        let line = strip_caddy_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }

        let opens = line.chars().filter(|&c| c == '{').count();
        let closes = line.chars().filter(|&c| c == '}').count();

        if depth == 0 && opens > 0 {
            let header = line.split('{').next().unwrap_or("").trim();
            if header.is_empty() || header.starts_with('(') {
                // Global options `{ ... }` or named snippet `(foo) { ... }`
                skip_block = true;
                in_site = false;
            } else {
                skip_block = false;
                in_site = true;
                current = parse_site_header(header);
            }
        } else if in_site && !skip_block && depth >= 1 {
            let mut tokens = line.split_whitespace();
            if let Some(directive) = tokens.next() {
                if directive == "root" {
                    let rest: Vec<&str> = tokens.collect();
                    let path_tok = match rest.as_slice() {
                        ["*", path, ..] => Some(*path),
                        [path, ..] if !path.starts_with('@') => Some(*path),
                        _ => None,
                    };
                    if let Some(p) = path_tok {
                        let clean = p.trim_matches('"').trim_matches('\'');
                        if !clean.is_empty() && !clean.contains('{') {
                            current.root = Some(PathBuf::from(clean));
                        }
                    }
                } else if directive == "tls" {
                    let arg = tokens.next().unwrap_or("");
                    if !arg.eq_ignore_ascii_case("off") {
                        current.tls = true;
                    }
                }
            }
        }

        depth = (depth + opens).saturating_sub(closes);
        if depth == 0 {
            if in_site && !skip_block && !current.domains.is_empty() {
                out.push(current.clone());
            }
            in_site = false;
            skip_block = false;
        }
    }

    out
}

fn strip_caddy_comment(line: &str) -> &str {
    // Only strip `#` outside quotes.
    let mut in_quote = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quote = !in_quote,
            '#' if !in_quote => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_site_header(header: &str) -> ParsedCaddySite {
    let mut site = ParsedCaddySite {
        domains: Vec::new(),
        root: None,
        port: None,
        explicit_http: false,
        tls: false,
    };

    for raw_addr in header.split([',', ' ', '\t']) {
        let addr = raw_addr.trim().trim_end_matches(',');
        if addr.is_empty() || addr.contains('{') || addr.contains('$') || addr.contains('*') {
            continue;
        }
        let (scheme_opt, rest) = if let Some(r) = addr.strip_prefix("https://") {
            (Some("https"), r)
        } else if let Some(r) = addr.strip_prefix("http://") {
            (Some("http"), r)
        } else {
            (None, addr)
        };
        let host_port = rest.split('/').next().unwrap_or(rest);
        let (host, port_opt) = if let Some(p_str) = host_port.strip_prefix(':') {
            ("localhost", p_str.parse::<u16>().ok())
        } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
            (h, p_str.parse::<u16>().ok())
        } else {
            (host_port, None)
        };

        let host_clean = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if host_clean.is_empty() {
            continue;
        }

        match scheme_opt {
            Some("https") => site.tls = true,
            Some("http") => site.explicit_http = true,
            // In Caddy v2, a bare hostname without `:port` or `http://` defaults to HTTPS.
            None if port_opt.is_none() || port_opt == Some(443) => site.tls = true,
            _ => {}
        }
        if let Some(p) = port_opt
            && site.port.is_none()
        {
            site.port = Some(p);
        }
        if !site.domains.contains(&host_clean) {
            site.domains.push(host_clean);
        }
    }

    if site.explicit_http && !site.tls {
        site.tls = false;
    }

    site
}

fn is_local_caddy_host(host: &str) -> bool {
    host == "localhost"
        || host == "127.0.0.1"
        || host.ends_with(".localhost")
        || host.ends_with(".test")
        || host.ends_with(".local")
}

/// Detects a concrete local development address from `cwd/Caddyfile`.
#[must_use]
pub fn detect_project_caddyfile(cwd: &Path) -> Option<LocalSite> {
    let raw = read_config_bounded(&cwd.join("Caddyfile"))?;
    let sites = parse_caddyfile_sites(&raw);
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());

    for parsed in sites {
        let local_domains: Vec<String> = parsed
            .domains
            .into_iter()
            .filter(|d| is_local_caddy_host(d))
            .collect();
        if local_domains.is_empty() {
            continue;
        }
        let mut iter = local_domains.into_iter();
        let primary = iter.next()?;
        let extra_domains: Vec<String> = iter.collect();
        let http_port = if parsed.tls {
            80
        } else {
            parsed.port.unwrap_or(80)
        };
        let https_port = if parsed.tls {
            parsed.port.unwrap_or(443)
        } else {
            443
        };
        let (url, port) = build_site_url(&primary, parsed.tls, http_port, https_port);

        return Some(LocalSite {
            provider: LocalProvider::Caddy,
            site_name: site_name_from_domain(&primary),
            domain: primary,
            extra_domains,
            url,
            tls: parsed.tls,
            port,
            path: cwd_canon,
            paused: false,
            explicit: true,
            detail: Some("Caddyfile".to_owned()),
        });
    }

    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn caddyfile_parses_local_sites_and_skips_global_and_prod_blocks() {
        let raw = r#"
{
    admin off
    local_certs
}

(common) {
    encode gzip
}

{$PROD_DOMAIN} {
    reverse_proxy app:8000
}

myapp.localhost {
    tls internal
    root * /Users/dev/myapp/public
    php_fastcgi 127.0.0.1:9000
}

http://localhost:8080 {
    file_server
}
"#;
        let parsed = parse_caddyfile_sites(raw);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].domains, vec!["myapp.localhost"]);
        assert!(parsed[0].tls);
        assert_eq!(
            parsed[0].root,
            Some(PathBuf::from("/Users/dev/myapp/public"))
        );
        assert_eq!(parsed[1].domains, vec!["localhost"]);
        assert!(!parsed[1].tls);
        assert_eq!(parsed[1].port, Some(8080));

        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("Caddyfile"), raw).unwrap();
        let hit = detect_project_caddyfile(tmp.path()).unwrap();
        assert_eq!(hit.provider, LocalProvider::Caddy);
        assert_eq!(hit.url, "https://myapp.localhost");
    }

    #[test]
    fn caddyfile_ignores_public_production_domains() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(
            tmp.path().join("Caddyfile"),
            "example.com {\n  reverse_proxy 127.0.0.1:3000\n}\n",
        )
        .unwrap();
        assert!(detect_project_caddyfile(tmp.path()).is_none());
    }
}
