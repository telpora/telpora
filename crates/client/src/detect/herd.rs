//! Laravel Herd & Laravel Valet local site and TLS certificate detection.
//!
//! Verified against official Laravel Herd (`herd.laravel.com`) and Laravel Valet
//! documentation:
//! - Herd macOS: `~/Library/Application Support/Herd/config/valet/{config.json,Sites,Certificates}`
//! - Herd Windows: `%USERPROFILE%\.config\herd\config\valet\{config.json,Sites,Certificates}`
//! - Herd project config: `herd.yml` (`name`, `secured`, `aliases`)
//! - Valet / Valet Linux: `~/.config/valet/{config.json,Sites,Certificates}`, `~/.valet/...`

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, has_cert_in_dir, match_parked_cwd, qualify_domain,
    read_config_bounded, scan_parked_subdirs, site_name_from_domain,
};

/// A detected Laravel Herd or Valet site corresponding to a project directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedHerdSite {
    pub provider: LocalProvider,
    pub site_name: String,
    pub domain: String,
    pub url: String,
    pub tls: bool,
    pub path: PathBuf,
}

#[derive(Debug, Default, Deserialize)]
struct HerdProjectYaml {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    secured: Option<bool>,
    #[serde(default)]
    aliases: Vec<String>,
}

fn herd_valet_locations(home: &Path) -> Vec<(LocalProvider, PathBuf, PathBuf)> {
    vec![
        // 1. Laravel Herd (macOS)
        (
            LocalProvider::Herd,
            home.join("Library/Application Support/Herd/config/valet/config.json"),
            home.join("Library/Application Support/Herd/config/valet/Certificates"),
        ),
        // 2. Laravel Herd (Windows: %USERPROFILE%\.config\herd\config\valet\config.json)
        (
            LocalProvider::Herd,
            home.join(".config/herd/config/valet/config.json"),
            home.join(".config/herd/config/valet/Certificates"),
        ),
        // 3. Laravel Valet / Valet Linux (~/.config/valet)
        (
            LocalProvider::Valet,
            home.join(".config/valet/config.json"),
            home.join(".config/valet/Certificates"),
        ),
        // 4. Legacy Valet (~/.valet)
        (
            LocalProvider::Valet,
            home.join(".valet/config.json"),
            home.join(".valet/Certificates"),
        ),
    ]
}

/// Detects an explicit project-local `herd.yml` in `cwd`.
#[must_use]
pub fn detect_herd_project_marker(cwd: &Path) -> Option<LocalSite> {
    let home = dirs::home_dir()?;
    let herd_locs = herd_valet_locations(&home);
    let (tld, certs_dir) = herd_locs
        .iter()
        .find(|(p, cfg, _)| *p == LocalProvider::Herd && cfg.is_file())
        .map(|(_, cfg, certs)| (read_valet_tld(cfg), certs.clone()))
        .unwrap_or_else(|| {
            (
                "test".to_owned(),
                home.join("Library/Application Support/Herd/config/valet/Certificates"),
            )
        });
    detect_herd_project_marker_in(cwd, &tld, &certs_dir)
}

/// Testable variant of [`detect_herd_project_marker`].
#[must_use]
pub fn detect_herd_project_marker_in(
    cwd: &Path,
    default_tld: &str,
    certs_dir: &Path,
) -> Option<LocalSite> {
    let raw = read_config_bounded(&cwd.join("herd.yml"))?;
    let yaml = serde_saphyr::from_str::<HerdProjectYaml>(&raw).ok()?;
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());

    let raw_name = yaml
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            cwd_canon
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
        })?;

    let domain = qualify_domain(&raw_name, default_tld)?;
    let extra_domains: Vec<String> = yaml
        .aliases
        .iter()
        .filter_map(|a| qualify_domain(a, default_tld))
        .filter(|a| a != &domain)
        .collect();
    let tls = yaml.secured.unwrap_or(false) || has_cert_in_dir(certs_dir, &domain);
    let (url, port) = build_site_url(&domain, tls, 80, 443);

    Some(LocalSite {
        provider: LocalProvider::Herd,
        site_name: site_name_from_domain(&domain),
        domain,
        extra_domains,
        url,
        tls,
        port,
        path: cwd_canon,
        paused: false,
        explicit: true,
        detail: None,
    })
}

