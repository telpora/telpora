//! Laragon (`laragon.org`) local Windows development environment detector.
//!
//! Verified against official Laragon documentation:
//! - Install roots: `%LARAGON_ROOT%`, `C:\laragon`, `D:\laragon`, `%USERPROFILE%\laragon`
//! - Config: `<root>\usr\laragon.ini` (`DocumentRoot`, `HostnameFormat`, `AutoVirtualHosts`,
//!   `SSLEnabled`, `Port`, `SSLPort`)
//! - Explicit vhosts: `<root>\etc\nginx\sites-enabled\*.conf`, `<root>\etc\apache2\sites-enabled\*.conf`
//! - SSL cert: `<root>\etc\ssl\laragon.crt`

use std::fs;
use std::path::{Path, PathBuf};

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, match_parked_cwd, parse_apache_vhosts,
    parse_nginx_vhosts, path_matches_project, read_config_bounded, sanitize_host_for_cert,
    scan_parked_subdirs, site_name_from_domain,
};

#[derive(Debug, Clone)]
struct LaragonIni {
    document_root: PathBuf,
    hostname_format: String,
    auto_vhosts: bool,
    ssl_enabled: bool,
    http_port: u16,
    https_port: u16,
}

fn laragon_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(env_root) = std::env::var_os("LARAGON_ROOT").filter(|v| !v.is_empty()) {
        roots.push(PathBuf::from(env_root));
    }
    #[cfg(target_os = "windows")]
    {
        roots.push(PathBuf::from(r"C:\laragon"));
        roots.push(PathBuf::from(r"D:\laragon"));
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join("laragon"));
        }
    }
    roots
}

fn parse_ini_bool(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed == "-1" || trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
}

fn load_laragon_ini(root: &Path) -> Option<LaragonIni> {
    let ini_path = root.join("usr/laragon.ini");
    let raw = read_config_bounded(&ini_path)?;

    let mut document_root = root.join("www");
    let mut hostname_format = "{name}.test".to_owned();
    let mut auto_vhosts = true;
    let mut ssl_enabled = false;
    let mut http_port = 80u16;
    let mut https_port = 443u16;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with(';')
            || trimmed.starts_with('#')
            || trimmed.starts_with('[')
        {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches('"');
            if key.eq_ignore_ascii_case("DocumentRoot") && !val.is_empty() {
                document_root = PathBuf::from(val);
            } else if key.eq_ignore_ascii_case("HostnameFormat") && !val.is_empty() {
                hostname_format = val.to_owned();
            } else if key.eq_ignore_ascii_case("AutoVirtualHosts") {
                auto_vhosts = parse_ini_bool(val);
            } else if key.eq_ignore_ascii_case("SSLEnabled") {
                ssl_enabled = parse_ini_bool(val);
            } else if key.eq_ignore_ascii_case("Port")
                && let Ok(p) = val.parse::<u16>()
                && p > 0
            {
                http_port = p;
            } else if key.eq_ignore_ascii_case("SSLPort")
                && let Ok(p) = val.parse::<u16>()
                && p > 0
            {
                https_port = p;
            }
        }
    }

    Some(LaragonIni {
        document_root,
        hostname_format,
        auto_vhosts,
        ssl_enabled,
        http_port,
        https_port,
    })
}

fn format_laragon_domain(template: &str, name: &str) -> String {
    if template.contains("{name}") {
        template.replace("{name}", name).to_ascii_lowercase()
    } else {
        format!("{name}.test").to_ascii_lowercase()
    }
}

fn collect_explicit_vhosts(root: &Path, ini: Option<&LaragonIni>) -> Vec<LocalSite> {
    let mut out = Vec::new();
    let default_ssl = ini.is_some_and(|i| i.ssl_enabled);
    let default_http = ini.map_or(80, |i| i.http_port);
    let default_https = ini.map_or(443, |i| i.https_port);

    if let Ok(entries) = fs::read_dir(root.join("etc/nginx/sites-enabled")) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("conf") {
                continue;
            }
            let Some(raw) = read_config_bounded(&p) else {
                continue;
            };
            for vhost in parse_nginx_vhosts(&raw) {
                let mut iter = vhost.domains.into_iter();
                let Some(primary) = iter.next() else {
                    continue;
                };
                let tls = vhost.tls || default_ssl;
                let (url, port) = build_site_url(
                    &primary,
                    tls,
                    if tls {
                        default_http
                    } else {
                        vhost.port.unwrap_or(default_http)
                    },
                    if tls {
                        vhost.port.unwrap_or(default_https)
                    } else {
                        default_https
                    },
                );
                out.push(LocalSite {
                    provider: LocalProvider::Laragon,
                    site_name: site_name_from_domain(&primary),
                    domain: primary,
                    extra_domains: iter.collect(),
                    url,
                    tls,
                    port,
                    path: vhost.root.map(crate::clean_canonical).unwrap_or_default(),
                    paused: false,
                    explicit: true,
                    detail: Some("Nginx".to_owned()),
                });
            }
        }
    }

    if let Ok(entries) = fs::read_dir(root.join("etc/apache2/sites-enabled")) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("conf") {
                continue;
            }
            let Some(raw) = read_config_bounded(&p) else {
                continue;
            };
            for vhost in parse_apache_vhosts(&raw) {
                let mut iter = vhost.domains.into_iter();
                let Some(primary) = iter.next() else {
                    continue;
                };
                let tls = vhost.tls || default_ssl;
                let (url, port) = build_site_url(
                    &primary,
                    tls,
                    if tls {
                        default_http
                    } else {
                        vhost.port.unwrap_or(default_http)
                    },
                    if tls {
                        vhost.port.unwrap_or(default_https)
                    } else {
                        default_https
                    },
                );
                out.push(LocalSite {
                    provider: LocalProvider::Laragon,
                    site_name: site_name_from_domain(&primary),
                    domain: primary,
                    extra_domains: iter.collect(),
                    url,
                    tls,
                    port,
                    path: vhost.root.map(crate::clean_canonical).unwrap_or_default(),
                    paused: false,
                    explicit: true,
                    detail: Some("Apache".to_owned()),
                });
            }
        }
    }

    out
}

