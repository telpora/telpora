//! `telpora` CLI command definitions and execution (`clap` derive).

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use telpora_client::detect::detect_local_servers;
use telpora_client::discovery::DiscoveryClient;
use telpora_client::inspector::{DEFAULT_INSPECTOR_CAPACITY, Inspector};
use telpora_client::keychain::{FileFallback, Keychain, TokenSlot};
use telpora_client::mcp::{HARD_BLOCKED_PORTS, McpPortPolicy, PortAllowlistEntry};
use telpora_client::profile::{Profile, ProfileStore};
use telpora_client::tunnel::{ReconnectPolicy, TunnelConfig, TunnelEvent, connect};
use telpora_protocol::{Edition, RouteKind, RouteRequest};
use time::OffsetDateTime;
use tokio::net::TcpListener;
use uuid::Uuid;

use crate::embed::inspector_router;
use crate::mcp::{McpServerConfig, serve_stdio};

const MCP_SECRET_FILE_NAME: &str = "mcp-oob.secret";

/// Telpora CLI — secure tunnels, local HTTP inspector, and MCP server.
#[derive(Debug, Parser)]
#[command(name = "telpora", version, about)]
pub struct Cli {
    /// Named profile to use instead of the active default profile.
    #[arg(short, long, global = true)]
    pub profile: Option<String>,

    /// Optional override for the Telpora user config directory.
    #[arg(long, global = true, env = "TELPORA_CONFIG_DIR")]
    pub config_dir: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Authenticate against a Telpora server or cloud workspace via RFC 8628 Device Flow.
    Login(LoginArgs),
    /// Manage named server/cloud profiles.
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },
    /// Expose a local HTTP port over a Telpora tunnel with live local Inspector.
    Http(HttpArgs),
    /// Expose a local raw TCP port over a Telpora tunnel.
    Tcp(TcpArgs),
    /// Show active profile, server capabilities, and authenticated identity.
    Status,
    /// Run the local `stdio` MCP server or manage out-of-band MCP port overrides.
    Mcp {
        #[command(subcommand)]
        action: Option<McpAction>,
    },
}

