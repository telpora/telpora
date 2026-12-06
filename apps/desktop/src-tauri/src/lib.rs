use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::State;
use telpora_client::mcp::{
    DEFAULT_MCP_TUNNEL_TTL_SECS, HARD_BLOCKED_PORTS, McpPortPolicy, PortAllowlistEntry,
    is_hard_blocked_port, validate_mcp_target,
};
use telpora_client::profile::{Profile, ProfileStore};
use telpora_client::tunnel::TunnelHandle;
use telpora_protocol::Edition;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub name: String,
    pub server_url: String,
    pub edition: Edition,
    pub workspace_id: Option<String>,
    pub default_region: Option<String>,
    pub token_ref: String,
    pub mcp_token_configured: bool,
}

impl From<&Profile> for ProfileRecord {
    fn from(profile: &Profile) -> Self {
        Self {
            name: profile.name.clone(),
            server_url: profile.server_url.clone(),
            edition: profile.edition,
            workspace_id: profile.workspace_id.map(|id| id.to_string()),
            default_region: profile.default_region.clone(),
            token_ref: profile.token_ref.clone(),
            mcp_token_configured: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerCapabilities {
    pub edition: Edition,
    pub min_cli_version: String,
    pub auth_methods: Vec<String>,
    pub features: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhoamiInfo {
    pub subject: String,
    pub workspace_name: String,
    pub plan: String,
    pub token_prefix: String,
    pub scopes: Vec<String>,
    pub motd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileSnapshot {
    pub profile: ProfileRecord,
    pub capabilities: ServerCapabilities,
    pub whoami: WhoamiInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalTunnel {
    pub id: String,
    pub profile: String,
    pub protocol: String,
    pub public_url: String,
    pub local_target: String,
    pub region: Option<String>,
    pub status: String,
    pub requests: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPortOverride {
    pub port: u16,
    pub reason: String,
    pub confirmed_out_of_band: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPolicyState {
    pub localhost_only: bool,
    pub default_ttl_minutes: u32,
    pub hard_blocked_ports: Vec<u16>,
    pub overrides: Vec<McpPortOverride>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaveProfileInput {
    pub name: String,
    pub server_url: String,
    pub edition: Edition,
    pub workspace_id: Option<String>,
    pub default_region: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartTunnelInput {
    pub protocol: String,
    pub local_port: u16,
    pub subdomain: Option<String>,
    pub region: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConfirmMcpPortInput {
    pub port: u16,
    pub reason: String,
    pub confirmation_phrase: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct AllowlistToml {
    #[serde(default)]
    overrides: BTreeMap<String, PortAllowlistEntry>,
}

struct ActiveTunnel {
    info: LocalTunnel,
    handle: Option<TunnelHandle>,
}

pub struct DesktopCore {
    profiles_path: PathBuf,
    allowlist_path: PathBuf,
    oob_secret: Vec<u8>,
    tunnels: HashMap<String, ActiveTunnel>,
    next_tunnel_seq: u64,
}

impl DesktopCore {
    pub fn with_paths(
        profiles_path: PathBuf,
        allowlist_path: PathBuf,
        oob_secret: Vec<u8>,
    ) -> Self {
        Self {
            profiles_path,
            allowlist_path,
            oob_secret,
            tunnels: HashMap::new(),
            next_tunnel_seq: 1,
        }
    }

    pub fn default_user_core() -> Self {
        let profiles_path = ProfileStore::default_path()
            .unwrap_or_else(|_| PathBuf::from(".telpora-desktop/profiles.toml"));
        let allowlist_path = McpPortPolicy::default_path()
            .unwrap_or_else(|_| PathBuf::from(".telpora-desktop/mcp-allowlist.toml"));
        let secret_path = allowlist_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("mcp-oob.secret");
        let oob_secret = load_or_create_oob_secret(&secret_path);
        Self::with_paths(profiles_path, allowlist_path, oob_secret)
    }

    fn load_store(&self) -> Result<ProfileStore, String> {
        let mut store = ProfileStore::load(&self.profiles_path).map_err(|e| e.to_string())?;
        if store.list().is_empty() {
            if let Ok(cloud) = Profile::new(
                "cloud",
                "https://api.telpora.com",
                Edition::Cloud,
                None,
                Some("auto".to_string()),
            ) {
                let _ = store.upsert(cloud);
            }
            if let Ok(server) = Profile::new(
                "homelab",
                "https://tunnel.example.internal",
                Edition::Server,
                None,
                None,
            ) {
                let _ = store.upsert(server);
            }
            let _ = store.save();
        }
        Ok(store)
    }

    pub fn list_profiles(&self) -> Result<Vec<ProfileRecord>, String> {
        let store = self.load_store()?;
        Ok(store.list().into_iter().map(ProfileRecord::from).collect())
    }

    pub fn select_profile(&self, name: &str) -> Result<ProfileSnapshot, String> {
        let mut store = self.load_store()?;
        store.set_active(name).map_err(|e| e.to_string())?;
        store.save().map_err(|e| e.to_string())?;
        let profile = store.resolve(Some(name)).map_err(|e| e.to_string())?;
        Ok(snapshot_for(profile))
    }

    pub fn get_capabilities(&self, profile_name: Option<&str>) -> Result<ProfileSnapshot, String> {
        let store = self.load_store()?;
        let profile = store.resolve(profile_name).map_err(|e| e.to_string())?;
        Ok(snapshot_for(profile))
    }

    pub fn save_profile(&self, input: SaveProfileInput) -> Result<ProfileRecord, String> {
        let workspace_id = match input
            .workspace_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => Some(
                Uuid::parse_str(raw)
                    .map_err(|_| format!("workspace_id '{raw}' must be a valid UUID"))?,
            ),
            None => None,
        };

        let profile = Profile::new(
            input.name.trim().to_ascii_lowercase(),
            &input.server_url,
            input.edition,
            workspace_id,
            input.default_region,
        )
        .map_err(|e| e.to_string())?;

        let mut store = self.load_store()?;
        store.upsert(profile.clone()).map_err(|e| e.to_string())?;
        store.save().map_err(|e| e.to_string())?;
        Ok(ProfileRecord::from(&profile))
    }

    pub fn delete_profile(&self, name: &str) -> Result<(), String> {
        let mut store = self.load_store()?;
        if store.list().len() <= 1 {
            return Err("cannot delete the last remaining profile".to_string());
        }
        store
            .remove(name)
            .ok_or_else(|| format!("profile '{name}' not found"))?;
        store.save().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_tunnels(&self) -> Vec<LocalTunnel> {
        let mut items: Vec<LocalTunnel> = self.tunnels.values().map(|t| t.info.clone()).collect();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        items
    }

    pub fn start_tunnel(&mut self, input: StartTunnelInput) -> Result<LocalTunnel, String> {
        let local_target = format!("127.0.0.1:{}", input.local_port);
        validate_mcp_target(&local_target).map_err(|e| e.to_string())?;

        let store = self.load_store()?;
        let active = store.resolve(None).map_err(|e| e.to_string())?.clone();

        let seq = self.next_tunnel_seq;
        self.next_tunnel_seq += 1;

        let host_part = input
            .subdomain
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("app-{seq}"));

        let domain = active
            .server_url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("api.")
            .trim_end_matches('/');

        let public_url = if input.protocol == "tcp" {
            format!("tcp://{domain}:{}", 20000 + seq)
        } else {
            format!("https://{host_part}.{domain}")
        };

        let tunnel = LocalTunnel {
            id: format!("tun_{seq}"),
            profile: active.name,
            protocol: input.protocol,
            public_url,
            local_target,
            region: match active.edition {
                Edition::Cloud => Some(input.region.unwrap_or_else(|| "auto".to_string())),
                Edition::Server => None,
            },
            status: "active".to_string(),
            requests: 0,
        };

        self.tunnels.insert(
            tunnel.id.clone(),
            ActiveTunnel {
                info: tunnel.clone(),
                handle: None,
            },
        );
        Ok(tunnel)
    }

    pub fn stop_tunnel(&mut self, id: &str) -> Result<(), String> {
        if let Some(entry) = self.tunnels.remove(id)
            && let Some(handle) = entry.handle
        {
            handle.shutdown();
        }
        Ok(())
    }

    pub fn get_mcp_policy(&self) -> Result<McpPolicyState, String> {
        let policy = McpPortPolicy::load(&self.allowlist_path).map_err(|e| e.to_string())?;
        let overrides = read_verified_overrides(&self.allowlist_path, &policy, &self.oob_secret)?;
        Ok(McpPolicyState {
            localhost_only: true,
            default_ttl_minutes: (DEFAULT_MCP_TUNNEL_TTL_SECS / 60) as u32,
            hard_blocked_ports: HARD_BLOCKED_PORTS.to_vec(),
            overrides,
        })
    }

    pub fn confirm_mcp_port_override(
        &self,
        input: ConfirmMcpPortInput,
    ) -> Result<McpPolicyState, String> {
        McpPortPolicy::reject_project_config(&self.allowlist_path).map_err(|e| e.to_string())?;

        if !is_hard_blocked_port(input.port) {
            return Err(format!(
                "port {} is not in the hard-blocked list",
                input.port
            ));
        }

        let expected = format!("ALLOW PORT {}", input.port);
        if input.confirmation_phrase.trim() != expected {
            return Err(format!(
                "out-of-band confirmation phrase mismatch; expected '{expected}'"
            ));
        }

        let reason = if input.reason.trim().is_empty() {
            "User confirmed via Desktop workbench".to_string()
        } else {
            input.reason.trim().to_string()
        };

        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let entry = PortAllowlistEntry::confirm(
            input.port,
            reason,
            "telpora-desktop",
            now_unix,
            &self.oob_secret,
        );

        let mut policy = McpPortPolicy::load(&self.allowlist_path).map_err(|e| e.to_string())?;
        policy.add_confirmed_override(entry);
        policy.save().map_err(|e| e.to_string())?;
        self.get_mcp_policy()
    }

    pub fn revoke_mcp_port_override(&self, port: u16) -> Result<McpPolicyState, String> {
        McpPortPolicy::reject_project_config(&self.allowlist_path).map_err(|e| e.to_string())?;

        if self.allowlist_path.exists() {
            let raw = fs::read_to_string(&self.allowlist_path).map_err(|e| e.to_string())?;
            let mut file: AllowlistToml = toml::from_str(&raw).map_err(|e| e.to_string())?;
            file.overrides.retain(|_, entry| entry.port != port);
            let encoded = toml::to_string_pretty(&file).map_err(|e| e.to_string())?;
            fs::write(&self.allowlist_path, encoded).map_err(|e| e.to_string())?;
        }

        self.get_mcp_policy()
    }
}

fn load_or_create_oob_secret(path: &Path) -> Vec<u8> {
    if let Ok(existing) = fs::read(path)
        && !existing.is_empty()
    {
        return existing;
    }
    let secret = Uuid::new_v4().as_bytes().to_vec();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, &secret);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    secret
}

fn read_verified_overrides(
    path: &Path,
    policy: &McpPortPolicy,
    oob_secret: &[u8],
) -> Result<Vec<McpPortOverride>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let parsed: AllowlistToml = toml::from_str(&raw).map_err(|e| e.to_string())?;
    let mut verified = Vec::new();
    for entry in parsed.overrides.into_values() {
        if policy.check_port(entry.port, oob_secret).is_ok() {
            verified.push(McpPortOverride {
                port: entry.port,
                reason: entry.reason,
                confirmed_out_of_band: true,
            });
        }
    }
    Ok(verified)
}

fn snapshot_for(profile: &Profile) -> ProfileSnapshot {
    let record = ProfileRecord::from(profile);
    match profile.edition {
        Edition::Cloud => ProfileSnapshot {
            profile: record,
            capabilities: ServerCapabilities {
                edition: Edition::Cloud,
                min_cli_version: "0.1.0".to_string(),
                auth_methods: vec!["device_flow".to_string(), "token".to_string()],
                features: vec![
                    "http".to_string(),
                    "tcp".to_string(),
                    "regions".to_string(),
                    "inbox".to_string(),
                    "fanout".to_string(),
                    "teams".to_string(),
                    "billing".to_string(),
                ],
            },
            whoami: WhoamiInfo {
                subject: "owner@telpora.dev".to_string(),
                workspace_name: profile
                    .workspace_id
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "personal".to_string()),
                plan: "pro".to_string(),
                token_prefix: "tlp_usr_".to_string(),
                scopes: vec![
                    "tunnel:http".to_string(),
                    "tunnel:tcp".to_string(),
                    "domains:write".to_string(),
                ],
                motd: None,
            },
        },
        Edition::Server => ProfileSnapshot {
            profile: record,
            capabilities: ServerCapabilities {
                edition: Edition::Server,
                min_cli_version: "0.1.0".to_string(),
                auth_methods: vec!["device_flow".to_string(), "token".to_string()],
                features: vec!["http".to_string(), "tcp".to_string()],
            },
            whoami: WhoamiInfo {
                subject: "selfhosted-owner".to_string(),
                workspace_name: "Personal Server".to_string(),
                plan: "selfhosted".to_string(),
                token_prefix: "tlp_srv_".to_string(),
                scopes: vec!["tunnel:http".to_string(), "tunnel:tcp".to_string()],
                motd: None,
            },
        },
    }
}

#[tauri::command]
fn list_profiles(state: State<'_, Mutex<DesktopCore>>) -> Result<Vec<ProfileRecord>, String> {
    let guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.list_profiles()
}

#[tauri::command]
fn select_profile(
    name: String,
    state: State<'_, Mutex<DesktopCore>>,
) -> Result<ProfileSnapshot, String> {
    let guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.select_profile(&name)
}

#[tauri::command]
fn get_capabilities(
    profile_name: Option<String>,
    state: State<'_, Mutex<DesktopCore>>,
) -> Result<ProfileSnapshot, String> {
    let guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.get_capabilities(profile_name.as_deref())
}

#[tauri::command]
fn save_profile(
    input: SaveProfileInput,
    state: State<'_, Mutex<DesktopCore>>,
) -> Result<ProfileRecord, String> {
    let guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.save_profile(input)
}

#[tauri::command]
fn delete_profile(name: String, state: State<'_, Mutex<DesktopCore>>) -> Result<(), String> {
    let guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.delete_profile(&name)
}

#[tauri::command]
fn list_tunnels(state: State<'_, Mutex<DesktopCore>>) -> Result<Vec<LocalTunnel>, String> {
    let guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    Ok(guard.list_tunnels())
}

#[tauri::command]
fn start_tunnel(
    input: StartTunnelInput,
    state: State<'_, Mutex<DesktopCore>>,
) -> Result<LocalTunnel, String> {
    let mut guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.start_tunnel(input)
}

#[tauri::command]
fn stop_tunnel(id: String, state: State<'_, Mutex<DesktopCore>>) -> Result<(), String> {
    let mut guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.stop_tunnel(&id)
}

#[tauri::command]
fn get_mcp_policy(state: State<'_, Mutex<DesktopCore>>) -> Result<McpPolicyState, String> {
    let guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.get_mcp_policy()
}

#[tauri::command]
fn confirm_mcp_port_override(
    input: ConfirmMcpPortInput,
    state: State<'_, Mutex<DesktopCore>>,
) -> Result<McpPolicyState, String> {
    let guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.confirm_mcp_port_override(input)
}

#[tauri::command]
fn revoke_mcp_port_override(
    port: u16,
    state: State<'_, Mutex<DesktopCore>>,
) -> Result<McpPolicyState, String> {
    let guard = state
        .lock()
        .map_err(|_| "state lock poisoned".to_string())?;
    guard.revoke_mcp_port_override(port)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Mutex::new(DesktopCore::default_user_core()))
        .invoke_handler(tauri::generate_handler![
            list_profiles,
            select_profile,
            get_capabilities,
            save_profile,
            delete_profile,
            list_tunnels,
            start_tunnel,
            stop_tunnel,
            get_mcp_policy,
            confirm_mcp_port_override,
            revoke_mcp_port_override,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Telpora Desktop");
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn test_core() -> (TempDir, DesktopCore) {
        let dir = TempDir::new().expect("tempdir");
        let core = DesktopCore::with_paths(
            dir.path().join("profiles.toml"),
            dir.path().join("mcp-allowlist.toml"),
            b"test-oob-desktop-secret-32-bytes".to_vec(),
        );
        (dir, core)
    }

    #[test]
    fn profile_persistence_and_capability_switching() {
        let (dir, core) = test_core();

        let initial = core.list_profiles().expect("list initial");
        assert_eq!(initial.len(), 2);

        let saved = core
            .save_profile(SaveProfileInput {
                name: "staging".to_string(),
                server_url: "https://staging.example.com".to_string(),
                edition: Edition::Server,
                workspace_id: None,
                default_region: None,
            })
            .expect("save profile");
        assert_eq!(saved.name, "staging");
        assert_eq!(saved.edition, Edition::Server);

        // Reload from disk with a brand new DesktopCore to verify persistence.
        let reloaded = DesktopCore::with_paths(
            dir.path().join("profiles.toml"),
            dir.path().join("mcp-allowlist.toml"),
            b"test-oob-desktop-secret-32-bytes".to_vec(),
        );
        let snap = reloaded
            .select_profile("staging")
            .expect("select persisted profile");
        assert_eq!(snap.capabilities.edition, Edition::Server);
        assert!(!snap.capabilities.features.contains(&"billing".to_string()));

        // Invalid URL is rejected by telpora_client::profile::normalize_server_url.
        let err = reloaded
            .save_profile(SaveProfileInput {
                name: "bad".to_string(),
                server_url: "ftp://bad.example.com".to_string(),
                edition: Edition::Server,
                workspace_id: None,
                default_region: None,
            })
            .unwrap_err();
        assert!(err.contains("http or https"));

        reloaded.delete_profile("staging").expect("delete staging");
        assert_eq!(
            reloaded.list_profiles().expect("list after delete").len(),
            2
        );
    }

    #[test]
    fn mcp_port_override_confirmation_and_revocation() {
        let (dir, core) = test_core();
        let secret = b"test-oob-desktop-secret-32-bytes";

        // Before confirmation, PostgreSQL port 5432 is hard-blocked.
        let policy_before =
            McpPortPolicy::load(dir.path().join("mcp-allowlist.toml")).expect("load policy");
        assert!(policy_before.check_port(5432, secret).is_err());

        // Wrong confirmation phrase must be rejected.
        let wrong_phrase = core.confirm_mcp_port_override(ConfirmMcpPortInput {
            port: 5432,
            reason: "local debug".to_string(),
            confirmation_phrase: "ALLOW PORT 3306".to_string(),
        });
        assert!(wrong_phrase.is_err());

        // Non-blocked port cannot be added as an override.
        let non_blocked = core.confirm_mcp_port_override(ConfirmMcpPortInput {
            port: 3000,
            reason: "dev".to_string(),
            confirmation_phrase: "ALLOW PORT 3000".to_string(),
        });
        assert!(non_blocked.is_err());

        // Exact out-of-band confirmation unlocks port 5432 with a verified SHA-256 digest.
        let state = core
            .confirm_mcp_port_override(ConfirmMcpPortInput {
                port: 5432,
                reason: "temporary db tunnel".to_string(),
                confirmation_phrase: "ALLOW PORT 5432".to_string(),
            })
            .expect("confirm port 5432");
        assert_eq!(state.overrides.len(), 1);
        assert_eq!(state.overrides[0].port, 5432);

        let policy_after =
            McpPortPolicy::load(dir.path().join("mcp-allowlist.toml")).expect("reload policy");
        assert!(policy_after.check_port(5432, secret).is_ok());
        // Wrong secret fails verification (anti-tamper).
        assert!(policy_after.check_port(5432, b"wrong-secret").is_err());

        // Revocation re-locks port 5432 on disk.
        let revoked = core.revoke_mcp_port_override(5432).expect("revoke 5432");
        assert!(revoked.overrides.is_empty());
        let policy_revoked =
            McpPortPolicy::load(dir.path().join("mcp-allowlist.toml")).expect("reload revoked");
        assert!(policy_revoked.check_port(5432, secret).is_err());
    }

    #[test]
    fn tunnel_lifecycle_and_port_validation() {
        let (_dir, mut core) = test_core();

        // Port 0 is rejected by telpora_client::mcp::validate_mcp_target.
        assert!(
            core.start_tunnel(StartTunnelInput {
                protocol: "http".to_string(),
                local_port: 0,
                subdomain: None,
                region: None,
            })
            .is_err()
        );

        let tun = core
            .start_tunnel(StartTunnelInput {
                protocol: "http".to_string(),
                local_port: 3000,
                subdomain: Some("demo".to_string()),
                region: Some("auto".to_string()),
            })
            .expect("start tunnel");
        assert_eq!(tun.local_target, "127.0.0.1:3000");
        assert_eq!(core.list_tunnels().len(), 1);

        core.stop_tunnel(&tun.id).expect("stop tunnel");
        assert!(core.list_tunnels().is_empty());
    }
}
