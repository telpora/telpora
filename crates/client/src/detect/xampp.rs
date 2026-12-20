//! XAMPP local Apache virtual-host detector (macOS, Linux, Windows).
//!
//! Verified against standard XAMPP installation paths:
//! - macOS: `/Applications/XAMPP/xamppfiles/etc/extra/httpd-vhosts.conf`
//! - Linux: `/opt/lampp/etc/extra/httpd-vhosts.conf`
//! - Windows: `C:\xampp\apache\conf\extra\httpd-vhosts.conf`

use std::path::{Path, PathBuf};

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, parse_apache_vhosts, path_matches_project,
    read_config_bounded, sanitize_host_for_cert, site_name_from_domain,
};

fn xampp_vhosts_paths() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        vec![PathBuf::from(
            "/Applications/XAMPP/xamppfiles/etc/extra/httpd-vhosts.conf",
        )]
    }
    #[cfg(target_os = "windows")]
    {
        vec![PathBuf::from(
            r"C:\xampp\apache\conf\extra\httpd-vhosts.conf",
        )]
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        vec![PathBuf::from("/opt/lampp/etc/extra/httpd-vhosts.conf")]
    }
}

/// Lists all XAMPP virtual hosts from a specific `httpd-vhosts.conf`.
#[must_use]
pub fn list_xampp_sites_in(vhosts_conf: &Path) -> Vec<LocalSite> {
    let Some(raw) = read_config_bounded(vhosts_conf) else {
        return Vec::new();
    };
    let mut out = Vec::new();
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
                vhost.port.unwrap_or(80)
            },
            if vhost.tls {
                vhost.port.unwrap_or(443)
            } else {
                443
            },
        );
        out.push(LocalSite {
            provider: LocalProvider::Xampp,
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
    out
}

/// Detects whether `cwd` belongs to an XAMPP virtual host.
#[must_use]
pub fn detect_xampp(cwd: &Path) -> Option<LocalSite> {
    for conf in xampp_vhosts_paths() {
        if let Some(site) = detect_xampp_in(cwd, &conf) {
            return Some(site);
        }
    }
    None
}

/// Testable variant of [`detect_xampp`].
#[must_use]
pub fn detect_xampp_in(cwd: &Path, vhosts_conf: &Path) -> Option<LocalSite> {
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    list_xampp_sites_in(vhosts_conf)
        .into_iter()
        .find(|s| !s.path.as_os_str().is_empty() && path_matches_project(&cwd_canon, &s.path))
}

/// Lists all discovered XAMPP sites.
#[must_use]
pub fn list_xampp_sites() -> Vec<LocalSite> {
    let mut out = Vec::new();
    for conf in xampp_vhosts_paths() {
        out.extend(list_xampp_sites_in(&conf));
    }
    out
}

/// Checks whether `host` has SSL enabled in XAMPP `httpd-vhosts.conf`.
#[must_use]
pub fn has_xampp_tls_cert(host: &str) -> bool {
    xampp_vhosts_paths()
        .into_iter()
        .any(|conf| has_xampp_tls_cert_in(host, &conf))
}

/// Testable variant of [`has_xampp_tls_cert`].
#[must_use]
pub fn has_xampp_tls_cert_in(host: &str, vhosts_conf: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    list_xampp_sites_in(vhosts_conf).into_iter().any(|s| {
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
    fn xampp_detects_vhosts_and_ssl() {
        let tmp = tempfile::tempdir().unwrap();
        let conf = tmp.path().join("httpd-vhosts.conf");
        let app = tmp.path().join("htdocs/crm");
        fs::create_dir_all(&app).unwrap();
        fs::write(
            &conf,
            format!(
                "<VirtualHost *:443>\n  ServerName crm.local\n  DocumentRoot \"{}\"\n  SSLEngine on\n</VirtualHost>\n",
                app.display()
            ),
        )
        .unwrap();

        let hit = detect_xampp_in(&app, &conf).unwrap();
        assert_eq!(hit.provider, LocalProvider::Xampp);
        assert_eq!(hit.url, "https://crm.local");
        assert!(has_xampp_tls_cert_in("crm.local", &conf));
        assert!(!has_xampp_tls_cert_in("../escape", &conf));
    }
}