/// Detects whether `cwd` is served by Laravel Herd or Laravel Valet.
#[must_use]
pub fn detect_herd_or_valet(cwd: &Path) -> Option<LocalSite> {
    let home = dirs::home_dir()?;
    for (provider, config_path, certs_dir) in herd_valet_locations(&home) {
        if let Some(site) = detect_site_from_config(provider, cwd, &config_path, &certs_dir) {
            return Some(site);
        }
    }
    None
}

/// Reads the configured TLD from a Herd/Valet `config.json` (defaults to `"test"`).
#[must_use]
pub fn read_valet_tld(config_path: &Path) -> String {
    read_valet_config(config_path)
        .map(|(tld, _)| tld)
        .unwrap_or_else(|| "test".to_owned())
}

/// Reads `(tld, parked_paths)` from a Herd/Valet `config.json` using bounded I/O.
#[must_use]
pub fn read_valet_config(config_path: &Path) -> Option<(String, Vec<PathBuf>)> {
    let raw = read_config_bounded(config_path)?;
    let json: Value = serde_json::from_str(&raw).ok()?;
    let tld = json
        .get("tld")
        .or_else(|| json.get("domain"))
        .and_then(Value::as_str)
        .unwrap_or("test")
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let tld = if tld.is_empty() {
        "test".to_owned()
    } else {
        tld
    };
    let paths = json
        .get("paths")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some((tld, paths))
}

/// Checks whether `cwd` resides under a parked path or linked site for a Herd/Valet config.
#[must_use]
pub fn detect_from_config(
    cwd: &Path,
    config_path: &Path,
    certs_dir: &Path,
) -> Option<DetectedHerdSite> {
    let site = detect_site_from_config(LocalProvider::Herd, cwd, config_path, certs_dir)?;
    Some(DetectedHerdSite {
        provider: site.provider,
        site_name: site.site_name,
        domain: site.domain,
        url: site.url,
        tls: site.tls,
        path: site.path,
    })
}

/// Provider-aware version of [`detect_from_config`] returning a unified [`LocalSite`].
#[must_use]
pub fn detect_site_from_config(
    provider: LocalProvider,
    cwd: &Path,
    config_path: &Path,
    certs_dir: &Path,
) -> Option<LocalSite> {
    let (tld, parked_paths) = read_valet_config(config_path)?;
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());

    // 1. Check symlinked sites under sibling `Sites/` directory first (explicit links).
    if let Some(sites_dir) = config_path.parent().map(|p| p.join("Sites"))
        && let Ok(entries) = fs::read_dir(&sites_dir)
    {
        for entry in entries.flatten() {
            let link_path = entry.path();
            if fs::canonicalize(&link_path).is_ok() {
                let target = crate::clean_canonical(link_path);
                if target == cwd_canon {
                    let site_name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    return Some(build_local_site(
                        provider, &site_name, &tld, certs_dir, cwd_canon, true,
                    ));
                }
            }
        }
    }

    // 2. Check parked directories (symlink-safe direct child).
    for parked in parked_paths {
        if let Some((site_name, path)) = match_parked_cwd(&cwd_canon, &parked) {
            return Some(build_local_site(
                provider, &site_name, &tld, certs_dir, path, false,
            ));
        }
    }

    None
}

/// Lists all discovered parked/linked Herd & Valet sites as unified [`LocalSite`] entries.
#[must_use]
pub fn list_all_herd_valet_sites() -> Vec<LocalSite> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (provider, cfg, certs) in herd_valet_locations(&home) {
        out.extend(list_sites_from_config(provider, &cfg, &certs));
    }
    out
}