#[derive(Debug, Args)]
pub struct LoginArgs {
    /// Base URL of the Telpora server or cloud control plane (e.g. `https://cloud.telpora.com`).
    #[arg(long)]
    pub server: Option<String>,
    /// Profile name to create or update (defaults to `default` or `--profile`).
    #[arg(long)]
    pub name: Option<String>,
    /// Store the minted token in the dedicated isolated MCP Keychain slot (`tlp_mcp_`).
    #[arg(long)]
    pub mcp: bool,
    /// Supply an API token directly instead of running interactive RFC 8628 Device Flow.
    #[arg(long)]
    pub token: Option<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum EditionArg {
    Server,
    Cloud,
}

impl From<EditionArg> for Edition {
    fn from(value: EditionArg) -> Self {
        match value {
            EditionArg::Server => Self::Server,
            EditionArg::Cloud => Self::Cloud,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum ProfileAction {
    /// List all configured profiles.
    List,
    /// Set the active default profile.
    Use { name: String },
    /// Add or update a profile.
    Add {
        name: String,
        server_url: String,
        #[arg(long, value_enum, default_value = "server")]
        edition: EditionArg,
        #[arg(long)]
        region: Option<String>,
    },
    /// Remove a configured profile.
    Remove { name: String },
    /// Print details of the active (or selected) profile.
    Status,
}

#[derive(Debug, Args)]
pub struct HttpArgs {
    /// Local port to forward (optional when `--detect` is enabled).
    pub port: Option<u16>,
    /// Optional subdomain to request (reserved or custom).
    #[arg(long)]
    pub subdomain: Option<String>,
    /// Optional custom domain to bind.
    #[arg(long)]
    pub domain: Option<String>,
    /// Optional edge region slug (or `auto`).
    #[arg(long)]
    pub region: Option<String>,
    /// Local port for the embedded HTTP Inspector UI & JSON API.
    #[arg(long, default_value_t = 4040)]
    pub inspect_port: u16,
    /// Disable the local HTTP Inspector server.
    #[arg(long)]
    pub no_inspect: bool,
    /// Auto-detect a running local dev server port on 127.0.0.1.
    #[arg(long)]
    pub detect: bool,
}

#[derive(Debug, Args)]
pub struct TcpArgs {
    /// Local TCP port to forward.
    pub port: u16,
    /// Optional remote TCP port to request.
    #[arg(long)]
    pub remote_port: Option<u16>,
    /// Optional edge region slug (or `auto`).
    #[arg(long)]
    pub region: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum McpAction {
    /// Out-of-band human confirmation to allow a sensitive local port for MCP tunnels.
    AllowPort {
        port: u16,
        #[arg(long)]
        reason: String,
    },
    /// Revoke a previously confirmed MCP port override.
    RevokePort { port: u16 },
    /// List hard-blocked sensitive ports and active human-confirmed MCP port overrides.
    ListPorts,
}

/// Parses CLI arguments from the process environment and executes the requested command.
pub async fn run() -> telpora_client::Result<()> {
    let cli = Cli::parse();
    execute(cli).await
}

/// Executes a parsed [`Cli`] command.
pub async fn execute(cli: Cli) -> telpora_client::Result<()> {
    let (profiles_path, creds_path, allowlist_path, secret_path) =
        resolve_paths(cli.config_dir.as_deref())?;

    let mut store = ProfileStore::load(&profiles_path)?;
    let keychain = if cli.config_dir.is_some() {
        Keychain::file_only(&creds_path)
    } else {
        Keychain::default_system().unwrap_or_else(|_| Keychain::file_only(&creds_path))
    };

    match cli.command {
        Command::Login(args) => {
            cmd_login(args, cli.profile.as_deref(), &mut store, &keychain).await
        }
        Command::Profile { action } => cmd_profile(action, cli.profile.as_deref(), &mut store),
        Command::Http(args) => cmd_http(args, cli.profile.as_deref(), &store, &keychain).await,
        Command::Tcp(args) => cmd_tcp(args, cli.profile.as_deref(), &store, &keychain).await,
        Command::Status => cmd_status(cli.profile.as_deref(), &store, &keychain).await,
        Command::Mcp { action } => match action {
            None => {
                let profile = store.resolve(cli.profile.as_deref())?.clone();
                let secret = load_or_create_oob_secret(&secret_path)?;
                let cfg = McpServerConfig::new(profile, Arc::new(keychain), allowlist_path, secret);
                serve_stdio(cfg).await
            }
            Some(McpAction::AllowPort { port, reason }) => {
                cmd_mcp_allow_port(port, &reason, &allowlist_path, &secret_path)
            }
            Some(McpAction::RevokePort { port }) => cmd_mcp_revoke_port(port, &allowlist_path),
            Some(McpAction::ListPorts) => cmd_mcp_list_ports(&allowlist_path, &secret_path),
        },
    }
}

fn resolve_paths(
    config_dir: Option<&Path>,
) -> telpora_client::Result<(PathBuf, PathBuf, PathBuf, PathBuf)> {
    if let Some(dir) = config_dir {
        return Ok((
            dir.join("profiles.toml"),
            dir.join("credentials.toml"),
            dir.join("mcp-allowlist.toml"),
            dir.join(MCP_SECRET_FILE_NAME),
        ));
    }
    let profiles = ProfileStore::default_path()?;
    let creds = FileFallback::default_path()?;
    let allowlist = McpPortPolicy::default_path()?;
    let secret = allowlist.parent().map_or_else(
        || PathBuf::from(MCP_SECRET_FILE_NAME),
        |p| p.join(MCP_SECRET_FILE_NAME),
    );
    Ok((profiles, creds, allowlist, secret))
}

async fn cmd_login(
    args: LoginArgs,
    profile_flag: Option<&str>,
    store: &mut ProfileStore,
    keychain: &Keychain,
) -> telpora_client::Result<()> {
    let discovery = DiscoveryClient::new()?;
    let server_url = match args.server {
        Some(url) => url,
        None => store.resolve(profile_flag)?.server_url.clone(),
    };

    let caps = discovery.capabilities(&server_url).await?;
    let profile_name = args
        .name
        .or_else(|| profile_flag.map(str::to_owned))
        .unwrap_or_else(|| "default".into());

    let default_region = (caps.edition == Edition::Cloud).then(|| "auto".into());
    let profile = Profile::new(
        profile_name.clone(),
        &server_url,
        caps.edition,
        None,
        default_region,
    )?;

    let slot = if args.mcp {
        TokenSlot::Mcp
    } else {
        TokenSlot::Interactive
    };

    let token = if let Some(raw) = args.token {
        raw
    } else {
        let scopes = if args.mcp {
            Some(vec!["tunnel:http".into(), "inspector:read".into()])
        } else {
            None
        };
        let code = discovery
            .start_device_flow(&profile.server_url, Some("telpora-cli"), scopes)
            .await?;
        println!(
            "Open {} and enter code: {}",
            code.verification_uri, code.user_code
        );
        let interval = Duration::from_secs(code.interval.max(1));
        let timeout = Duration::from_secs(u64::try_from(code.expires_in.max(30)).unwrap_or(600));
        let approved = discovery
            .poll_device_flow(&profile.server_url, &code.device_code, interval, timeout)
            .await?;
        approved.access_token
    };

    keychain.store_token(&profile, slot, &token)?;
    store.upsert(profile.clone())?;
    store.set_active(&profile_name)?;
    store.save()?;

    let slot_label = if args.mcp { "MCP" } else { "interactive" };
    println!(
        "Logged in to '{}' ({:?}) — stored token in {} Keychain slot.",
        profile.name, profile.edition, slot_label
    );
    Ok(())
}

fn cmd_profile(
    action: ProfileAction,
    profile_flag: Option<&str>,
    store: &mut ProfileStore,
) -> telpora_client::Result<()> {
    match action {
        ProfileAction::List => {
            let active = store.active_name().map(str::to_owned);
            for p in store.list() {
                let marker = if active.as_deref() == Some(p.name.as_str()) {
                    "*"
                } else {
                    " "
                };
                println!("{marker} {:<16} {:?}  {}", p.name, p.edition, p.server_url);
            }
        }
        ProfileAction::Use { name } => {
            store.set_active(&name)?;
            store.save()?;
            println!("Active profile set to '{name}'.");
        }
        ProfileAction::Add {
            name,
            server_url,
            edition,
            region,
        } => {
            let profile = Profile::new(name.clone(), &server_url, edition.into(), None, region)?;
            store.upsert(profile)?;
            store.save()?;
            println!("Saved profile '{name}'.");
        }
        ProfileAction::Remove { name } => {
            if store.remove(&name).is_some() {
                store.save()?;
                println!("Removed profile '{name}'.");
            } else {
                return Err(telpora_client::Error::ProfileNotFound(name));
            }
        }
        ProfileAction::Status => {
            let p = store.resolve(profile_flag)?;
            println!(
                "{}",
                serde_json::to_string_pretty(p).unwrap_or_else(|_| p.name.clone())
            );
        }
    }
    Ok(())
}

async fn cmd_http(
    args: HttpArgs,
    profile_flag: Option<&str>,
    store: &ProfileStore,
    keychain: &Keychain,
) -> telpora_client::Result<()> {
    let port = match args.port {
        Some(p) => p,
        None if args.detect => {
            let found = detect_local_servers(Duration::from_millis(250)).await;
            let first = found.first().ok_or_else(|| {
                telpora_client::Error::Tunnel(
                    "no running local dev server detected on common ports".into(),
                )
            })?;
            println!("Auto-detected local server on {}", first.addr);
            first.port
        }
        None => {
            return Err(telpora_client::Error::Tunnel(
                "specify a local port (e.g. `telpora http 3000`) or pass `--detect`".into(),
            ));
        }
    };

    let profile = store.resolve(profile_flag)?;
    let (ws_url, selected_region) =
        resolve_ws_endpoint(profile, args.region.as_deref(), keychain).await?;
    let token = keychain
        .resolve_token(profile, TokenSlot::Interactive, &ws_url)?
        .ok_or_else(|| {
            telpora_client::Error::Keychain(
                "no interactive token found for profile; run `telpora login`".into(),
            )
        })?;

    let target = format!("127.0.0.1:{port}");
    let inspector = if args.no_inspect {
        None
    } else {
        let insp = Inspector::new(DEFAULT_INSPECTOR_CAPACITY);
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), args.inspect_port);
        let listener = TcpListener::bind(addr).await?;
        let bound = listener.local_addr()?;
        let router = inspector_router(&insp, Some(format!("http://{target}")));
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        println!("Inspector UI: http://{bound}");
        Some(insp)
    };

    let handle = connect(TunnelConfig {
        edge_ws_url: ws_url,
        token,
        client_version: env!("CARGO_PKG_VERSION").to_owned(),
        requested_region: selected_region,
        routes: vec![RouteRequest {
            id: format!("http_{}", Uuid::new_v4().simple()),
            kind: RouteKind::Http,
            subdomain: args.subdomain,
            domain: args.domain,
            port: None,
            target: target.clone(),
        }],
        reconnect: ReconnectPolicy::default(),
        inspector,
    })
    .await?;

    if let Some(grant) = handle.current_grant() {
        for route in &grant.routes {
            if let Some(host) = &route.host {
                println!("Forwarding https://{host} -> http://{target}");
            }
        }
    }

    wait_for_tunnel_or_ctrl_c(handle).await;
    Ok(())
}

async fn cmd_tcp(
    args: TcpArgs,
    profile_flag: Option<&str>,
    store: &ProfileStore,
    keychain: &Keychain,
) -> telpora_client::Result<()> {
    let profile = store.resolve(profile_flag)?;
    let (ws_url, selected_region) =
        resolve_ws_endpoint(profile, args.region.as_deref(), keychain).await?;
    let token = keychain
        .resolve_token(profile, TokenSlot::Interactive, &ws_url)?
        .ok_or_else(|| {
            telpora_client::Error::Keychain(
                "no interactive token found for profile; run `telpora login`".into(),
            )
        })?;

    let target = format!("127.0.0.1:{}", args.port);
    let handle = connect(TunnelConfig {
        edge_ws_url: ws_url,
        token,
        client_version: env!("CARGO_PKG_VERSION").to_owned(),
        requested_region: selected_region,
        routes: vec![RouteRequest {
            id: format!("tcp_{}", Uuid::new_v4().simple()),
            kind: RouteKind::Tcp,
            subdomain: None,
            domain: None,
            port: args.remote_port,
            target: target.clone(),
        }],
        reconnect: ReconnectPolicy::default(),
        inspector: None,
    })
    .await?;

    if let Some(grant) = handle.current_grant() {
        for route in &grant.routes {
            if let Some(remote_port) = route.port {
                println!("Forwarding tcp :{remote_port} -> {target}");
            }
        }
    }

    wait_for_tunnel_or_ctrl_c(handle).await;
    Ok(())
}

async fn cmd_status(
    profile_flag: Option<&str>,
    store: &ProfileStore,
    keychain: &Keychain,
) -> telpora_client::Result<()> {
    let profile = store.resolve(profile_flag)?;
    let discovery = DiscoveryClient::new()?;
    let caps = discovery.capabilities(&profile.server_url).await?;
    let token = keychain.resolve_token(profile, TokenSlot::Interactive, &profile.server_url)?;
    let whoami = match token {
        Some(ref tok) => Some(discovery.whoami(profile, tok).await?),
        None => None,
    };

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "profile": profile,
            "capabilities": caps,
            "whoami": whoami
        }))?
    );
    Ok(())
}

