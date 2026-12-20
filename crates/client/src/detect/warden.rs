//! Warden (`docs.warden.dev`) local Traefik/Docker development environment detector.
//!
//! Verified against official Warden documentation:
//! - Project `.env`: `WARDEN_ENV_NAME`, `TRAEFIK_DOMAIN`, optional `TRAEFIK_SUBDOMAIN`,
//!   optional `WARDEN_ENV_TYPE`
//! - Certs: `~/.warden/ssl/certs/<domain>.crt.pem`

use std::path::{Path, PathBuf};

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, has_cert_in_dir, parse_dotenv_map, qualify_domain,
    site_name_from_domain,
};

fn default_warden_certs_dir() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join(".warden/ssl/certs"))
}

/// Detects a Warden project from `cwd/.env`.
#[must_use]
pub fn detect_warden_project_marker(cwd: &Path) -> Option<LocalSite> {
    let env = parse_dotenv_map(&cwd.join(".env"));
    let env_name = env
        .get("WARDEN_ENV_NAME")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let traefik_domain = env
        .get("TRAEFIK_DOMAIN")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;

    let base_domain = qualify_domain(traefik_domain, "test")?;
    let primary = if let Some(sub) = env
        .get("TRAEFIK_SUBDOMAIN")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        format!("{}.{base_domain}", sub.to_ascii_lowercase())
    } else {
        base_domain.clone()
    };

    let mut extra_domains = Vec::new();
    if primary != base_domain {
        extra_domains.push(base_domain);
    }

    let (url, port) = build_site_url(&primary, true, 80, 443);
    let detail = env
        .get("WARDEN_ENV_TYPE")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    Some(LocalSite {
        provider: LocalProvider::Warden,
        site_name: if env_name.is_empty() {
            site_name_from_domain(&primary)
        } else {
            env_name.to_ascii_lowercase()
        },
        domain: primary,
        extra_domains,
        url,
        tls: true,
        port,
        path: crate::clean_canonical(cwd.to_path_buf()),
        paused: false,
        explicit: true,
        detail,
    })
}

/// Checks whether `host` has a Warden TLS certificate under `~/.warden/ssl/certs/`.
#[must_use]
pub fn has_warden_tls_cert(host: &str) -> bool {
    let Some(dir) = default_warden_certs_dir() else {
        return false;
    };
    has_cert_in_dir(&dir, host)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn warden_detects_env_traefik_domain_and_subdomain() {
        let tmp = tempfile::tempdir().unwrap();
        let certs = tmp.path().join("certs");
        fs::create_dir_all(&certs).unwrap();
        fs::write(certs.join("myshop.test.crt.pem"), "cert").unwrap();

        fs::write(
            tmp.path().join(".env"),
            "WARDEN_ENV_NAME=myshop\nWARDEN_ENV_TYPE=magento2\nTRAEFIK_DOMAIN=myshop.test\nTRAEFIK_SUBDOMAIN=app\n",
        )
        .unwrap();

        let hit = detect_warden_project_marker(tmp.path()).unwrap();
        assert_eq!(hit.provider, LocalProvider::Warden);
        assert_eq!(hit.domain, "app.myshop.test");
        assert_eq!(hit.url, "https://app.myshop.test");
        assert_eq!(hit.extra_domains, vec!["myshop.test"]);
        assert_eq!(hit.detail.as_deref(), Some("magento2"));

        assert!(has_cert_in_dir(&certs, "myshop.test"));
        assert!(!has_cert_in_dir(&certs, "../escape"));
    }
}
