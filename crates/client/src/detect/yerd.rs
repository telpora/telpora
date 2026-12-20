//! Yerd (`github.com/forjedio/yerd`, `yerd.app`) local PHP development environment detector.
//!
//! Verified from official `yerd.app` documentation:
//! - Global config: `~/Library/Application Support/io.yerd.Yerd/yerd.toml` (macOS),
//!   `$XDG_CONFIG_HOME/yerd/yerd.toml` / `~/.config/yerd/yerd.toml` (Linux)
//! - Data/certs dir: `~/Library/Application Support/io.yerd.Yerd/` (macOS),
//!   `$XDG_DATA_HOME/yerd/` / `~/.local/share/yerd/` (Linux)
//! - `[parked] paths = [...]` in global `yerd.toml`
//! - Project-level `.yerd.toml`: `name`, `tld`, `https` / `secure`, `[domains] add = [...]`
//!
//! Best-effort resilient handling:
//! - Explicit linked site table shapes in global `yerd.toml` (`[[sites]]`, `[sites.<name>]`,
//!   `[[links]]`, `[links.<name>]`) and port keys (`http_port`/`https_port`, `[proxy]`, `[server]`)
//!   are parsed flexibly via `toml::Value` so minor upstream schema changes remain compatible.

use std::path::{Path, PathBuf};

use toml::Value;

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, has_cert_in_dir, match_parked_cwd,
    path_matches_project, qualify_domain, read_config_bounded, sanitize_host_for_cert,
    scan_parked_subdirs, site_name_from_domain,
};

#[derive(Debug, Clone)]
struct YerdGlobal {
    tld: String,
    http_port: u16,
    https_port: u16,
    parked_paths: Vec<PathBuf>,
    linked: Vec<YerdLinkedSite>,
}

impl Default for YerdGlobal {
    fn default() -> Self {
        Self {
            tld: "test".to_owned(),
            http_port: 80,
            https_port: 443,
            parked_paths: Vec::new(),
            linked: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct YerdLinkedSite {
    name: String,
    path: PathBuf,
    domains: Vec<String>,
    tls: bool,
}

fn default_yerd_paths() -> Option<(PathBuf, PathBuf)> {
    let home = dirs::home_dir()?;
    #[cfg(target_os = "macos")]
    {
        let base = home.join("Library/Application Support/io.yerd.Yerd");
        Some((base.join("yerd.toml"), base.join("certs")))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let cfg_root = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        let data_root = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"));
        Some((
            cfg_root.join("yerd/yerd.toml"),
            data_root.join("yerd/certs"),
        ))
    }
}

fn load_yerd_global(config_path: &Path) -> YerdGlobal {
    let Some(raw) = read_config_bounded(config_path) else {
        return YerdGlobal::default();
    };
    let Ok(val) = toml::from_str::<Value>(&raw) else {
        return YerdGlobal::default();
    };

    let tld = val
        .get("dns")
        .and_then(|d| d.get("tld"))
        .and_then(Value::as_str)
        .or_else(|| val.get("tld").and_then(Value::as_str))
        .unwrap_or("test")
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let tld = if tld.is_empty() {
        "test".to_owned()
    } else {
        tld
    };

    let http_port = extract_port(&val, "http_port").unwrap_or(80);
    let https_port = extract_port(&val, "https_port").unwrap_or(443);

    // `[parked] paths = [...]` (verified) with fallback for top-level `parked = [...]`
    let mut parked_paths = Vec::new();
    if let Some(parked) = val.get("parked") {
        if let Some(arr) = parked.get("paths").and_then(Value::as_array) {
            for item in arr {
                if let Some(s) = item.as_str().filter(|s| !s.trim().is_empty()) {
                    parked_paths.push(PathBuf::from(s));
                }
            }
        } else if let Some(arr) = parked.as_array() {
            for item in arr {
                if let Some(s) = item.as_str().filter(|s| !s.trim().is_empty()) {
                    parked_paths.push(PathBuf::from(s));
                }
            }
        }
    }

    // Best-effort linked site extraction from `sites` or `links` (array of tables or keyed table)
    let mut linked = Vec::new();
    for section in ["sites", "links"] {
        if let Some(node) = val.get(section) {
            extract_linked_entries(node, &tld, &mut linked);
        }
    }

    YerdGlobal {
        tld,
        http_port,
        https_port,
        parked_paths,
        linked,
    }
}

fn extract_port(root: &Value, key: &str) -> Option<u16> {
    root.get(key)
        .or_else(|| root.get("proxy").and_then(|p| p.get(key)))
        .or_else(|| root.get("server").and_then(|s| s.get(key)))
        .and_then(Value::as_integer)
        .and_then(|n| u16::try_from(n).ok())
}

fn extract_linked_entries(node: &Value, tld: &str, out: &mut Vec<YerdLinkedSite>) {
    if let Some(arr) = node.as_array() {
        for item in arr {
            if let Some(entry) = parse_linked_table(None, item, tld) {
                out.push(entry);
            }
        }
    } else if let Some(tbl) = node.as_table() {
        for (key, item) in tbl {
            if let Some(entry) = parse_linked_table(Some(key), item, tld) {
                out.push(entry);
            }
        }
    }
}

fn parse_linked_table(key: Option<&str>, item: &Value, tld: &str) -> Option<YerdLinkedSite> {
    let tbl = item.as_table()?;
    let path_str = tbl
        .get("path")
        .or_else(|| tbl.get("root"))
        .or_else(|| tbl.get("dir"))
        .and_then(Value::as_str)?
        .trim();
    if path_str.is_empty() {
        return None;
    }

    let name = tbl
        .get("name")
        .and_then(Value::as_str)
        .or(key)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            Path::new(path_str)
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_ascii_lowercase)
        })?;

