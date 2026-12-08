//! Laravel Herd & Valet `.test` local site and TLS certificate detection.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A detected Laravel Herd or Valet site corresponding to a project directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedHerdSite {
    pub site_name: String,
    pub domain: String,
    pub url: String,
    pub tls: bool,
    pub path: PathBuf,
}

fn herd_valet_locations(home: &Path) -> Vec<(PathBuf, PathBuf)> {
    vec![
        // 1. Laravel Herd (macOS)
        (
            home.join("Library/Application Support/Herd/config/valet/config.json"),
            home.join("Library/Application Support/Herd/config/valet/Certificates"),
        ),
        // 2. Laravel Herd (Windows: %USERPROFILE%\.config\herd\config\valet\config.json)
        (
            home.join(".config/herd/config/valet/config.json"),
            home.join(".config/herd/config/valet/Certificates"),
        ),
        // 3. Laravel Valet / Valet Linux (~/.config/valet)
        (
            home.join(".config/valet/config.json"),
            home.join(".config/valet/Certificates"),
        ),
        // 4. Legacy Valet (~/.valet)
        (
            home.join(".valet/config.json"),
            home.join(".valet/Certificates"),
        ),
    ]
}

/// Detects whether `cwd` is served by Laravel Herd or Laravel Valet.
#[must_use]
pub fn detect_herd_or_valet(cwd: &Path) -> Option<DetectedHerdSite> {
    let home = dirs::home_dir()?;
    for (config_path, certs_dir) in herd_valet_locations(&home) {
        if let Some(site) = detect_from_config(cwd, &config_path, &certs_dir) {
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

/// Reads `(tld, parked_paths)` from a Herd/Valet `config.json`.
#[must_use]
pub fn read_valet_config(config_path: &Path) -> Option<(String, Vec<PathBuf>)> {
    let raw = fs::read_to_string(config_path).ok()?;
    let json: Value = serde_json::from_str(&raw).ok()?;
    let tld = json
        .get("tld")
        .or_else(|| json.get("domain"))
        .and_then(Value::as_str)
        .unwrap_or("test")
        .trim_start_matches('.')
        .to_owned();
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
    let (tld, parked_paths) = read_valet_config(config_path)?;
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());

    // Check symlinked sites under sibling `Sites/` directory first.
    if let Some(sites_dir) = config_path.parent().map(|p| p.join("Sites"))
        && let Ok(entries) = fs::read_dir(&sites_dir)
    {
        for entry in entries.flatten() {
            let link_path = entry.path();
            if fs::canonicalize(&link_path).is_ok() {
                let target = crate::clean_canonical(link_path);
                if target == cwd_canon {
                    let site_name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    return Some(build_site(&site_name, &tld, certs_dir, cwd_canon));
                }
            }
        }
    }

    // Check parked directories (direct child of any parked path).
    for parked in parked_paths {
        let parked_canon = crate::clean_canonical(parked);
        if cwd_canon.parent() == Some(parked_canon.as_path())
            && let Some(dir_name) = cwd_canon.file_name().and_then(|n| n.to_str())
        {
            let site_name = dir_name.to_ascii_lowercase();
            return Some(build_site(&site_name, &tld, certs_dir, cwd_canon));
        }
    }

    None
}

/// Lists all discovered parked/linked Herd & Valet sites for Desktop Quick Share.
#[must_use]
pub fn list_all_herd_sites() -> Vec<DetectedHerdSite> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let configs = herd_valet_locations(&home);

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (cfg, certs) in configs {
        let Some((tld, parked_paths)) = read_valet_config(&cfg) else {
            continue;
        };
        if let Some(sites_dir) = cfg.parent().map(|p| p.join("Sites"))
            && let Ok(entries) = fs::read_dir(&sites_dir)
        {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if seen.insert(name.clone()) {
                    let target = crate::clean_canonical(entry.path());
                    out.push(build_site(&name, &tld, &certs, target));
                }
            }
        }
        for parked in parked_paths {
            if let Ok(entries) = fs::read_dir(&parked) {
                for entry in entries.flatten() {
                    if entry.path().is_dir() {
                        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                        if !name.starts_with('.') && seen.insert(name.clone()) {
                            let target = crate::clean_canonical(entry.path());
                            out.push(build_site(&name, &tld, &certs, target));
                        }
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.site_name.cmp(&b.site_name));
    out
}

/// Checks whether `host` has a TLS certificate in a specific Herd/Valet `Certificates` directory.
#[must_use]
pub fn has_local_tls_cert_in(certs_dir: &Path, host: &str) -> bool {
    let clean = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if clean.is_empty() || clean.contains('/') || clean.contains('\\') {
        return false;
    }
    certs_dir.join(format!("{clean}.crt")).is_file()
        || certs_dir.join(format!("{clean}.pem")).is_file()
}

/// Checks whether `host` has a local Herd or Valet TLS certificate configured on this machine.
#[must_use]
pub fn has_local_tls_cert(host: &str) -> bool {
    let Some(home) = dirs::home_dir() else {
        return false;
    };
    herd_valet_locations(&home)
        .into_iter()
        .any(|(_, dir)| has_local_tls_cert_in(&dir, host))
}

fn build_site(site_name: &str, tld: &str, certs_dir: &Path, path: PathBuf) -> DetectedHerdSite {
    let domain = format!("{site_name}.{tld}");
    let tls = has_local_tls_cert_in(certs_dir, &domain);
    let scheme = if tls { "https" } else { "http" };
    DetectedHerdSite {
        site_name: site_name.to_owned(),
        url: format!("{scheme}://{domain}"),
        domain,
        tls,
        path,
    }
}