/// Lists all Laragon sites from a specific Laragon root directory.
#[must_use]
pub fn list_laragon_sites_in(root: &Path) -> Vec<LocalSite> {
    let ini = load_laragon_ini(root);
    let mut out = collect_explicit_vhosts(root, ini.as_ref());

    if let Some(ref cfg) = ini
        && cfg.auto_vhosts
    {
        for (dir_name, path) in scan_parked_subdirs(&cfg.document_root) {
            let domain = format_laragon_domain(&cfg.hostname_format, &dir_name);
            let (url, port) =
                build_site_url(&domain, cfg.ssl_enabled, cfg.http_port, cfg.https_port);
            out.push(LocalSite {
                provider: LocalProvider::Laragon,
                site_name: dir_name,
                domain,
                extra_domains: Vec::new(),
                url,
                tls: cfg.ssl_enabled,
                port,
                path,
                paused: false,
                explicit: false,
                detail: None,
            });
        }
    }

    out
}

/// Detects whether `cwd` belongs to a Laragon site.
#[must_use]
pub fn detect_laragon(cwd: &Path) -> Option<LocalSite> {
    for root in laragon_roots() {
        if let Some(site) = detect_laragon_in(cwd, &root) {
            return Some(site);
        }
    }
    None
}

/// Testable variant of [`detect_laragon`].
#[must_use]
pub fn detect_laragon_in(cwd: &Path, root: &Path) -> Option<LocalSite> {
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    let ini = load_laragon_ini(root);
    for site in collect_explicit_vhosts(root, ini.as_ref()) {
        if !site.path.as_os_str().is_empty() && path_matches_project(&cwd_canon, &site.path) {
            return Some(site);
        }
    }
    if let Some(ref cfg) = ini
        && cfg.auto_vhosts
        && let Some((dir_name, path)) = match_parked_cwd(&cwd_canon, &cfg.document_root)
    {
        let domain = format_laragon_domain(&cfg.hostname_format, &dir_name);
        let (url, port) = build_site_url(&domain, cfg.ssl_enabled, cfg.http_port, cfg.https_port);
        return Some(LocalSite {
            provider: LocalProvider::Laragon,
            site_name: dir_name,
            domain,
            extra_domains: Vec::new(),
            url,
            tls: cfg.ssl_enabled,
            port,
            path,
            paused: false,
            explicit: false,
            detail: None,
        });
    }
    None
}

/// Lists all discovered Laragon sites across standard roots.
#[must_use]
pub fn list_laragon_sites() -> Vec<LocalSite> {
    let mut out = Vec::new();
    for root in laragon_roots() {
        out.extend(list_laragon_sites_in(&root));
    }
    out
}

/// Checks whether `host` has SSL enabled under Laragon.
#[must_use]
pub fn has_laragon_tls_cert(host: &str) -> bool {
    laragon_roots()
        .into_iter()
        .any(|root| has_laragon_tls_cert_in(host, &root))
}

/// Testable variant of [`has_laragon_tls_cert`].
#[must_use]
pub fn has_laragon_tls_cert_in(host: &str, root: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    list_laragon_sites_in(root)
        .into_iter()
        .any(|s| s.tls && s.domain.eq_ignore_ascii_case(&clean))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laragon_detects_ini_auto_vhosts_and_ssl() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("laragon");
        let www = root.join("www");
        let shop = www.join("myshop");
        fs::create_dir_all(root.join("usr")).unwrap();
        fs::create_dir_all(&shop).unwrap();

        fs::write(
            root.join("usr/laragon.ini"),
            format!(
                "[preferences]\nDocumentRoot={}\nHostnameFormat={{name}}.test\nAutoVirtualHosts=-1\n[apache]\nSSLEnabled=-1\n",
                www.display()
            ),
        )
        .unwrap();

        let hit = detect_laragon_in(&shop, &root).unwrap();
        assert_eq!(hit.provider, LocalProvider::Laragon);
        assert_eq!(hit.domain, "myshop.test");
        assert_eq!(hit.url, "https://myshop.test");
        assert!(hit.tls);

        assert!(has_laragon_tls_cert_in("myshop.test", &root));
        assert!(!has_laragon_tls_cert_in("../escape", &root));
    }
}