    let mut domains = Vec::new();
    if let Some(d) = tbl.get("domain").and_then(Value::as_str)
        && let Some(q) = qualify_domain(d, tld)
    {
        domains.push(q);
    }
    if let Some(arr) = tbl.get("domains").and_then(Value::as_array) {
        for v in arr {
            if let Some(s) = v.as_str()
                && let Some(q) = qualify_domain(s, tld)
                && !domains.contains(&q)
            {
                domains.push(q);
            }
        }
    }
    if domains.is_empty()
        && let Some(q) = qualify_domain(&name, tld)
    {
        domains.push(q);
    }

    let tls = tbl
        .get("secure")
        .or_else(|| tbl.get("https"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    Some(YerdLinkedSite {
        name,
        path: PathBuf::from(path_str),
        domains,
        tls,
    })
}

/// Detects an explicit project-local `.yerd.toml` in `cwd`.
#[must_use]
pub fn detect_yerd_project_marker(cwd: &Path) -> Option<LocalSite> {
    let (cfg_path, certs_dir) = default_yerd_paths()?;
    detect_yerd_project_marker_in(cwd, &cfg_path, &certs_dir)
}

/// Testable variant of [`detect_yerd_project_marker`].
#[must_use]
pub fn detect_yerd_project_marker_in(
    cwd: &Path,
    config_path: &Path,
    certs_dir: &Path,
) -> Option<LocalSite> {
    let raw = read_config_bounded(&cwd.join(".yerd.toml"))?;
    let val = toml::from_str::<Value>(&raw).ok()?;
    let global = load_yerd_global(config_path);
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());

    let tld = val
        .get("tld")
        .and_then(Value::as_str)
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| global.tld.clone());

