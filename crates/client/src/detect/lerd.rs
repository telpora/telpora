//! Lerd (`github.com/lerd-env/lerd`) local PHP/container development environment detector.
//!
//! Verified against live Lerd on-disk configuration (`~/.config/lerd/config.yaml`,
//! `~/.local/share/lerd/sites.yaml`, `~/.local/share/lerd/certs/sites/`) and official
//! `lerd.sh` documentation (`.lerd.yaml`, `.lerd.local.yaml`, git worktrees, DNS modes).

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::detect::site::{
    LocalProvider, LocalSite, build_site_url, has_cert_in_dir, match_parked_cwd,
    path_matches_project, qualify_domain, read_config_bounded, sanitize_host_for_cert,
    scan_parked_subdirs, site_name_from_domain,
};

#[derive(Debug, Default, Deserialize)]
struct LerdGlobalConfig {
    #[serde(default)]
    nginx: LerdNginxConfig,
    #[serde(default)]
    dns: LerdDnsConfig,
    #[serde(default)]
    parked_directories: Vec<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct LerdNginxConfig {
    #[serde(default = "default_http_port")]
    http_port: u16,
    #[serde(default = "default_https_port")]
    https_port: u16,
}

impl Default for LerdNginxConfig {
    fn default() -> Self {
        Self {
            http_port: 80,
            https_port: 443,
        }
    }
}

#[derive(Debug, Deserialize)]
struct LerdDnsConfig {
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    tld: Option<String>,
}

impl Default for LerdDnsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            tld: None,
        }
    }
}

impl LerdGlobalConfig {
    fn effective_tld(&self) -> String {
        if let Some(ref tld) = self.dns.tld {
            let clean = tld.trim().trim_start_matches('.');
            if !clean.is_empty() {
                return clean.to_ascii_lowercase();
            }
        }
        if self.dns.enabled {
            "test".to_owned()
        } else {
            "localhost".to_owned()
        }
    }
}

const fn default_http_port() -> u16 {
    80
}

const fn default_https_port() -> u16 {
    443
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Default, Deserialize)]
struct LerdSitesFile {
    #[serde(default)]
    sites: Vec<LerdSiteEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct LerdSiteEntry {
    #[serde(default)]
    name: String,
    #[serde(default)]
    domains: Vec<String>,
    #[serde(default)]
    path: PathBuf,
    #[serde(default)]
    secured: bool,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    ignored: bool,
    #[serde(default)]
    framework: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct LerdProjectYaml {
    #[serde(default)]
    domains: Option<Vec<String>>,
    #[serde(default)]
    secured: Option<bool>,
    #[serde(default)]
    paused: Option<bool>,
    #[serde(default)]
    ignored: Option<bool>,
    #[serde(default)]
    framework: Option<String>,
}

fn default_lerd_paths() -> Option<(PathBuf, PathBuf, PathBuf)> {
    let home = dirs::home_dir()?;
    let config_root = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let data_root = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));

    Some((
        config_root.join("lerd/config.yaml"),
        data_root.join("lerd/sites.yaml"),
        data_root.join("lerd/certs/sites"),
    ))
}

fn load_global_config(config_path: &Path) -> LerdGlobalConfig {
    read_config_bounded(config_path)
        .and_then(|raw| serde_saphyr::from_str::<LerdGlobalConfig>(&raw).ok())
        .unwrap_or_default()
}

fn load_sites_file(sites_path: &Path) -> Vec<LerdSiteEntry> {
    read_config_bounded(sites_path)
        .and_then(|raw| serde_saphyr::from_str::<LerdSitesFile>(&raw).ok())
        .map(|f| f.sites)
        .unwrap_or_default()
}

fn load_project_yaml(cwd: &Path) -> Option<LerdProjectYaml> {
    let base_path = cwd.join(".lerd.yaml");
    let local_path = cwd.join(".lerd.local.yaml");
    let base = read_config_bounded(&base_path)
        .and_then(|raw| serde_saphyr::from_str::<LerdProjectYaml>(&raw).ok());
    let local = read_config_bounded(&local_path)
        .and_then(|raw| serde_saphyr::from_str::<LerdProjectYaml>(&raw).ok());

    match (base, local) {
        (None, None) => None,
        (Some(b), None) => Some(b),
        (None, Some(l)) => Some(l),
        (Some(b), Some(l)) => Some(LerdProjectYaml {
            domains: l.domains.or(b.domains),
            secured: l.secured.or(b.secured),
            paused: l.paused.or(b.paused),
            ignored: l.ignored.or(b.ignored),
            framework: l.framework.or(b.framework),
        }),
    }
}

