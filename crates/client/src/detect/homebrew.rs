//! Homebrew raw Nginx (`servers/*.conf`) & Apache (`httpd/extra/httpd-vhosts.conf`) detector.
//!
//! Verified against standard Homebrew prefixes (Apple Silicon `/opt/homebrew`, Intel `/usr/local`):
//! - `/opt/homebrew/etc/nginx/servers/*.conf` & `/usr/local/etc/nginx/servers/*.conf`
//! - `/opt/homebrew/etc/httpd/extra/httpd-vhosts.conf` & `/usr/local/etc/httpd/extra/httpd-vhosts.conf`

use std::fs;
use std::path::{Path, PathBuf};

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, parse_apache_vhosts, parse_nginx_vhosts,
    path_matches_project, read_config_bounded, sanitize_host_for_cert, site_name_from_domain,
};

fn homebrew_prefixes() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        vec![PathBuf::from("/opt/homebrew"), PathBuf::from("/usr/local")]
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

/// Lists all Homebrew Nginx and Apache vhost sites under a Homebrew prefix.
#[must_use]
pub fn list_homebrew_sites_in(prefix: &Path) -> Vec<LocalSite> {
    let mut out = Vec::new();

    // 1. Nginx servers/*.conf
    let nginx_dir = prefix.join("etc/nginx/servers");
    if let Ok(entries) = fs::read_dir(&nginx_dir) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        for file in files {
            let Some(raw) = read_config_bounded(&file) else {
                continue;
            };
            for vhost in parse_nginx_vhosts(&raw) {
                let mut iter = vhost.domains.into_iter();
                let Some(primary) = iter.next() else {
                    continue;
                };
                let (url, port) = build_site_url(
                    &primary,
                    vhost.tls,
                    if vhost.tls {
                        80
                    } else {
                        vhost.port.unwrap_or(80)
                    },
                    if vhost.tls {
                        vhost.port.unwrap_or(443)
                    } else {
                        443
                    },
                );
                out.push(LocalSite {
                    provider: LocalProvider::Homebrew,
                    site_name: site_name_from_domain(&primary),
                    domain: primary,
                    extra_domains: iter.collect(),
                    url,
                    tls: vhost.tls,
                    port,
                    path: vhost.root.map(crate::clean_canonical).unwrap_or_default(),
                    paused: false,
                    explicit: true,
                    detail: Some("Nginx".to_owned()),
                });
            }
        }
    }

    // 2. Apache httpd/extra/httpd-vhosts.conf
    if let Some(raw) = read_config_bounded(&prefix.join("etc/httpd/extra/httpd-vhosts.conf")) {
        for vhost in parse_apache_vhosts(&raw) {
            let mut iter = vhost.domains.into_iter();
            let Some(primary) = iter.next() else {
                continue;
            };
            let (url, port) = build_site_url(
                &primary,
                vhost.tls,
                if vhost.tls {
                    80
                } else {
                    vhost.port.unwrap_or(8080)
                },
                if vhost.tls {
                    vhost.port.unwrap_or(443)
                } else {
                    443
                },
            );
            out.push(LocalSite {
                provider: LocalProvider::Homebrew,
                site_name: site_name_from_domain(&primary),
                domain: primary,
                extra_domains: iter.collect(),
                url,
                tls: vhost.tls,
                port,
                path: vhost.root.map(crate::clean_canonical).unwrap_or_default(),
                paused: false,
                explicit: true,
                detail: Some("Apache".to_owned()),
            });
        }
    }

    out
}

/// Detects whether `cwd` belongs to a Homebrew Nginx/Apache virtual host.
#[must_use]
pub fn detect_homebrew(cwd: &Path) -> Option<LocalSite> {
    for prefix in homebrew_prefixes() {
        if let Some(site) = detect_homebrew_in(cwd, &prefix) {
            return Some(site);
        }
    }
    None
}

/// Testable variant of [`detect_homebrew`].
#[must_use]
pub fn detect_homebrew_in(cwd: &Path, prefix: &Path) -> Option<LocalSite> {
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    list_homebrew_sites_in(prefix)
        .into_iter()
        .find(|s| !s.path.as_os_str().is_empty() && path_matches_project(&cwd_canon, &s.path))
}

/// Lists all discovered Homebrew Nginx/Apache sites.
#[must_use]
pub fn list_homebrew_sites() -> Vec<LocalSite> {
    let mut out = Vec::new();
    for prefix in homebrew_prefixes() {
        out.extend(list_homebrew_sites_in(&prefix));
    }
    out
}

/// Checks whether `host` has TLS enabled in Homebrew Nginx/Apache configs.
#[must_use]
pub fn has_homebrew_tls_cert(host: &str) -> bool {
    homebrew_prefixes()
        .into_iter()
        .any(|prefix| has_homebrew_tls_cert_in(host, &prefix))
}

/// Testable variant of [`has_homebrew_tls_cert`].
#[must_use]
pub fn has_homebrew_tls_cert_in(host: &str, prefix: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    list_homebrew_sites_in(prefix).into_iter().any(|s| {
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
    fn homebrew_detects_nginx_servers_and_apache_vhosts() {
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("homebrew");
        let nginx_app = tmp.path().join("projects/api");
        let apache_app = tmp.path().join("projects/legacy");
        fs::create_dir_all(prefix.join("etc/nginx/servers")).unwrap();
        fs::create_dir_all(prefix.join("etc/httpd/extra")).unwrap();
        fs::create_dir_all(nginx_app.join("public")).unwrap();
        fs::create_dir_all(&apache_app).unwrap();

        fs::write(
            prefix.join("etc/nginx/servers/api.conf"),
            format!(
                "server {{\n  listen 443 ssl;\n  server_name api.test;\n  root {};\n}}\n",
                nginx_app.join("public").display()
            ),
        )
        .unwrap();
        fs::write(
            prefix.join("etc/httpd/extra/httpd-vhosts.conf"),
            format!(
                "<VirtualHost *:8080>\n  ServerName legacy.test\n  DocumentRoot \"{}\"\n</VirtualHost>\n",
                apache_app.display()
            ),
        )
        .unwrap();

        let hit1 = detect_homebrew_in(&nginx_app, &prefix).unwrap();
        assert_eq!(hit1.provider, LocalProvider::Homebrew);
        assert_eq!(hit1.url, "https://api.test");
        assert!(hit1.tls);

        let hit2 = detect_homebrew_in(&apache_app, &prefix).unwrap();
        assert_eq!(hit2.url, "http://legacy.test:8080");
        assert!(!hit2.tls);

        assert_eq!(list_homebrew_sites_in(&prefix).len(), 2);
        assert!(has_homebrew_tls_cert_in("api.test", &prefix));
        assert!(!has_homebrew_tls_cert_in("../escape", &prefix));
    }
}
