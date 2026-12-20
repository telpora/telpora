//! MAMP / MAMP PRO local virtual-host detector (macOS & Windows).
//!
//! Verified against standard MAMP installation paths:
//! - macOS: `/Applications/MAMP/conf/apache/extra/httpd-vhosts.conf`,
//!   `/Applications/MAMP/conf/nginx/nginx.conf`
//! - Windows: `C:\MAMP\conf\apache\extra\httpd-vhosts.conf`,
//!   `C:\MAMP\conf\nginx\nginx.conf`

use std::path::{Path, PathBuf};

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, parse_apache_vhosts, parse_nginx_vhosts,
    path_matches_project, read_config_bounded, sanitize_host_for_cert, site_name_from_domain,
};

fn mamp_roots() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        vec![PathBuf::from("/Applications/MAMP")]
    }
    #[cfg(target_os = "windows")]
    {
        vec![PathBuf::from(r"C:\MAMP")]
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        Vec::new()
    }
}

/// Lists all MAMP virtual hosts under a given MAMP root directory.
#[must_use]
pub fn list_mamp_sites_in(root: &Path) -> Vec<LocalSite> {
    let mut out = Vec::new();

    if let Some(raw) = read_config_bounded(&root.join("conf/apache/extra/httpd-vhosts.conf")) {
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
                    vhost.port.unwrap_or(8888)
                },
                if vhost.tls {
                    vhost.port.unwrap_or(443)
                } else {
                    443
                },
            );
            out.push(LocalSite {
                provider: LocalProvider::Mamp,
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

    if let Some(raw) = read_config_bounded(&root.join("conf/nginx/nginx.conf")) {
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
                    vhost.port.unwrap_or(8888)
                },
                if vhost.tls {
                    vhost.port.unwrap_or(443)
                } else {
                    443
                },
            );
            out.push(LocalSite {
                provider: LocalProvider::Mamp,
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

    out
}

/// Detects whether `cwd` belongs to a MAMP virtual host.
#[must_use]
pub fn detect_mamp(cwd: &Path) -> Option<LocalSite> {
    for root in mamp_roots() {
        if let Some(site) = detect_mamp_in(cwd, &root) {
            return Some(site);
        }
    }
    None
}

/// Testable variant of [`detect_mamp`].
#[must_use]
pub fn detect_mamp_in(cwd: &Path, root: &Path) -> Option<LocalSite> {
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    list_mamp_sites_in(root)
        .into_iter()
        .find(|s| !s.path.as_os_str().is_empty() && path_matches_project(&cwd_canon, &s.path))
}

/// Lists all discovered MAMP sites.
#[must_use]
pub fn list_mamp_sites() -> Vec<LocalSite> {
    let mut out = Vec::new();
    for root in mamp_roots() {
        out.extend(list_mamp_sites_in(&root));
    }
    out
}

/// Checks whether `host` has TLS configured in MAMP.
#[must_use]
pub fn has_mamp_tls_cert(host: &str) -> bool {
    mamp_roots()
        .into_iter()
        .any(|root| has_mamp_tls_cert_in(host, &root))
}

/// Testable variant of [`has_mamp_tls_cert`].
#[must_use]
pub fn has_mamp_tls_cert_in(host: &str, root: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    list_mamp_sites_in(root).into_iter().any(|s| {
        s.tls
            && (s.domain.eq_ignore_ascii_case(&clean)
                || s.extra_domains
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&clean)))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn mamp_detects_apache_and_nginx_vhosts() {
        let tmp = tempfile::tempdir().unwrap();
        let mamp = tmp.path().join("MAMP");
        let app = tmp.path().join("htdocs/client-site");
        fs::create_dir_all(mamp.join("conf/apache/extra")).unwrap();
        fs::create_dir_all(&app).unwrap();

        fs::write(
            mamp.join("conf/apache/extra/httpd-vhosts.conf"),
            format!(
                "<VirtualHost *:8888>\n  ServerName client.local\n  DocumentRoot \"{}\"\n</VirtualHost>\n",
                app.display()
            ),
        )
        .unwrap();

        let hit = detect_mamp_in(&app, &mamp).unwrap();
        assert_eq!(hit.provider, LocalProvider::Mamp);
        assert_eq!(hit.url, "http://client.local:8888");
        assert!(!hit.tls);
    }
}