/// Detects an explicit project-local `.lerd.yaml` / `.lerd.local.yaml` in `cwd`.
#[must_use]
pub fn detect_lerd_project_marker(cwd: &Path) -> Option<LocalSite> {
    let (cfg_path, sites_path, certs_dir) = default_lerd_paths()?;
    detect_lerd_project_marker_in(cwd, &cfg_path, &sites_path, &certs_dir)
}

/// Testable variant of [`detect_lerd_project_marker`] with explicit config/sites/certs paths.
#[must_use]
pub fn detect_lerd_project_marker_in(
    cwd: &Path,
    config_path: &Path,
    sites_path: &Path,
    certs_dir: &Path,
) -> Option<LocalSite> {
    let proj = load_project_yaml(cwd)?;
    if proj.ignored.unwrap_or(false) {
        return None;
    }

    let cfg = load_global_config(config_path);
    let tld = cfg.effective_tld();
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());

    // Merge with matching sites.yaml entry if present so secured/paused/domains stay accurate.
    let registered = load_sites_file(sites_path).into_iter().find(|s| {
        !s.ignored && !s.path.as_os_str().is_empty() && path_matches_project(&cwd_canon, &s.path)
    });

    let mut domains: Vec<String> = proj
        .domains
        .unwrap_or_default()
        .into_iter()
        .filter_map(|d| qualify_domain(&d, &tld))
        .collect();

    if domains.is_empty()
        && let Some(ref reg) = registered
    {
        domains = reg
            .domains
            .iter()
            .filter_map(|d| qualify_domain(d, &tld))
            .collect();
    }

    if domains.is_empty() {
        let dir_name = cwd_canon.file_name()?.to_str()?;
        domains.push(qualify_domain(dir_name, &tld)?);
    }

    let primary = domains.remove(0);
    let tls = proj
        .secured
        .or_else(|| registered.as_ref().map(|r| r.secured))
        .unwrap_or(false)
        || has_cert_in_dir(certs_dir, &primary);
    let paused = proj
        .paused
        .or_else(|| registered.as_ref().map(|r| r.paused))
        .unwrap_or(false);
    let framework = proj
        .framework
        .or_else(|| registered.as_ref().and_then(|r| r.framework.clone()));
    let site_name = registered
        .as_ref()
        .map(|r| r.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| site_name_from_domain(&primary));
    let (url, port) = build_site_url(&primary, tls, cfg.nginx.http_port, cfg.nginx.https_port);

    Some(LocalSite {
        provider: LocalProvider::Lerd,
        site_name,
        domain: primary,
        extra_domains: domains,
        url,
        tls,
        port,
        path: cwd_canon,
        paused,
        explicit: true,
        detail: framework,
    })
}

/// Detects whether `cwd` is served by Lerd (project marker, `sites.yaml`, git worktree, or parked dir).
#[must_use]
pub fn detect_lerd(cwd: &Path) -> Option<LocalSite> {
    let (cfg_path, sites_path, certs_dir) = default_lerd_paths()?;
    detect_lerd_in(cwd, &cfg_path, &sites_path, &certs_dir)
}

