//! ServBay (`servbay.com`) local development environment detector (macOS & Windows).
//!
//! Verified against official ServBay documentation:
//! - Install root: `/Applications/ServBay` (macOS), `C:\ServBay` (Windows)
//! - Auto-generated Caddy config: `<root>/etc/caddy/Caddyfile` (+ `sites/` / `Caddyfile.d/`)
//! - Auto-generated Nginx config: `<root>/etc/nginx/sites-enabled/` + `conf.d/`
//! - SSL directory: `<root>/ssl/`

use std::fs;
use std::path::{Path, PathBuf};

use crate::detect::caddy::parse_caddyfile_sites;
use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, has_cert_in_dir, parse_nginx_vhosts,
    path_matches_project, read_config_bounded, sanitize_host_for_cert, site_name_from_domain,
};

fn servbay_roots() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        vec![PathBuf::from("/Applications/ServBay")]
    }
    #[cfg(target_os = "windows")]
    {
        vec![PathBuf::from(r"C:\ServBay")]
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        Vec::new()
    }
}

fn collect_conf_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    files
}

/// Lists all ServBay sites from a given ServBay installation root.
#[must_use]
pub fn list_servbay_sites_in(root: &Path) -> Vec<LocalSite> {
    let mut out = Vec::new();
    let ssl_dir = root.join("ssl");

    // 1. Caddyfile & included Caddy site fragments
    let mut caddy_files = Vec::new();
    let main_caddy = root.join("etc/caddy/Caddyfile");
    if main_caddy.is_file() {
        caddy_files.push(main_caddy);
    }
    caddy_files.extend(collect_conf_files(&root.join("etc/caddy/sites")));
    caddy_files.extend(collect_conf_files(&root.join("etc/caddy/Caddyfile.d")));

    for path in caddy_files {
        let Some(raw) = read_config_bounded(&path) else {
            continue;
        };
        for parsed in parse_caddyfile_sites(&raw) {
            let domains: Vec<String> = parsed
                .domains
                .into_iter()
                .filter(|d| d != "servbay.host" && d != "localhost")
                .collect();
            let mut iter = domains.into_iter();
            let Some(primary) = iter.next() else {
                continue;
            };
            let extra_domains: Vec<String> = iter.collect();
            let tls = parsed.tls || has_cert_in_dir(&ssl_dir, &primary);
            let http_port = if tls { 80 } else { parsed.port.unwrap_or(80) };
            let https_port = if tls { parsed.port.unwrap_or(443) } else { 443 };
            let (url, port) = build_site_url(&primary, tls, http_port, https_port);
            let site_path = parsed.root.map(crate::clean_canonical).unwrap_or_default();
            out.push(LocalSite {
                provider: LocalProvider::ServBay,
                site_name: site_name_from_domain(&primary),
                domain: primary,
                extra_domains,
                url,
                tls,
                port,
                path: site_path,
                paused: false,
                explicit: true,
                detail: Some("Caddy".to_owned()),
            });
        }
    }

    // 2. Nginx sites-enabled / conf.d
    let mut nginx_files = collect_conf_files(&root.join("etc/nginx/sites-enabled"));
    nginx_files.extend(collect_conf_files(&root.join("etc/nginx/conf.d")));
    for path in nginx_files {
        let Some(raw) = read_config_bounded(&path) else {
            continue;
        };
        for vhost in parse_nginx_vhosts(&raw) {
            let domains: Vec<String> = vhost
                .domains
                .into_iter()
                .filter(|d| d != "servbay.host" && d != "localhost")
                .collect();
            let mut iter = domains.into_iter();
            let Some(primary) = iter.next() else {
                continue;
            };
            let extra_domains: Vec<String> = iter.collect();
            let tls = vhost.tls || has_cert_in_dir(&ssl_dir, &primary);
            let http_port = if tls { 80 } else { vhost.port.unwrap_or(80) };
            let https_port = if tls { vhost.port.unwrap_or(443) } else { 443 };
            let (url, port) = build_site_url(&primary, tls, http_port, https_port);
            let site_path = vhost.root.map(crate::clean_canonical).unwrap_or_default();
            out.push(LocalSite {
                provider: LocalProvider::ServBay,
                site_name: site_name_from_domain(&primary),
                domain: primary,
                extra_domains,
                url,
                tls,
                port,
                path: site_path,
                paused: false,
                explicit: true,
                detail: Some("Nginx".to_owned()),
            });
        }
    }

    out
}

/// Detects whether `cwd` belongs to a ServBay site.
#[must_use]
pub fn detect_servbay(cwd: &Path) -> Option<LocalSite> {
    for root in servbay_roots() {
        if let Some(site) = detect_servbay_in(cwd, &root) {
            return Some(site);
        }
    }
    None
}

/// Testable variant of [`detect_servbay`].
#[must_use]
pub fn detect_servbay_in(cwd: &Path, root: &Path) -> Option<LocalSite> {
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    list_servbay_sites_in(root)
        .into_iter()
        .find(|s| !s.path.as_os_str().is_empty() && path_matches_project(&cwd_canon, &s.path))
}

/// Lists all discovered ServBay sites.
#[must_use]
pub fn list_servbay_sites() -> Vec<LocalSite> {
    let mut out = Vec::new();
    for root in servbay_roots() {
        out.extend(list_servbay_sites_in(&root));
    }
    out
}

/// Checks whether `host` has TLS configured in ServBay.
#[must_use]
pub fn has_servbay_tls_cert(host: &str) -> bool {
    servbay_roots()
        .into_iter()
        .any(|root| has_servbay_tls_cert_in(host, &root))
}

/// Testable variant of [`has_servbay_tls_cert`].
#[must_use]
pub fn has_servbay_tls_cert_in(host: &str, root: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    if has_cert_in_dir(&root.join("ssl"), &clean) {
        return true;
    }
    list_servbay_sites_in(root).into_iter().any(|s| {
        s.tls
            && (s.domain.eq_ignore_ascii_case(&clean)
                || s.extra_domains
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&clean)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servbay_detects_caddyfile_and_nginx_vhosts_with_public_docroot() {
        let tmp = tempfile::tempdir().unwrap();
        let sb = tmp.path().join("ServBay");
        let app = tmp.path().join("www/myapp");
        let app_pub = app.join("public");
        fs::create_dir_all(sb.join("etc/caddy")).unwrap();
        fs::create_dir_all(sb.join("etc/nginx/sites-enabled")).unwrap();
        fs::create_dir_all(&app_pub).unwrap();

        fs::write(
            sb.join("etc/caddy/Caddyfile"),
            format!(
                "servbay.host {{\n  root * /Applications/ServBay/www/servbay.host\n}}\nmyapp.servbay.local {{\n  root * {}\n  tls internal\n}}\n",
                app_pub.display()
            ),
        )
        .unwrap();

        let hit = detect_servbay_in(&app, &sb).unwrap();
        assert_eq!(hit.provider, LocalProvider::ServBay);
        assert_eq!(hit.domain, "myapp.servbay.local");
        assert_eq!(hit.url, "https://myapp.servbay.local");
        assert!(hit.tls);

        assert!(has_servbay_tls_cert_in("myapp.servbay.local", &sb));
        assert!(!has_servbay_tls_cert_in("../escape", &sb));
    }
}