    let site_name = val
        .get("name")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            cwd_canon
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_ascii_lowercase)
        })?;

    let mut domains = Vec::new();
    if let Some(d) = val.get("domain").and_then(Value::as_str)
        && let Some(q) = qualify_domain(d, &tld)
    {
        domains.push(q);
    }
    if domains.is_empty()
        && let Some(q) = qualify_domain(&site_name, &tld)
    {
        domains.push(q);
    }
    if let Some(add) = val
        .get("domains")
        .and_then(|d| d.get("add"))
        .and_then(Value::as_array)
        .or_else(|| val.get("domains").and_then(Value::as_array))
    {
        for item in add {
            if let Some(s) = item.as_str()
                && let Some(q) = qualify_domain(s, &tld)
                && !domains.contains(&q)
            {
                domains.push(q);
            }
        }
    }
    if domains.is_empty() {
        return None;
    }

    let primary = domains.remove(0);
    let tls = val
        .get("https")
        .or_else(|| val.get("secure"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || has_cert_in_dir(certs_dir, &primary);
    let (url, port) = build_site_url(&primary, tls, global.http_port, global.https_port);

    Some(LocalSite {
        provider: LocalProvider::Yerd,
        site_name,
        domain: primary,
        extra_domains: domains,
        url,
        tls,
        port,
        path: cwd_canon,
        paused: false,
        explicit: true,
        detail: None,
    })
}

/// Detects whether `cwd` is served by Yerd (`.yerd.toml`, global linked site, or parked dir).
#[must_use]
pub fn detect_yerd(cwd: &Path) -> Option<LocalSite> {
    let (cfg_path, certs_dir) = default_yerd_paths()?;
    detect_yerd_in(cwd, &cfg_path, &certs_dir)
}

/// Testable variant of [`detect_yerd`].
#[must_use]
pub fn detect_yerd_in(cwd: &Path, config_path: &Path, certs_dir: &Path) -> Option<LocalSite> {
    if let Some(site) = detect_yerd_project_marker_in(cwd, config_path, certs_dir) {
        return Some(site);
    }

    let global = load_yerd_global(config_path);
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());

    for entry in &global.linked {
        if path_matches_project(&cwd_canon, &entry.path) {
            return linked_to_local_site(entry, &global, certs_dir);
        }
    }

    for parked in &global.parked_paths {
        if let Some((dir_name, path)) = match_parked_cwd(&cwd_canon, parked) {
            let domain = qualify_domain(&dir_name, &global.tld)?;
            let tls = has_cert_in_dir(certs_dir, &domain);
            let (url, port) = build_site_url(&domain, tls, global.http_port, global.https_port);
            return Some(LocalSite {
                provider: LocalProvider::Yerd,
                site_name: dir_name,
                domain,
                extra_domains: Vec::new(),
                url,
                tls,
                port,
                path,
                paused: false,
                explicit: false,
                detail: None,
            });
        }
    }

    None
}

/// Lists all discovered Yerd sites (linked + parked directories).
#[must_use]
pub fn list_yerd_sites() -> Vec<LocalSite> {
    let Some((cfg_path, certs_dir)) = default_yerd_paths() else {
        return Vec::new();
    };
    list_yerd_sites_in(&cfg_path, &certs_dir)
}

/// Testable variant of [`list_yerd_sites`].
#[must_use]
pub fn list_yerd_sites_in(config_path: &Path, certs_dir: &Path) -> Vec<LocalSite> {
    let global = load_yerd_global(config_path);
    let mut out = Vec::new();

    for entry in &global.linked {
        if let Some(site) = linked_to_local_site(entry, &global, certs_dir) {
            out.push(site);
        }
    }

    for parked in &global.parked_paths {
        for (dir_name, path) in scan_parked_subdirs(parked) {
            // If the parked project has a `.yerd.toml`, honor its explicit settings (https/name/domains).
            if let Some(explicit_site) =
                detect_yerd_project_marker_in(&path, config_path, certs_dir)
            {
                out.push(explicit_site);
                continue;
            }
            if let Some(domain) = qualify_domain(&dir_name, &global.tld) {
                let tls = has_cert_in_dir(certs_dir, &domain);
                let (url, port) = build_site_url(&domain, tls, global.http_port, global.https_port);
                out.push(LocalSite {
                    provider: LocalProvider::Yerd,
                    site_name: dir_name,
                    domain,
                    extra_domains: Vec::new(),
                    url,
                    tls,
                    port,
                    path,
                    paused: false,
                    explicit: false,
                    detail: None,
                });
            }
        }
    }

    out
}

/// Checks whether `host` has a Yerd TLS cert or is configured `secure`/`https = true`.
#[must_use]
pub fn has_yerd_tls_cert(host: &str) -> bool {
    let Some((cfg_path, certs_dir)) = default_yerd_paths() else {
        return false;
    };
    has_yerd_tls_cert_in(host, &cfg_path, &certs_dir)
}