/// Testable variant of [`detect_lerd`] with explicit config/sites/certs paths.
#[must_use]
pub fn detect_lerd_in(
    cwd: &Path,
    config_path: &Path,
    sites_path: &Path,
    certs_dir: &Path,
) -> Option<LocalSite> {
    if let Some(site) = detect_lerd_project_marker_in(cwd, config_path, sites_path, certs_dir) {
        return Some(site);
    }

    let cfg = load_global_config(config_path);
    let tld = cfg.effective_tld();
    let cwd_canon = crate::clean_canonical(cwd.to_path_buf());
    let entries = load_sites_file(sites_path);

    // 1. Direct match in sites.yaml
    for entry in &entries {
        if entry.ignored || entry.path.as_os_str().is_empty() {
            continue;
        }
        if path_matches_project(&cwd_canon, &entry.path)
            && let Some(site) = entry_to_local_site(entry, &cfg, &tld, certs_dir)
        {
            return Some(site);
        }
    }

    // 2. Git worktree resolution: `<branch>.<parent_domain>`
    if let Some((parent_repo, branch_slug)) = resolve_git_worktree(&cwd_canon) {
        for entry in &entries {
            if entry.ignored || entry.path.as_os_str().is_empty() {
                continue;
            }
            if path_matches_project(&parent_repo, &entry.path)
                && let Some(parent_site) = entry_to_local_site(entry, &cfg, &tld, certs_dir)
            {
                let wt_domain = format!("{branch_slug}.{}", parent_site.domain);
                let tls = parent_site.tls || has_cert_in_dir(certs_dir, &wt_domain);
                let (url, port) =
                    build_site_url(&wt_domain, tls, cfg.nginx.http_port, cfg.nginx.https_port);
                return Some(LocalSite {
                    provider: LocalProvider::Lerd,
                    site_name: format!("{branch_slug}.{}", parent_site.site_name),
                    domain: wt_domain,
                    extra_domains: Vec::new(),
                    url,
                    tls,
                    port,
                    path: cwd_canon,
                    paused: parent_site.paused,
                    explicit: true,
                    detail: parent_site
                        .detail
                        .map(|f| format!("{f} worktree"))
                        .or_else(|| Some("worktree".to_owned())),
                });
            }
        }
    }

    // 3. Parked directories in config.yaml
    for parked in &cfg.parked_directories {
        if let Some((dir_name, path)) = match_parked_cwd(&cwd_canon, parked) {
            let domain = qualify_domain(&dir_name, &tld)?;
            let tls = has_cert_in_dir(certs_dir, &domain);
            let (url, port) =
                build_site_url(&domain, tls, cfg.nginx.http_port, cfg.nginx.https_port);
            return Some(LocalSite {
                provider: LocalProvider::Lerd,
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

/// Lists all Lerd sites (explicit `sites.yaml` + parked directories).
/// `ignored: true` sites are skipped; `paused: true` sites are kept with `paused = true`.
#[must_use]
pub fn list_lerd_sites() -> Vec<LocalSite> {
    let Some((cfg_path, sites_path, certs_dir)) = default_lerd_paths() else {
        return Vec::new();
    };
    list_lerd_sites_in(&cfg_path, &sites_path, &certs_dir)
}

/// Testable variant of [`list_lerd_sites`] with explicit config/sites/certs paths.
#[must_use]
pub fn list_lerd_sites_in(
    config_path: &Path,
    sites_path: &Path,
    certs_dir: &Path,
) -> Vec<LocalSite> {
    let cfg = load_global_config(config_path);
    let tld = cfg.effective_tld();
    let mut out = Vec::new();
    let mut ignored_paths = Vec::new();

    for entry in &load_sites_file(sites_path) {
        if entry.ignored {
            if !entry.path.as_os_str().is_empty() {
                ignored_paths.push(crate::clean_canonical(entry.path.clone()));
            }
            continue;
        }
        if let Some(site) = entry_to_local_site(entry, &cfg, &tld, certs_dir) {
            out.push(site);
        }
    }

    for parked in &cfg.parked_directories {
        for (dir_name, path) in scan_parked_subdirs(parked) {
            if ignored_paths.iter().any(|ip| ip == &path) {
                continue;
            }
            if let Some(domain) = qualify_domain(&dir_name, &tld) {
                let tls = has_cert_in_dir(certs_dir, &domain);
                let (url, port) =
                    build_site_url(&domain, tls, cfg.nginx.http_port, cfg.nginx.https_port);
                out.push(LocalSite {
                    provider: LocalProvider::Lerd,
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

/// Checks whether `host` has a Lerd TLS cert or is marked `secured: true` in `sites.yaml`.
#[must_use]
pub fn has_lerd_tls_cert(host: &str) -> bool {
    let Some((_, sites_path, certs_dir)) = default_lerd_paths() else {
        return false;
    };
    has_lerd_tls_cert_in(host, &sites_path, &certs_dir)
}

/// Testable variant of [`has_lerd_tls_cert`].
#[must_use]
pub fn has_lerd_tls_cert_in(host: &str, sites_path: &Path, certs_dir: &Path) -> bool {
    let Some(clean) = sanitize_host_for_cert(host) else {
        return false;
    };
    if has_cert_in_dir(certs_dir, &clean) {
        return true;
    }
    load_sites_file(sites_path).into_iter().any(|s| {
        !s.ignored
            && s.secured
            && s.domains
                .iter()
                .any(|d| d.trim().trim_end_matches('.').eq_ignore_ascii_case(&clean))
    })
}

fn entry_to_local_site(
    entry: &LerdSiteEntry,
    cfg: &LerdGlobalConfig,
    tld: &str,
    certs_dir: &Path,
) -> Option<LocalSite> {
    let mut domains: Vec<String> = entry
        .domains
        .iter()
        .filter_map(|d| qualify_domain(d, tld))
        .collect();
    if domains.is_empty() && !entry.name.trim().is_empty() {
        domains.push(qualify_domain(&entry.name, tld)?);
    }
    if domains.is_empty() {
        return None;
    }
    let primary = domains.remove(0);
    let tls = entry.secured || has_cert_in_dir(certs_dir, &primary);
    let (url, port) = build_site_url(&primary, tls, cfg.nginx.http_port, cfg.nginx.https_port);
    let site_name = if entry.name.trim().is_empty() {
        site_name_from_domain(&primary)
    } else {
        entry.name.trim().to_ascii_lowercase()
    };
    Some(LocalSite {
        provider: LocalProvider::Lerd,
        site_name,
        domain: primary,
        extra_domains: domains,
        url,
        tls,
        port,
        path: crate::clean_canonical(entry.path.clone()),
        paused: entry.paused,
        explicit: true,
        detail: entry.framework.clone().filter(|f| !f.trim().is_empty()),
    })
}

/// If `cwd` is a git worktree (`.git` is a regular file with `gitdir: .../.git/worktrees/<name>`),
/// returns `(parent_repo_canonical, dns_safe_branch_slug)`.
fn resolve_git_worktree(cwd_canon: &Path) -> Option<(PathBuf, String)> {
    let dot_git = cwd_canon.join(".git");
    if !dot_git.is_file() {
        return None;
    }
    let raw = read_config_bounded(&dot_git)?;
    let gitdir_str = raw
        .lines()
        .find_map(|l| l.trim().strip_prefix("gitdir:"))?
        .trim();
    let gitdir_raw = PathBuf::from(gitdir_str);
    let gitdir = if gitdir_raw.is_absolute() {
        gitdir_raw
    } else {
        cwd_canon.join(gitdir_raw)
    };
    let gitdir_canon = crate::clean_canonical(fs::canonicalize(&gitdir).ok()?);

    // Expect `<parent>/.git/worktrees/<wt_name>`
    let worktrees_dir = gitdir_canon.parent()?;
    if worktrees_dir.file_name().and_then(|n| n.to_str()) != Some("worktrees") {
        return None;
    }
    let parent_dot_git = worktrees_dir.parent()?;
    let parent_repo = crate::clean_canonical(parent_dot_git.parent()?.to_path_buf());

    // Read branch name from `<gitdir>/HEAD` (`ref: refs/heads/<branch>`), fallback to worktree dir name.
    let branch_raw = read_config_bounded(&gitdir_canon.join("HEAD"))
        .and_then(|head| {
            head.lines()
                .next()
                .and_then(|l| l.trim().strip_prefix("ref: refs/heads/"))
                .map(str::to_owned)
        })
        .or_else(|| {
            gitdir_canon
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
        })?;

    let slug: String = branch_raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned();
    if slug.is_empty() {
        return None;
    }
    Some((parent_repo, slug))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lerd_detects_sites_yaml_paused_ignored_and_certs() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("config.yaml");
        let sites = tmp.path().join("sites.yaml");
        let certs = tmp.path().join("certs/sites");
        let kitchen = tmp.path().join("Explore/kitchen");
        let sleeping = tmp.path().join("Explore/sleeping");
        let hidden = tmp.path().join("Explore/hidden");
        fs::create_dir_all(&certs).unwrap();
        fs::create_dir_all(&kitchen).unwrap();
        fs::create_dir_all(&sleeping).unwrap();
        fs::create_dir_all(&hidden).unwrap();
        fs::write(certs.join("kitchen.test.crt"), "dummy-cert").unwrap();

        fs::write(
            &cfg,
            format!(
                "nginx:\n  http_port: 80\n  https_port: 443\ndns:\n  enabled: true\n  tld: test\nparked_directories:\n  - {}\n",
                tmp.path().join("Explore").display()
            ),
        )
        .unwrap();
        fs::write(
            &sites,
            format!(
                r#"sites:
  - name: kitchen
    domains:
      - kitchen.test
      - api.kitchen.test
    path: {}
    secured: true
    framework: laravel
  - name: sleeping
    domains:
      - sleeping.test
    path: {}
    secured: false
    paused: true
  - name: hidden
    domains:
      - hidden.test
    path: {}
    ignored: true
"#,
                kitchen.display(),
                sleeping.display(),
                hidden.display()
            ),
        )
        .unwrap();

        // CWD detection for active secured site
        let hit = detect_lerd_in(&kitchen, &cfg, &sites, &certs).unwrap();
        assert_eq!(hit.provider, LocalProvider::Lerd);
        assert_eq!(hit.url, "https://kitchen.test");
        assert!(hit.tls);
        assert!(!hit.paused);
        assert_eq!(hit.extra_domains, vec!["api.kitchen.test"]);
        assert_eq!(hit.detail.as_deref(), Some("laravel"));

        // Global listing: keeps paused with paused=true, skips ignored
        let all = list_lerd_sites_in(&cfg, &sites, &certs);
        assert!(all.iter().any(|s| s.domain == "kitchen.test" && !s.paused));
        assert!(all.iter().any(|s| s.domain == "sleeping.test" && s.paused));
        assert!(!all.iter().any(|s| s.domain == "hidden.test"));

        // TLS cert lookup & path-traversal rejection
        assert!(has_lerd_tls_cert_in("kitchen.test", &sites, &certs));
        assert!(has_lerd_tls_cert_in("API.KITCHEN.TEST.", &sites, &certs));
        assert!(!has_lerd_tls_cert_in("sleeping.test", &sites, &certs));
        assert!(!has_lerd_tls_cert_in("../kitchen.test", &sites, &certs));
    }

    #[test]
    fn lerd_project_marker_merges_local_override_and_dns_disabled_localhost() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("config.yaml");
        let sites = tmp.path().join("sites.yaml");
        let certs = tmp.path().join("certs/sites");
        let app = tmp.path().join("billing");
        fs::create_dir_all(&app).unwrap();

        fs::write(
            &cfg,
            "dns:\n  enabled: false\nnginx:\n  http_port: 8080\n  https_port: 8443\n",
        )
        .unwrap();
        fs::write(
            app.join(".lerd.yaml"),
            "domains:\n  - billing\nsecured: false\nframework: symfony\n",
        )
        .unwrap();
        fs::write(app.join(".lerd.local.yaml"), "secured: true\n").unwrap();

        let hit = detect_lerd_in(&app, &cfg, &sites, &certs).unwrap();
        assert_eq!(hit.domain, "billing.localhost");
        assert!(hit.tls);
        assert_eq!(hit.port, 8443);
        assert_eq!(hit.url, "https://billing.localhost:8443");
        assert_eq!(hit.detail.as_deref(), Some("symfony"));
    }

    #[test]
    fn lerd_resolves_git_worktree_subdomain() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("config.yaml");
        let sites = tmp.path().join("sites.yaml");
        let certs = tmp.path().join("certs/sites");
        let main_repo = tmp.path().join("shop");
        let wt_gitdir = main_repo.join(".git/worktrees/feat-checkout");
        let wt_dir = tmp.path().join("shop-wt");
        fs::create_dir_all(&wt_gitdir).unwrap();
        fs::create_dir_all(&wt_dir).unwrap();
        fs::write(wt_gitdir.join("HEAD"), "ref: refs/heads/feat/checkout\n").unwrap();
        fs::write(
            wt_dir.join(".git"),
            format!("gitdir: {}\n", wt_gitdir.display()),
        )
        .unwrap();
        fs::write(
            &sites,
            format!(
                "sites:\n  - name: shop\n    domains: [shop.test]\n    path: {}\n    secured: true\n",
                main_repo.display()
            ),
        )
        .unwrap();

        let hit = detect_lerd_in(&wt_dir, &cfg, &sites, &certs).unwrap();
        assert_eq!(hit.domain, "feat-checkout.shop.test");
        assert_eq!(hit.url, "https://feat-checkout.shop.test");
    }

    #[test]
    fn lerd_degrades_gracefully_on_malformed_yaml() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("config.yaml");
        let sites = tmp.path().join("sites.yaml");
        let certs = tmp.path().join("certs/sites");
        let app = tmp.path().join("broken");
        fs::create_dir_all(&app).unwrap();
        fs::write(&cfg, ":::not valid yaml[[[").unwrap();
        fs::write(&sites, "{{{broken").unwrap();
        fs::write(app.join(".lerd.yaml"), ":::bad").unwrap();

        assert!(detect_lerd_in(&app, &cfg, &sites, &certs).is_none());
        assert!(list_lerd_sites_in(&cfg, &sites, &certs).is_empty());
        assert!(!has_lerd_tls_cert_in("broken.test", &sites, &certs));
    }
}