/// Testable helper listing all linked & parked sites for a single Herd or Valet config.
#[must_use]
pub fn list_sites_from_config(
    provider: LocalProvider,
    config_path: &Path,
    certs_dir: &Path,
) -> Vec<LocalSite> {
    let Some((tld, parked_paths)) = read_valet_config(config_path) else {
        return Vec::new();
    };
    let mut out = Vec::new();

    if let Some(sites_dir) = config_path.parent().map(|p| p.join("Sites"))
        && let Ok(entries) = fs::read_dir(&sites_dir)
    {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with('.') {
                continue;
            }
            let target = crate::clean_canonical(entry.path());
            out.push(build_local_site(
                provider, &name, &tld, certs_dir, target, true,
            ));
        }
    }

    for parked in parked_paths {
        for (name, target) in scan_parked_subdirs(&parked) {
            out.push(build_local_site(
                provider, &name, &tld, certs_dir, target, false,
            ));
        }
    }

    out
}

/// Checks whether `host` has a TLS certificate in a specific Herd/Valet `Certificates` directory.
#[must_use]
pub fn has_local_tls_cert_in(certs_dir: &Path, host: &str) -> bool {
    has_cert_in_dir(certs_dir, host)
}

/// Checks whether `host` has a local Herd or Valet TLS certificate configured on this machine.
#[must_use]
pub fn has_local_tls_cert(host: &str) -> bool {
    let Some(home) = dirs::home_dir() else {
        return false;
    };
    herd_valet_locations(&home)
        .into_iter()
        .any(|(_, _, dir)| has_local_tls_cert_in(&dir, host))
}

fn build_local_site(
    provider: LocalProvider,
    site_name: &str,
    tld: &str,
    certs_dir: &Path,
    path: PathBuf,
    explicit: bool,
) -> LocalSite {
    let domain = format!("{site_name}.{tld}");
    let tls = has_local_tls_cert_in(certs_dir, &domain);
    let (url, port) = build_site_url(&domain, tls, 80, 443);
    LocalSite {
        provider,
        site_name: site_name.to_owned(),
        domain,
        extra_domains: Vec::new(),
        url,
        tls,
        port,
        path,
        paused: false,
        explicit,
        detail: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn herd_yml_and_valet_split_work_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let certs = tmp.path().join("Certificates");
        let app = tmp.path().join("storefront");
        fs::create_dir_all(&certs).unwrap();
        fs::create_dir_all(&app).unwrap();
        fs::write(
            app.join("herd.yml"),
            "name: my-store\nsecured: true\naliases:\n  - shop.test\n",
        )
        .unwrap();

        let marker = detect_herd_project_marker_in(&app, "test", &certs).unwrap();
        assert_eq!(marker.provider, LocalProvider::Herd);
        assert_eq!(marker.domain, "my-store.test");
        assert_eq!(marker.url, "https://my-store.test");
        assert_eq!(marker.extra_domains, vec!["shop.test"]);
        assert!(marker.explicit);

        // Valet parked config tags provider as Valet
        let valet_root = tmp.path().join("valet");
        let parked = tmp.path().join("Sites");
        let blog = parked.join("blog");
        fs::create_dir_all(&valet_root).unwrap();
        fs::create_dir_all(&blog).unwrap();
        let valet_cfg = valet_root.join("config.json");
        fs::write(
            &valet_cfg,
            serde_json::json!({ "tld": "test", "paths": [parked.display().to_string()] })
                .to_string(),
        )
        .unwrap();

        let valet_hit =
            detect_site_from_config(LocalProvider::Valet, &blog, &valet_cfg, &certs).unwrap();
        assert_eq!(valet_hit.provider, LocalProvider::Valet);
        assert_eq!(valet_hit.domain, "blog.test");
        assert!(!valet_hit.explicit);

        let listed = list_sites_from_config(LocalProvider::Valet, &valet_cfg, &certs);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].provider, LocalProvider::Valet);
    }

    #[test]
    fn herd_degrades_on_malformed_config_and_rejects_traversal() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("config.json");
        let certs = tmp.path().join("Certificates");
        fs::create_dir_all(&certs).unwrap();
        fs::write(&cfg, "{not json").unwrap();
        assert!(read_valet_config(&cfg).is_none());
        assert!(list_sites_from_config(LocalProvider::Herd, &cfg, &certs).is_empty());
        assert!(!has_local_tls_cert_in(&certs, "../escape.test"));
    }
}