/// Testable variant of [`has_yerd_tls_cert`].
#[must_use]
pub fn has_yerd_tls_cert_in(host: &str, config_path: &Path, certs_dir: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    if has_cert_in_dir(certs_dir, &clean) {
        return true;
    }
    let global = load_yerd_global(config_path);
    global
        .linked
        .iter()
        .any(|s| s.tls && s.domains.iter().any(|d| d.eq_ignore_ascii_case(&clean)))
}

fn linked_to_local_site(
    entry: &YerdLinkedSite,
    global: &YerdGlobal,
    certs_dir: &Path,
) -> Option<LocalSite> {
    let mut domains = entry.domains.clone();
    if domains.is_empty() {
        return None;
    }
    let primary = domains.remove(0);
    let tls = entry.tls || has_cert_in_dir(certs_dir, &primary);
    let (url, port) = build_site_url(&primary, tls, global.http_port, global.https_port);
    let site_name = if entry.name.is_empty() {
        site_name_from_domain(&primary)
    } else {
        entry.name.clone()
    };
    Some(LocalSite {
        provider: LocalProvider::Yerd,
        site_name,
        domain: primary,
        extra_domains: domains,
        url,
        tls,
        port,
        path: crate::clean_canonical(entry.path.clone()),
        paused: false,
        explicit: true,
        detail: None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn yerd_detects_project_toml_parked_and_linked_sites() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("yerd.toml");
        let certs = tmp.path().join("certs");
        let parked_root = tmp.path().join("Sites");
        let blog = parked_root.join("blog");
        let custom = tmp.path().join("custom-app");
        let marker = tmp.path().join("saas");
        fs::create_dir_all(&certs).unwrap();
        fs::create_dir_all(&blog).unwrap();
        fs::create_dir_all(&custom).unwrap();
        fs::create_dir_all(&marker).unwrap();
        fs::write(certs.join("blog.test.crt"), "cert").unwrap();

        fs::write(
            &cfg,
            format!(
                r#"
[dns]
tld = "test"

[parked]
paths = ["{}"]

[[sites]]
name = "custom"
path = "{}"
secure = true
"#,
                parked_root.display().to_string().replace('\\', "\\\\"),
                custom.display().to_string().replace('\\', "\\\\"),
            ),
        )
        .unwrap();

        fs::write(
            marker.join(".yerd.toml"),
            r#"
name = "my-saas"
https = true

[domains]
add = ["admin.my-saas.test", "*.my-saas.test"]
"#,
        )
        .unwrap();

        // 1. Project .yerd.toml
        let hit_marker = detect_yerd_in(&marker, &cfg, &certs).unwrap();
        assert_eq!(hit_marker.provider, LocalProvider::Yerd);
        assert_eq!(hit_marker.domain, "my-saas.test");
        assert_eq!(hit_marker.url, "https://my-saas.test");
        assert_eq!(hit_marker.extra_domains, vec!["admin.my-saas.test"]);

        // 2. Linked site
        let hit_linked = detect_yerd_in(&custom, &cfg, &certs).unwrap();
        assert_eq!(hit_linked.domain, "custom.test");
        assert!(hit_linked.tls);

        // 3. Parked site with cert
        let hit_parked = detect_yerd_in(&blog, &cfg, &certs).unwrap();
        assert_eq!(hit_parked.domain, "blog.test");
        assert!(hit_parked.tls);
        assert!(!hit_parked.explicit);

        // 4. Global list + TLS cert checks + traversal rejection
        let all = list_yerd_sites_in(&cfg, &certs);
        assert_eq!(all.len(), 2);
        assert!(has_yerd_tls_cert_in("blog.test", &cfg, &certs));
        assert!(has_yerd_tls_cert_in("custom.test", &cfg, &certs));
        assert!(!has_yerd_tls_cert_in("../blog.test", &cfg, &certs));
    }

    #[test]
    fn yerd_degrades_gracefully_on_malformed_toml() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("yerd.toml");
        let certs = tmp.path().join("certs");
        let app = tmp.path().join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(&cfg, "[[[broken toml").unwrap();
        fs::write(app.join(".yerd.toml"), "not = [valid").unwrap();

        assert!(detect_yerd_in(&app, &cfg, &certs).is_none());
        assert!(list_yerd_sites_in(&cfg, &certs).is_empty());
        assert!(!has_yerd_tls_cert_in("app.test", &cfg, &certs));
    }
}