async fn resolve_ws_endpoint(
    profile: &Profile,
    requested_region: Option<&str>,
    keychain: &Keychain,
) -> telpora_client::Result<(String, Option<String>)> {
    let region = requested_region
        .map(str::to_owned)
        .or_else(|| profile.default_region.clone());

    if profile.edition == Edition::Cloud && region.as_deref() == Some("auto") {
        let discovery = DiscoveryClient::new()?;
        let token = keychain.resolve_token(profile, TokenSlot::Interactive, &profile.server_url)?;
        if let Ok(regions) = discovery
            .regions(&profile.server_url, token.as_deref())
            .await
            && let Some(best) = discovery.select_best_region(&regions).await
        {
            return Ok((best.region.ws_url, Some(best.region.slug)));
        }
    }

    Ok((profile.websocket_connect_url()?, region))
}

async fn wait_for_tunnel_or_ctrl_c(handle: telpora_client::tunnel::TunnelHandle) {
    let mut events = handle.subscribe();
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);

    loop {
        tokio::select! {
            _ = &mut ctrl_c => {
                handle.shutdown();
                break;
            }
            ev = events.recv() => {
                match ev {
                    Ok(TunnelEvent::Reconnecting { attempt, delay, .. }) => {
                        eprintln!("Reconnecting (attempt {attempt}, backoff {delay:?})...");
                    }
                    Ok(TunnelEvent::Warning(msg)) => {
                        eprintln!("Warning: {msg}");
                    }
                    Ok(TunnelEvent::Shutdown(reason)) => {
                        eprintln!("Tunnel closed by server: {reason}");
                        break;
                    }
                    Ok(TunnelEvent::Rejected(rej)) => {
                        eprintln!("Tunnel rejected ({:?}): {}", rej.code, rej.message);
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    }
}

fn cmd_mcp_allow_port(
    port: u16,
    reason: &str,
    allowlist_path: &Path,
    secret_path: &Path,
) -> telpora_client::Result<()> {
    McpPortPolicy::reject_project_config(allowlist_path)?;

    let phrase = format!("ALLOW PORT {port}");
    print!("Out-of-band human confirmation required. Type '{phrase}' to confirm: ");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    if input.trim() != phrase {
        return Err(telpora_client::Error::McpPolicy(
            "confirmation phrase did not match; port override cancelled".into(),
        ));
    }

    let secret = load_or_create_oob_secret(secret_path)?;
    let confirmed_by = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "local-user".into());
    let now = OffsetDateTime::now_utc().unix_timestamp();

    let mut policy = McpPortPolicy::load(allowlist_path)?;
    policy.add_confirmed_override(PortAllowlistEntry::confirm(
        port,
        reason,
        confirmed_by,
        now,
        &secret,
    ));
    policy.save()?;
    println!("Confirmed out-of-band MCP override for port {port}.");
    Ok(())
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RawAllowlistFile {
    #[serde(default)]
    overrides: BTreeMap<String, PortAllowlistEntry>,
}

fn cmd_mcp_revoke_port(port: u16, allowlist_path: &Path) -> telpora_client::Result<()> {
    if !allowlist_path.exists() {
        println!("No override found for port {port}.");
        return Ok(());
    }
    let raw = fs::read_to_string(allowlist_path)?;
    let mut file: RawAllowlistFile = toml::from_str(&raw)?;
    if file.overrides.remove(&port.to_string()).is_some() {
        fs::write(allowlist_path, toml::to_string_pretty(&file)?)?;
        println!("Revoked MCP port override for port {port}.");
    } else {
        println!("No override found for port {port}.");
    }
    Ok(())
}

fn cmd_mcp_list_ports(allowlist_path: &Path, secret_path: &Path) -> telpora_client::Result<()> {
    println!("Hard-blocked sensitive ports: {HARD_BLOCKED_PORTS:?}");
    if !allowlist_path.exists() {
        println!("Confirmed overrides: (none)");
        return Ok(());
    }
    let raw = fs::read_to_string(allowlist_path)?;
    let file: RawAllowlistFile = toml::from_str(&raw)?;
    let secret = fs::read(secret_path).unwrap_or_default();
    if file.overrides.is_empty() {
        println!("Confirmed overrides: (none)");
        return Ok(());
    }
    for entry in file.overrides.values() {
        let status = if entry.verify(&secret) {
            "VERIFIED"
        } else {
            "INVALID/UNCONFIRMED"
        };
        println!(
            "  port {:<5} [{}] by {} — {}",
            entry.port, status, entry.confirmed_by, entry.reason
        );
    }
    Ok(())
}

fn load_or_create_oob_secret(path: &Path) -> telpora_client::Result<Vec<u8>> {
    if path.exists() {
        return Ok(fs::read(path)?);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let secret = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()).into_bytes();
    fs::write(path, &secret)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(secret)
}
