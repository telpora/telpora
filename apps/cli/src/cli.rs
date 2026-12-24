//! `telpora` CLI command definitions and execution (`clap` derive) backed by `telporad` (`D19`).

use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;
use serde_json::json;
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::protocol::{DaemonEvent, SaveProfileRequest};
use telpora_client::detect::{detect_cwd_target, detect_local_servers};
use telpora_client::discovery::DiscoveryClient;
use telpora_client::inspector::{DEFAULT_INSPECTOR_CAPACITY, Inspector, InspectorEvent};
use telpora_client::keychain::{FileFallback, Keychain, TokenSlot};
use telpora_client::profile::{Profile, ProfileStore};
use telpora_client::tunnel::config::{
    LocalHttpsMode, ProjectConfig, ProxyConfig, ProxyConfigOverride, ProxyMode, TunnelPolicyConfig,
};
use telpora_client::tunnel::forwarder::{HostHeaderMode, LocalTarget};
use telpora_client::tunnel::manager::{
    ManagedTunnelSnapshot, StartHttpTunnelRequest, StartStackRequest, StartStaticFolderRequest,
    StartTcpTunnelRequest, TunnelManagerEvent, TunnelOrigin, profile_host_domain,
    render_qr_terminal,
};
use telpora_client::tunnel::{ReconnectPolicy, TunnelConfig, TunnelEvent};
use telpora_client::updater::{apply_update, check_for_update};
use telpora_protocol::{Edition, RouteKind, RouteRequest};
use tokio::net::TcpListener;

use crate::ai_cmd::{
    AiAction, DecodersAction, McpArgs, run_ai_action, run_decoders_action, run_mcp,
};
use crate::daemon_cmd::{DaemonAction, run_daemon_action, run_inspect, run_logs, run_ls, run_stop};
use crate::embed::inspector_router;
use crate::stack_cmd::{StackAction, run_stack_action};
use crate::ui;

/// Telpora CLI — secure tunnels, live local Inspector, and Local MCP server.
#[derive(Debug, Parser)]
#[command(
    name = "telpora",
    version = telpora_client::BUILD_VERSION,
    about,
    styles = crate::ui::clap_styles(),
)]
pub struct Cli {
    /// Named profile to use instead of the active default profile.
    #[arg(short, long, global = true)]
    pub profile: Option<String>,

    /// Optional override for the Telpora user config & daemon directory.
    #[arg(long, global = true, env = "TELPORA_CONFIG_DIR")]
    pub config_dir: Option<PathBuf>,

    /// Emit machine-readable JSON output where supported.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Expose a local HTTP server, Herd/Valet site, Docker Compose app, or static folder.
    #[command(visible_alias = "http")]
    Share(Box<ShareArgs>),

    /// Expose a local raw TCP port over a Telpora tunnel.
    Tcp(TcpArgs),

    /// Start all tunnels defined in a `telpora.toml` multi-stack project file.
    Up(UpArgs),

    /// List active tunnels managed by `telporad`.
    #[command(visible_alias = "list")]
    Ls,

    /// Attach to an already-running tunnel's live traffic stream (`Ctrl+C` detaches without stopping).
    Attach {
        /// Optional tunnel ID, name, subdomain, or URL fragment (auto-selects when only 1 is active).
        target: Option<String>,
    },

    /// Open a running tunnel's public URL in your default browser.
    Open {
        /// Optional tunnel ID, name, subdomain, or URL fragment (auto-selects when only 1 is active).
        target: Option<String>,
    },

    /// Print a running tunnel's primary public URL (ideal for scripts, `curl`, or `pbcopy`).
    Url {
        /// Optional tunnel ID, name, subdomain, or URL fragment (auto-selects when only 1 is active).
        target: Option<String>,
    },

    /// Replay a captured Inspector request against your local upstream.
    Replay {
        /// Optional Inspector entry UUID (defaults to the most recent captured request).
        entry_id: Option<String>,
        /// Replay the most recent 5xx server-error request.
        #[arg(long = "last-5xx")]
        last_5xx: bool,
        /// Optional override upstream target (e.g. `127.0.0.1:4000`).
        #[arg(long)]
        target: Option<String>,
    },

    /// Stop one tunnel (by ID, name, subdomain, or URL) or `--all`.
    Stop {
        /// Tunnel ID, name, subdomain, or URL fragment.
        target: Option<String>,
        /// Stop all active tunnels.
        #[arg(long)]
        all: bool,
    },

    /// Open (or print) the Local Web Inspector URL.
    Inspect {
        /// Print the Inspector URL without opening a browser.
        #[arg(long)]
        print_only: bool,
    },

    /// View or tail rotating `telporad` logs.
    Logs {
        /// Stream new log lines as they arrive.
        #[arg(short, long)]
        follow: bool,
        /// Number of recent lines to display.
        #[arg(short = 'n', long, default_value_t = 50)]
        lines: usize,
    },

    /// Show unified daemon health, OS service, active profile, identity, and tunnel summary.
    Status,

    /// Authenticate and manage credentials (`login`, `logout`, `whoami`, `token`).
    Auth {
        #[command(subcommand)]
        action: AuthAction,
    },

    /// Manage named server/cloud profiles.
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },

    /// List or switch Telpora Cloud workspaces for the active connection.
    Workspace {
        #[command(subcommand)]
        action: WorkspaceAction,
    },

    /// Manage multi-stack projects, scaffolding (`init`), and 3-tier presets (`preset`).
    Stack {
        #[command(subcommand)]
        action: StackAction,
    },

    /// Manage persistent saved tunnel targets (`ls`, `show`, `start`, `rm`).
    Target {
        #[command(subcommand)]
        action: TargetAction,
    },

    /// Manage the always-external `telporad` background daemon & OS background service.
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },

    /// Run the daemon-backed MCP server, expose a stdio MCP server, or manage OOB port overrides.
    Mcp(McpArgs),

    /// Configure AI coding clients (Antigravity, Claude, Cursor, Windsurf, VS Code) and Agent Skill.
    Ai {
        #[command(subcommand)]
        action: AiAction,
    },

    /// Manage local configuration, edge regions, custom decoders, and proxy warnings.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },

    /// Generate shell completion scripts (`bash`, `zsh`, `fish`, `powershell`, `elvish`).
    Completion {
        #[arg(value_enum)]
        shell: Shell,
    },

    /// Check for or install a verified `telpora` CLI update.
    Update {
        /// Check for updates without installing.
        #[arg(long)]
        check: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum AuthAction {
    /// Authenticate against a Telpora server or cloud workspace via OAuth PKCE or token.
    Login(LoginArgs),
    /// Clear stored credentials for the active profile (or `--all`).
    Logout {
        /// Clear credentials for every configured profile.
        #[arg(long)]
        all: bool,
    },
    /// Print authenticated identity (`GET /api/v1/whoami`) for the active profile.
    Whoami,
    /// Manage interactive (`tlp_usr_`/`tlp_srv_`) or isolated MCP (`tlp_mcp_`) tokens.
    Token {
        #[command(subcommand)]
        action: TokenAction,
    },
}

#[derive(Debug, Args)]
pub struct ShareArgs {
    /// Local port, URL, hostname, or static directory path (auto-detected if omitted).
    pub target: Option<String>,

    /// Optional subdomain to request.
    #[arg(long)]
    pub subdomain: Option<String>,

    /// Optional custom domain to bind.
    #[arg(long)]
    pub domain: Option<String>,

    /// Optional edge region slug (or `auto`).
    #[arg(long)]
    pub region: Option<String>,

    /// Path-prefix route override (`PREFIX=TARGET`, repeatable).
    #[arg(long = "route")]
    pub routes: Vec<String>,

    /// Rewrite Host header (`rewrite`, `preserve`, or custom hostname).
    #[arg(long)]
    pub host_header: Option<String>,

    /// Inject custom request header (`Name: Value`, repeatable).
    #[arg(long = "request-header")]
    pub request_headers: Vec<String>,

    /// Inject custom response header (`Name: Value`, repeatable).
    #[arg(long = "response-header")]
    pub response_headers: Vec<String>,

    /// Print a terminal QR code for the public HTTPS URL.
    #[arg(long)]
    pub qr: bool,

    /// Copy the public HTTPS URL to the system clipboard once connected.
    #[arg(short = 'c', long)]
    pub copy: bool,

    /// Inject permissive CORS headers and handle OPTIONS preflight locally.
    #[arg(long)]
    pub prevent_cors: bool,

    /// Enable Single-Page App fallback (`index.html`) when sharing a static folder.
    #[arg(long)]
    pub spa: bool,

    /// Enable directory listing when sharing a static folder without `index.html`.
    #[arg(long)]
    pub dir_listing: bool,

    /// Disable automatic Vite `public/hot` HMR rewriting.
    #[arg(long)]
    pub no_vite: bool,

    /// Skip automatic Cloud Offline Inbox replay on connect.
    #[arg(long)]
    pub no_inbox_replay: bool,

    /// Start the tunnel in `telporad` and return immediately.
    #[arg(short = 'd', long)]
    pub detach: bool,

    /// Run an isolated in-process tunnel without connecting to `telporad` (CI/ephemeral mode).
    #[arg(long)]
    pub standalone: bool,

    /// Disable local Inspector when running in `--standalone` mode.
    #[arg(long, alias = "no-inspect")]
    pub no_inspector: bool,

    /// Local Inspector port when running in `--standalone` mode.
    #[arg(long, alias = "inspect-port", default_value_t = 4040)]
    pub inspector_port: u16,

    /// Edge HTTP Basic Auth (`user:pass`).
    #[arg(long)]
    pub basic_auth: Option<String>,

    /// Edge Bearer token requirement (`Authorization: Bearer <secret>`).
    #[arg(long)]
    pub bearer_token: Option<String>,

    /// Cloud-only Email OTP / domain gate (`user@domain.com` or `@domain.com`, repeatable).
    #[arg(long = "email-auth")]
    pub email_auth: Vec<String>,

    /// Edge IP allow CIDR (`1.2.3.4/32`, repeatable).
    #[arg(long = "allow-ip")]
    pub allow_ip: Vec<String>,

    /// Edge IP deny CIDR (evaluated before allow, repeatable).
    #[arg(long = "deny-ip")]
    pub deny_ip: Vec<String>,

    /// Cloud-only IP preset name (`stripe`, `github`, etc., repeatable).
    #[arg(long = "allow-preset")]
    pub allow_preset: Vec<String>,

    /// Edge HMAC webhook verification (`stripe:whsec_...` or `github:secret`).
    #[arg(long)]
    pub verify_webhook: Option<String>,

    /// Edge per-IP rate limit (requests per minute).
    #[arg(long)]
    pub rate_limit: Option<u32>,

    /// Edge maximum request payload size in bytes.
    #[arg(long)]
    pub max_body: Option<u64>,

    /// Persist this target's tunnel settings into the daemon saved-targets store.
    #[arg(long, conflicts_with = "no_saved")]
    pub save: bool,

    /// Bypass any saved target settings for this run without modifying stored defaults.
    #[arg(long = "no-saved")]
    pub no_saved: bool,

    /// Explicitly disable CORS prevention for this run (overrides saved `prevent_cors = true`).
    #[arg(long = "no-prevent-cors")]
    pub no_prevent_cors: bool,

    /// Explicitly disable SPA index.html fallback for this run (overrides saved `spa = true`).
    #[arg(long = "no-spa")]
    pub no_spa: bool,

    /// Explicitly disable directory listing for this run (overrides saved `dir_listing = true`).
    #[arg(long = "no-dir-listing")]
    pub no_dir_listing: bool,

    #[command(flatten)]
    pub proxy: ProxyCliArgs,
}

/// CLI proxy behavior flags shared by `telpora share` and `telpora up` (CLI wins over `telpora.toml`, D32).
#[derive(Debug, Clone, Default, Args)]
pub struct ProxyCliArgs {
    /// Local proxy mode: `smart` (default) or `passthrough` (forward bytes verbatim).
    #[arg(long = "proxy-mode", value_name = "MODE")]
    pub proxy_mode: Option<String>,

    /// Shorthand for `--proxy-mode passthrough` (forward requests/responses verbatim without rewriting).
    #[arg(long, conflicts_with = "proxy_mode")]
    pub passthrough: bool,

    /// Local HTTPS detection for bare hostnames: `auto` (default), `always`, or `never`.
    /// Explicit `http://` targets are never overridden.
    #[arg(long = "local-https", value_name = "MODE")]
    pub local_https: Option<String>,

    /// Explicitly enable same-host Location/Link upgrade and Set-Cookie: Secure.
    #[arg(long = "rewrite-headers", conflicts_with = "no_rewrite_headers")]
    pub rewrite_headers: bool,

    /// Explicitly disable same-host Location/Link upgrade and Set-Cookie: Secure.
    #[arg(long = "no-rewrite-headers")]
    pub no_rewrite_headers: bool,

    /// Opt-in same-host HTML URL rewrite (WARNING: may break signed URLs such as Laravel URL::signedRoute() and OAuth redirect_uri).
    #[arg(long = "rewrite-html")]
    pub rewrite_html: bool,

    /// Opt-in `Content-Security-Policy: upgrade-insecure-requests` header injection (when upstream omits CSP).
    #[arg(long = "upgrade-insecure")]
    pub upgrade_insecure: bool,

    /// Suppress mixed-content proxy fix warnings for this run.
    #[arg(long = "no-warnings")]
    pub no_warnings: bool,
}

impl ProxyCliArgs {
    fn to_override(&self) -> Result<ProxyConfigOverride, String> {
        let mode = if self.passthrough {
            Some(ProxyMode::Passthrough)
        } else if let Some(ref raw) = self.proxy_mode {
            Some(ProxyMode::parse(raw)?)
        } else {
            None
        };
        let local_https = match self.local_https.as_deref() {
            Some(raw) => Some(LocalHttpsMode::parse(raw)?),
            None => None,
        };
        let rewrite_headers = if self.no_rewrite_headers {
            Some(false)
        } else if self.rewrite_headers {
            Some(true)
        } else {
            None
        };
        Ok(ProxyConfigOverride {
            mode,
            local_https,
            rewrite_headers,
            rewrite_html: self.rewrite_html.then_some(true),
            upgrade_insecure: self.upgrade_insecure.then_some(true),
            warnings: self.no_warnings.then_some(false),
        })
    }
}

#[derive(Debug, Subcommand)]
pub enum WarningAction {
    /// List persistently dismissed proxy warning keys.
    #[command(visible_alias = "ls")]
    List,
    /// Permanently dismiss a proxy warning key so it never appears again.
    Dismiss {
        /// Warning dismissal key printed in the warning banner.
        key: String,
    },
    /// Re-enable a dismissed warning key (or all dismissed warnings if omitted).
    Reset {
        /// Specific dismissal key to reset (resets all if omitted).
        key: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct TcpArgs {
    /// Local TCP port or `host:port` to forward.
    pub target: String,

    /// Optional remote TCP port to request.
    #[arg(long)]
    pub remote_port: Option<u16>,

    /// Optional edge region slug (or `auto`).
    #[arg(long)]
    pub region: Option<String>,

    /// Edge IP allow CIDR (repeatable).
    #[arg(long = "allow-ip")]
    pub allow_ip: Vec<String>,

    /// Edge IP deny CIDR (repeatable).
    #[arg(long = "deny-ip")]
    pub deny_ip: Vec<String>,

    /// Start the TCP tunnel in `telporad` and return immediately.
    #[arg(short = 'd', long)]
    pub detach: bool,

    /// Run an isolated in-process TCP tunnel without connecting to `telporad`.
    #[arg(long)]
    pub standalone: bool,

    /// Persist this TCP target's settings into the daemon saved-targets store.
    #[arg(long, conflicts_with = "no_saved")]
    pub save: bool,

    /// Bypass any saved target settings for this run.
    #[arg(long = "no-saved")]
    pub no_saved: bool,
}

#[derive(Debug, Args)]
pub struct UpArgs {
    /// Path to `telpora.toml` project config.
    #[arg(short, long, default_value = "telpora.toml")]
    pub config: PathBuf,

    /// Start the stack in `telporad` and return immediately.
    #[arg(short = 'd', long)]
    pub detach: bool,

    /// Skip automatic Cloud Offline Inbox replay on connect.
    #[arg(long)]
    pub no_inbox_replay: bool,

    #[command(flatten)]
    pub proxy: ProxyCliArgs,
}

#[derive(Debug, Args)]
pub struct LoginArgs {
    /// Base URL of the Telpora server or cloud control plane (defaults to `TELPORA_CLOUD_URL` / `https://app.telpora.com`).
    #[arg(long)]
    pub server: Option<String>,

    /// Profile name to create or update (defaults to `cloud` or `--profile`).
    #[arg(long)]
    pub name: Option<String>,

    /// Store the minted token in the dedicated isolated MCP Keychain slot (`tlp_mcp_`).
    #[arg(long)]
    pub mcp: bool,

    /// Use RFC 8628 Device Flow with automatic polling (for headless/SSH environments).
    #[arg(long)]
    pub device: bool,

    /// Supply an API token directly instead of running browser OAuth 2.1 + PKCE login.
    #[arg(long)]
    pub token: Option<String>,

    /// Read the API token from stdin (avoids exposing tokens in shell history).
    #[arg(long)]
    pub stdin: bool,
}

#[derive(Debug, Subcommand)]
pub enum WorkspaceAction {
    /// List available Telpora Cloud workspaces.
    #[command(alias = "ls")]
    List,
    /// Switch the active Telpora Cloud workspace by slug or UUID.
    Use {
        /// Workspace slug or UUID.
        workspace: String,
    },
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

#[derive(Debug, Subcommand)]
pub enum TokenAction {
    /// Store an API token in OS Keychain for the selected profile.
    Set {
        /// Token value (or omit and pass `--stdin`).
        token: Option<String>,
        /// Read token from stdin.
        #[arg(long)]
        stdin: bool,
        /// Store in the isolated MCP slot (`tlp_mcp_`).
        #[arg(long)]
        mcp: bool,
    },
    /// Show the masked token currently stored for the selected profile.
    Show {
        /// Inspect the isolated MCP slot (`tlp_mcp_`).
        #[arg(long)]
        mcp: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum TargetAction {
    /// List saved tunnel targets for the active profile and workspace.
    Ls {
        /// Optional kind filter: http, static, or tcp.
        #[arg(long, value_parser = ["http", "static", "tcp"])]
        kind: Option<String>,
    },
    /// Show detailed metadata (without plaintext secrets) for a saved target.
    Show {
        /// Saved target ID, name, or local target.
        id: String,
    },
    /// Start a tunnel directly from a saved target by ID or name.
    Start {
        /// Saved target ID, name, or local target.
        id: String,
        /// Start in the background and return immediately.
        #[arg(short = 'd', long)]
        detach: bool,
        /// Print a terminal QR code for the public URL.
        #[arg(long)]
        qr: bool,
    },
    /// Delete a saved target and its stored credentials.
    Rm {
        /// Saved target ID, name, or local target.
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Print configuration, daemon socket, credentials, and log file paths.
    Path,
    /// Validate a telpora.toml stack, preset, or custom webhook decoder file.
    Validate {
        /// Path to the TOML file to validate.
        #[arg(default_value = "telpora.toml")]
        file: PathBuf,
        /// Schema kind to validate against: stack, preset, or decoder.
        #[arg(long, default_value = "stack", value_parser = ["stack", "preset", "decoder"])]
        kind: String,
    },
    /// List dynamic edge regions and measure live RTT latency.
    Regions,
    /// Inspect, validate, or hot-reload built-in and custom TOML webhook/AI decoders.
    Decoder {
        #[command(subcommand)]
        action: DecodersAction,
    },
    /// Manage dismissed proxy warnings (`list`, `dismiss`, `reset`).
    Warning {
        #[command(subcommand)]
        action: WarningAction,
    },
}

/// Parses CLI arguments from the process environment and executes the chosen command.
pub async fn run() -> Result<(), String> {
    let cli = Cli::parse();
    run_with_cli(cli).await
}

/// Executes a parsed [`Cli`] struct (callable directly from integration tests).
pub async fn run_with_cli(cli: Cli) -> Result<(), String> {
    let config_dir = resolve_config_dir(cli.config_dir.as_deref())?;
    let json_out = cli.json;

    match cli.command {
        Command::Share(args) => {
            run_share(*args, cli.profile.as_deref(), &config_dir, json_out).await
        }
        Command::Tcp(args) => run_tcp(args, cli.profile.as_deref(), &config_dir, json_out).await,
        Command::Up(args) => run_up(args, cli.profile.as_deref(), &config_dir, json_out).await,
        Command::Ls => run_ls(&config_dir, json_out).await,
        Command::Attach { target } => run_attach(target, &config_dir, json_out).await,
        Command::Open { target } => run_open(target, &config_dir, json_out).await,
        Command::Url { target } => run_url(target, &config_dir, json_out).await,
        Command::Replay {
            entry_id,
            last_5xx,
            target,
        } => run_replay(entry_id, last_5xx, target, &config_dir, json_out).await,
        Command::Stop { target, all } => run_stop(&config_dir, target, all, json_out).await,
        Command::Inspect { print_only } => run_inspect(&config_dir, print_only, json_out).await,
        Command::Logs { follow, lines } => run_logs(&config_dir, follow, lines).await,
        Command::Status => run_status(cli.profile.as_deref(), &config_dir, json_out).await,
        Command::Auth { action } => match action {
            AuthAction::Login(args) => {
                run_login(args, cli.profile.as_deref(), &config_dir, json_out).await
            }
            AuthAction::Logout { all } => {
                run_logout(cli.profile.as_deref(), all, &config_dir, json_out).await
            }
            AuthAction::Whoami => run_whoami(cli.profile.as_deref(), &config_dir, json_out).await,
            AuthAction::Token { action } => {
                run_token_action(action, cli.profile.as_deref(), &config_dir, json_out)
            }
        },
        Command::Profile { action } => {
            run_profile_action(action, cli.profile.as_deref(), &config_dir, json_out).await
        }
        Command::Workspace { action } => {
            run_workspace_action(action, cli.profile.as_deref(), &config_dir, json_out).await
        }
        Command::Stack { action } => {
            run_stack_action(action, cli.profile.as_deref(), &config_dir, json_out).await
        }
        Command::Target { action } => run_target_action(action, &config_dir, json_out).await,
        Command::Daemon { action } => run_daemon_action(action, &config_dir, json_out).await,
        Command::Mcp(args) => run_mcp(args, cli.profile.as_deref(), &config_dir, json_out).await,
        Command::Ai { action } => run_ai_action(action, json_out),
        Command::Config { action } => {
            run_config_action(action, cli.profile.as_deref(), &config_dir, json_out).await
        }
        Command::Completion { shell } => {
            use std::io::Write;
            let mut cmd = Cli::command();
            let mut buf = Vec::new();
            clap_complete::generate(shell, &mut cmd, "telpora", &mut buf);
            let mut out = String::from_utf8_lossy(&buf).into_owned();
            match shell {
                Shell::Bash => {
                    out.push_str("complete -F _telpora -o bashdefault -o default tp\n");
                }
                Shell::Zsh => {
                    if let Some(rest) = out.strip_prefix("#compdef telpora\n") {
                        out = format!("#compdef telpora tp\n{rest}");
                    }
                    out.push_str("compdef _telpora tp\n");
                }
                Shell::Fish => {
                    out.push_str("complete -c tp -w telpora\n");
                }
                Shell::PowerShell => {
                    let mut tp_buf = Vec::new();
                    clap_complete::generate(shell, &mut cmd, "tp", &mut tp_buf);
                    out.push_str(&String::from_utf8_lossy(&tp_buf));
                }
                Shell::Elvish => {
                    out.push_str("set edit:completion:arg-completer[tp] = $edit:completion:arg-completer[telpora]\n");
                }
                _ => {}
            }
            let _ = io::stdout().write_all(out.as_bytes());
            Ok(())
        }
        Command::Update { check } => run_update(check, json_out).await,
    }
}

fn resolve_config_dir(override_dir: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(dir) = override_dir {
        return Ok(dir.to_path_buf());
    }
    let profiles_path = ProfileStore::default_path().map_err(|e| e.to_string())?;
    Ok(profiles_path
        .parent()
        .map_or_else(|| PathBuf::from(".telpora"), Path::to_path_buf))
}

fn open_keychain(config_dir: &Path) -> Keychain {
    let fallback = config_dir.join("credentials.toml");
    Keychain::with_backend(Box::new(FileFallback::new(fallback)), true)
}

fn load_store(config_dir: &Path) -> Result<ProfileStore, String> {
    ProfileStore::load(config_dir.join("profiles.toml")).map_err(|e| e.to_string())
}

fn save_store(store: &ProfileStore) -> Result<(), String> {
    store.save().map_err(|e| e.to_string())
}

fn resolve_profile<'a>(
    store: &'a ProfileStore,
    profile_override: Option<&str>,
) -> Result<&'a Profile, String> {
    match profile_override {
        Some(name) => store
            .get(name)
            .ok_or_else(|| format!("profile '{name}' not found")),
        None => store.active().ok_or_else(|| {
            "no active profile configured — run `telpora auth login --server <url>` first"
                .to_owned()
        }),
    }
}

fn read_stdin_token() -> Result<String, String> {
    let mut buf = String::new();
    io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| format!("failed reading token from stdin: {e}"))?;
    let trimmed = buf.trim().to_owned();
    if trimmed.is_empty() {
        return Err("stdin token was empty".to_owned());
    }
    Ok(trimmed)
}

async fn run_share(
    args: ShareArgs,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;

    let resolved_target = match args.target.clone() {
        Some(t) => t,
        None => {
            if let Some(detected) = detect_cwd_target(&cwd) {
                if !json_out {
                    eprintln!("Auto-detected {}", detected.summary());
                }
                detected.target_str()
            } else {
                let servers = detect_local_servers(Duration::from_millis(250)).await;
                if let Some(first) = servers.first() {
                    if !json_out {
                        eprintln!(
                            "Auto-detected local server on port {} ({})",
                            first.port,
                            first.hint.as_deref().unwrap_or("http")
                        );
                    }
                    first.addr.to_string()
                } else {
                    return Err(
                        "no local server or project detected — pass a port, URL, or folder (e.g. `telpora share 3000`)"
                            .to_owned(),
                    );
                }
            }
        }
    };

    let policy = TunnelPolicyConfig {
        allow_cidrs: args.allow_ip.clone(),
        deny_cidrs: args.deny_ip.clone(),
        allow_presets: args.allow_preset.clone(),
        basic_auth: args.basic_auth.clone(),
        bearer_token: args.bearer_token.clone(),
        email_auth: args.email_auth.clone(),
        verify_webhook: args.verify_webhook.clone(),
        rate_limit_rpm: args.rate_limit,
        max_payload_bytes: args.max_body,
    };

    if args.standalone {
        return run_standalone_http(
            &resolved_target,
            &args,
            &policy,
            profile_override,
            config_dir,
        )
        .await;
    }

    let daemon = DaemonClient::ensure_running_in(config_dir, None).await?;
    let maybe_dir = PathBuf::from(&resolved_target);
    let is_plain_port = resolved_target.chars().all(|c| c.is_ascii_digit());
    let apply_saved = !args.no_saved;

    let snap = if !is_plain_port && maybe_dir.is_dir() {
        let abs = telpora_client::clean_canonical(maybe_dir);
        let abs_str = abs.display().to_string();
        if apply_saved && !json_out {
            print_saved_target_notice(
                &daemon,
                telpora_client::targets::TargetKind::Static,
                &abs_str,
            )
            .await;
        }
        let save_static = !args.no_saved;
        let snap = daemon
            .tunnels_start_static(&StartStaticFolderRequest {
                profile: profile_override.map(str::to_owned),
                name: None,
                folder_path: abs_str.clone(),
                subdomain: args.subdomain.clone(),
                domain: args.domain.clone(),
                region: args.region.clone(),
                edge_url: None,
                spa: args.spa,
                dir_listing: args.dir_listing,
                prevent_cors: args.prevent_cors,
                policy,
                origin: TunnelOrigin::User,
                ttl_secs: None,
                apply_saved,
                save_target: save_static,
                saved_target_id: None,
                secret_updates: telpora_client::targets::TargetSecretUpdates::default(),
                override_prevent_cors: args.no_prevent_cors.then_some(false),
                override_spa: args.no_spa.then_some(false),
                override_dir_listing: args.no_dir_listing.then_some(false),
                proxy: args.proxy.to_override()?,
            })
            .await?;
        if save_static && !json_out {
            eprintln!("Remembered static folder target '{abs_str}' for future runs.");
        }
        snap
    } else if telpora_client::looks_like_filesystem_path(&resolved_target) {
        return Err(format!(
            "static directory '{}' does not exist",
            maybe_dir.display()
        ));
    } else {
        if apply_saved && !json_out {
            print_saved_target_notice(
                &daemon,
                telpora_client::targets::TargetKind::Http,
                &resolved_target,
            )
            .await;
        }
        let spinner = ui::Spinner::start("Opening tunnel...", json_out);
        let snap = daemon
            .tunnels_start_http(&StartHttpTunnelRequest {
                profile: profile_override.map(str::to_owned),
                name: None,
                target: resolved_target,
                subdomain: args.subdomain.clone(),
                domain: args.domain.clone(),
                region: args.region.clone(),
                edge_url: None,
                routes: args.routes.clone(),
                host_header: args.host_header.clone(),
                request_headers: args.request_headers.clone(),
                response_headers: args.response_headers.clone(),
                prevent_cors: args.prevent_cors,
                no_vite: args.no_vite,
                cwd: Some(cwd.display().to_string()),
                no_inbox_replay: args.no_inbox_replay,
                policy,
                origin: TunnelOrigin::User,
                ttl_secs: None,
                apply_saved,
                save_target: args.save,
                source: None,
                saved_target_id: None,
                secret_updates: telpora_client::targets::TargetSecretUpdates::default(),
                override_prevent_cors: args.no_prevent_cors.then_some(false),
                proxy: args.proxy.to_override()?,
            })
            .await?;
        spinner.finish_and_clear();
        snap
    };

    print_tunnel_started(&daemon, &snap, args.qr, args.detach, json_out).await?;
    if args.copy
        && let Some(url) = snap.public_urls.first()
    {
        match ui::copy_to_clipboard(url) {
            Ok(()) if !json_out => ui::success(&format!("Copied {url} to clipboard.")),
            Ok(()) => {}
            Err(err) if !json_out => ui::warn(&format!("Could not copy URL to clipboard: {err}")),
            Err(_) => {}
        }
    }
    if !args.detach {
        stream_foreground_tunnel(&daemon, &snap).await;
    }
    Ok(())
}

async fn run_tcp(
    args: TcpArgs,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    if args.standalone {
        return run_standalone_tcp(&args, profile_override, config_dir).await;
    }

    let daemon = DaemonClient::ensure_running_in(config_dir, None).await?;
    let apply_saved = !args.no_saved;
    if apply_saved && !json_out {
        print_saved_target_notice(
            &daemon,
            telpora_client::targets::TargetKind::Tcp,
            &args.target,
        )
        .await;
    }
    let spinner = ui::Spinner::start("Opening TCP tunnel...", json_out);
    let snap = daemon
        .tunnels_start_tcp(&StartTcpTunnelRequest {
            profile: profile_override.map(str::to_owned),
            name: None,
            target: args.target,
            remote_port: args.remote_port,
            region: args.region,
            edge_url: None,
            allow_cidrs: args.allow_ip,
            deny_cidrs: args.deny_ip,
            origin: TunnelOrigin::User,
            ttl_secs: None,
            apply_saved,
            save_target: args.save,
            saved_target_id: None,
        })
        .await?;
    spinner.finish_and_clear();

    print_tunnel_started(&daemon, &snap, false, args.detach, json_out).await?;
    if !args.detach {
        stream_foreground_tunnel(&daemon, &snap).await;
    }
    Ok(())
}

async fn run_up(
    args: UpArgs,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let config = ProjectConfig::load(&args.config).map_err(|e| e.to_string())?;
    let canonical_file_path = telpora_client::clean_canonical(args.config.clone());
    let base_dir = canonical_file_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.display().to_string())
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|d| telpora_client::clean_canonical(d).display().to_string())
        });
    let name = config.name.clone().unwrap_or_else(|| {
        args.config
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("stack")
            .to_owned()
    });

    let canonical_file = canonical_file_path.display().to_string();

    let daemon = DaemonClient::ensure_running_in(config_dir, None).await?;
    let snap = daemon
        .tunnels_start_stack(&StartStackRequest {
            name,
            stack_id: None,
            profile: profile_override
                .map(str::to_owned)
                .or(config.profile.clone()),
            config,
            base_dir,
            file_path: Some(canonical_file),
            edge_url: None,
            no_inbox_replay: args.no_inbox_replay,
            proxy_override: args.proxy.to_override()?,
        })
        .await?;

    print_tunnel_started(&daemon, &snap, false, args.detach, json_out).await?;
    if !args.detach {
        stream_foreground_tunnel(&daemon, &snap).await;
    }
    Ok(())
}

async fn print_tunnel_started(
    daemon: &DaemonClient,
    snap: &ManagedTunnelSnapshot,
    show_qr: bool,
    detached: bool,
    json_out: bool,
) -> Result<(), String> {
    let inspector_url = daemon.health().await.ok().and_then(|h| h.inspector_url);
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "tunnel": snap,
                "inspector_url": inspector_url,
                "detached": detached,
            }))
            .map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    ui::print_tunnel_card(snap, inspector_url.as_deref(), detached);
    if show_qr
        && let Some(url) = snap.public_urls.first()
        && let Ok(qr) = render_qr_terminal(url)
    {
        println!("\n{qr}");
    }
    Ok(())
}

async fn resolve_active_tunnel(
    daemon: &DaemonClient,
    target: Option<String>,
    json_out: bool,
    cmd_name: &str,
) -> Result<ManagedTunnelSnapshot, String> {
    let tunnels = daemon.tunnels_list().await?;
    if tunnels.is_empty() {
        return Err("no active tunnels — start one with `telpora share <target>`".to_owned());
    }

    match target {
        Some(raw_query) => {
            let q = raw_query.trim().to_ascii_lowercase();
            tunnels
                .into_iter()
                .find(|t| {
                    t.id.eq_ignore_ascii_case(&q)
                        || t.name.eq_ignore_ascii_case(&q)
                        || t.scope_key.eq_ignore_ascii_case(&q)
                        || t.public_urls
                            .iter()
                            .any(|u| u.to_ascii_lowercase().contains(&q))
                })
                .ok_or_else(|| {
                    format!(
                        "no active tunnel matched '{raw_query}' (run `telpora ls` to list active tunnels)"
                    )
                })
        }
        None if tunnels.len() == 1 => Ok(tunnels.into_iter().next().unwrap()),
        None => {
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&tunnels).map_err(|e| e.to_string())?
                );
            } else {
                let mut table =
                    ui::Table::new(&["ID", "Profile", "Kind", "Status", "Target", "Public URL(s)"]);
                for t in &tunnels {
                    let urls = if t.public_urls.is_empty() {
                        "-".to_owned()
                    } else {
                        t.public_urls
                            .iter()
                            .map(|u| ui::link(u))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    table.add_row(vec![
                        t.id.clone(),
                        t.profile.clone(),
                        t.kind.clone(),
                        ui::status_badge(&t.status),
                        t.local_target.clone(),
                        urls,
                    ]);
                }
                table.print();
            }
            Err(format!(
                "multiple active tunnels — pass a target: `telpora {cmd_name} <id|name|url>`"
            ))
        }
    }
}

async fn run_attach(
    target: Option<String>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let Some(daemon) = DaemonClient::try_connect_in(config_dir).await? else {
        return Err("telporad is not running — no active tunnels to attach to".to_owned());
    };
    let snap = resolve_active_tunnel(&daemon, target, json_out, "attach").await?;

    let inspector_url = daemon.health().await.ok().and_then(|h| h.inspector_url);
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "tunnel": snap,
                "inspector_url": inspector_url,
                "attached": true,
            }))
            .map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    ui::print_tunnel_card_attached(&snap, inspector_url.as_deref());
    stream_tunnel_events(&daemon, &snap, false).await;
    Ok(())
}

async fn run_open(target: Option<String>, config_dir: &Path, json_out: bool) -> Result<(), String> {
    let Some(daemon) = DaemonClient::try_connect_in(config_dir).await? else {
        return Err("telporad is not running — no active tunnels to open".to_owned());
    };
    let snap = resolve_active_tunnel(&daemon, target, json_out, "open").await?;
    let url = snap
        .public_urls
        .first()
        .ok_or_else(|| format!("tunnel '{}' has no public URL", snap.id))?;

    ui::open_in_browser(url);
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "id": snap.id,
                "url": url,
                "opened": true,
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        ui::success(&format!("Opened {}", ui::link(url)));
    }
    Ok(())
}

async fn run_url(target: Option<String>, config_dir: &Path, json_out: bool) -> Result<(), String> {
    let Some(daemon) = DaemonClient::try_connect_in(config_dir).await? else {
        return Err("telporad is not running — no active tunnels".to_owned());
    };
    let snap = resolve_active_tunnel(&daemon, target, json_out, "url").await?;
    let url = snap
        .public_urls
        .first()
        .ok_or_else(|| format!("tunnel '{}' has no public URL", snap.id))?;

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "id": snap.id,
                "url": url,
                "urls": snap.public_urls,
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!("{url}");
    }
    Ok(())
}

async fn run_replay(
    entry_id: Option<String>,
    last_5xx: bool,
    target_override: Option<String>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let Some(daemon) = DaemonClient::try_connect_in(config_dir).await? else {
        return Err("telporad is not running — no captured traffic to replay".to_owned());
    };

    let resolved_id = match entry_id {
        Some(raw) => raw
            .trim()
            .parse::<uuid::Uuid>()
            .map_err(|_| format!("invalid entry UUID '{raw}'"))?,
        None => {
            let entries = daemon
                .inspector_list(&telpora_client::inspector::EntryFilter {
                    limit: Some(50),
                    ..Default::default()
                })
                .await?;
            let matched = if last_5xx {
                entries.into_iter().find(|e| e.status >= 500)
            } else {
                entries.into_iter().next()
            };
            matched.map(|e| e.id).ok_or_else(|| {
                if last_5xx {
                    "no 5xx requests found in recent Inspector history".to_owned()
                } else {
                    "no captured requests found in Inspector history".to_owned()
                }
            })?
        }
    };

    let spinner = ui::Spinner::start("Replaying request...", json_out);
    let replayed = daemon
        .inspector_replay(resolved_id, target_override.as_deref())
        .await?;
    spinner.finish_and_clear();

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&replayed).map_err(|e| e.to_string())?
        );
    } else {
        ui::success(&format!(
            "Replayed {} {} (entry {})",
            replayed.method, replayed.path, resolved_id
        ));
        let provider = replayed
            .decoded_webhook
            .as_ref()
            .map(|w| w.provider.as_str());
        ui::print_request_line(
            replayed.status,
            &replayed.method,
            &replayed.path,
            replayed.duration_ms,
            provider,
        );
    }
    Ok(())
}

async fn stream_foreground_tunnel(daemon: &DaemonClient, snap: &ManagedTunnelSnapshot) {
    stream_tunnel_events(daemon, snap, true).await;
}

async fn stream_tunnel_events(
    daemon: &DaemonClient,
    snap: &ManagedTunnelSnapshot,
    stop_on_ctrl_c: bool,
) {
    let scope = snap.scope_key.clone();
    let tunnel_id = snap.id.clone();
    let mut stopped_externally = false;

    if let Ok(mut rx) = daemon.subscribe_events().await {
        loop {
            tokio::select! {
                () = telpora_client::shutdown_signal() => break,
                maybe_evt = rx.recv() => {
                    let Some(evt) = maybe_evt else {
                        println!();
                        ui::warn("Lost connection to telporad.");
                        stopped_externally = true;
                        break;
                    };
                    match evt {
                        DaemonEvent::Inspector(InspectorEvent::EntryRecorded { entry })
                            if entry.effective_scope() == scope || entry.route_id == tunnel_id =>
                        {
                            let provider = entry
                                .decoded_webhook
                                .as_ref()
                                .map(|w| w.provider.as_str());
                            ui::print_request_line(
                                entry.status,
                                &entry.method,
                                &entry.path,
                                entry.duration_ms,
                                provider,
                            );
                        }
                        DaemonEvent::Tunnel(TunnelManagerEvent::ProxyWarning(w))
                            if w.tunnel_id == tunnel_id || w.tunnel_id.starts_with("stack:") =>
                        {
                            ui::print_proxy_warning(
                                &w.title,
                                &w.sample_url,
                                &w.file_hint,
                                &w.fix_snippet,
                                &w.dismiss_key,
                            );
                        }
                        DaemonEvent::Tunnel(TunnelManagerEvent::Disconnected { id, reason, .. })
                            if id == tunnel_id =>
                        {
                            println!();
                            ui::info(&format!("Tunnel {tunnel_id} disconnected ({reason})."));
                            stopped_externally = true;
                            break;
                        }
                        DaemonEvent::Tunnel(TunnelManagerEvent::Error { id, message, .. })
                            if id == tunnel_id =>
                        {
                            println!();
                            ui::error(&format!("Tunnel {tunnel_id} closed with error: {message}"));
                            stopped_externally = true;
                            break;
                        }
                        DaemonEvent::Tunnel(TunnelManagerEvent::Updated { tunnels })
                            if !tunnels.iter().any(|t| t.id == tunnel_id) =>
                        {
                            println!();
                            ui::info(&format!("Tunnel {tunnel_id} stopped."));
                            stopped_externally = true;
                            break;
                        }
                        DaemonEvent::Shutdown => {
                            println!();
                            ui::warn("Telpora daemon stopped.");
                            stopped_externally = true;
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
    } else {
        telpora_client::shutdown_signal().await;
    }

    if !stopped_externally {
        if stop_on_ctrl_c {
            let _ = daemon.tunnels_stop(&tunnel_id).await;
            println!();
            ui::success(&format!("Stopped tunnel {tunnel_id}."));
        } else {
            println!();
            ui::info(&format!(
                "Detached from tunnel {tunnel_id} (still running in background)."
            ));
        }
    }
}

async fn resolve_fresh_interactive_token(
    profile: &Profile,
    config_dir: &Path,
) -> Result<String, String> {
    let kc = open_keychain(config_dir);
    let coordinator = telpora_client::daemon::refresh::TokenRefreshCoordinator::new();
    coordinator
        .resolve_fresh_token(profile, &kc, TokenSlot::Interactive)
        .await
        .map_err(|e| {
            format!(
                "no valid interactive token for profile '{}': {e}",
                profile.name
            )
        })
}

async fn run_standalone_http(
    target: &str,
    args: &ShareArgs,
    policy_cfg: &TunnelPolicyConfig,
    profile_override: Option<&str>,
    config_dir: &Path,
) -> Result<(), String> {
    let store = load_store(config_dir)?;
    let profile = resolve_profile(&store, profile_override)?;
    let token = resolve_fresh_interactive_token(profile, config_dir).await?;

    let edge_ws_url = profile.websocket_connect_url().map_err(|e| e.to_string())?;
    let maybe_dir = PathBuf::from(target);
    let is_plain_port = target.chars().all(|c| c.is_ascii_digit());
    let (_static_guard, effective_target) = if !is_plain_port && maybe_dir.is_dir() {
        let srv = telpora_client::static_server::start_static_server(
            telpora_client::static_server::StaticServerOptions {
                root: telpora_client::clean_canonical(maybe_dir),
                spa: args.spa,
                dir_listing: args.dir_listing,
            },
        )
        .await
        .map_err(|e| format!("failed starting static server: {e}"))?;
        let url = srv.local_url();
        (Some(srv), url)
    } else if telpora_client::looks_like_filesystem_path(target) {
        return Err(format!("static directory '{target}' does not exist"));
    } else {
        (None, target.to_owned())
    };

    let host_mode = HostHeaderMode::parse(args.host_header.as_deref());
    let explicit_host_header = args
        .host_header
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let proxy_cfg = ProxyConfig::default().apply_override(&args.proxy.to_override()?);
    let req_headers: Vec<(String, String)> = args
        .request_headers
        .iter()
        .map(|h| telpora_client::tunnel::forwarder::parse_header_pair(h))
        .collect::<Result<Vec<_>, _>>()?;
    let resp_headers: Vec<(String, String)> = args
        .response_headers
        .iter()
        .map(|h| telpora_client::tunnel::forwarder::parse_header_pair(h))
        .collect::<Result<Vec<_>, _>>()?;
    let mut parsed_local = LocalTarget::parse_with_proxy(
        &effective_target,
        host_mode.clone(),
        explicit_host_header,
        req_headers,
        resp_headers,
        args.prevent_cors,
        proxy_cfg.clone(),
    )?;
    parsed_local.probe_local_https_if_auto().await;
    if parsed_local.local_https_detected {
        println!("Sharing {} (local HTTPS detected)", parsed_local.base_url());
    }
    if let Some(ref fallback) = parsed_local.local_https_fallback_reason {
        eprintln!("Warning: {fallback}");
    }
    let local_target = std::sync::Arc::new(parsed_local);
    let local_display = local_target.base_url();
    let target_addr = local_target.connect_addr();

    let inspector = if args.no_inspector {
        None
    } else {
        let insp = Inspector::new(DEFAULT_INSPECTOR_CAPACITY);
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), args.inspector_port);
        if let Ok(listener) = TcpListener::bind(addr).await {
            let bound = listener.local_addr().map_err(|e| e.to_string())?;
            let router = inspector_router(&insp, Some(local_display.clone()));
            tokio::spawn(async move {
                let _ = axum::serve(listener, router).await;
            });
            println!("Standalone Inspector: http://{bound}");
        }
        Some(insp)
    };

    let route_policy = policy_cfg.to_public_policy().map_err(|e| e.to_string())?;
    let route_extra = policy_cfg.to_cloud_extra_json(!args.no_inbox_replay);
    let mut path_routes = Vec::new();
    for raw_route in &args.routes {
        let (prefix, route_target) =
            telpora_client::tunnel::forwarder::parse_route_pair(raw_route)?;
        let parsed = std::sync::Arc::new(LocalTarget::parse_with_options(
            &route_target,
            host_mode.clone(),
            Vec::new(),
            Vec::new(),
            args.prevent_cors,
        )?);
        path_routes.push(telpora_client::tunnel::forwarder::LocalPathRoute {
            prefix,
            target: parsed,
        });
    }
    let mut routing = std::collections::HashMap::new();
    routing.insert(
        "http_0".to_owned(),
        telpora_client::tunnel::forwarder::TunnelRouteTable {
            scope_key: "http_0".to_owned(),
            default_target: std::sync::Arc::clone(&local_target),
            path_routes,
            tunnel_id: "http_0".to_owned(),
            cwd: std::env::current_dir()
                .ok()
                .map(|d| d.display().to_string()),
            warning_sink: None,
        },
    );
    let handle = telpora_client::tunnel::connect_with_routing(
        TunnelConfig {
            edge_ws_url,
            token,
            token_provider: None,
            workspace_id: profile.workspace_id,
            client_version: telpora_client::BUILD_VERSION.to_owned(),
            requested_region: args
                .region
                .clone()
                .or_else(|| profile.default_region.clone()),
            routes: vec![RouteRequest {
                id: "http_0".to_owned(),
                kind: RouteKind::Http,
                subdomain: args.subdomain.clone(),
                domain: args.domain.clone(),
                port: None,
                target: target_addr,
                policy: route_policy,
                extra: route_extra,
            }],
            reconnect: ReconnectPolicy::default(),
            inspector,
        },
        routing,
    )
    .await
    .map_err(|e| e.to_string())?;

    let mut printed_qr = false;
    if let Some(grant) = handle.current_grant() {
        for route in &grant.routes {
            if let Some(ref host) = route.host {
                let url = format!("https://{host}");
                println!("Forwarding  {url}  ->  {local_display}");
                if args.qr
                    && !printed_qr
                    && let Ok(qr) = render_qr_terminal(&url)
                {
                    printed_qr = true;
                    println!("\n{qr}");
                }
            }
        }
    }

    let mut events = handle.subscribe();
    loop {
        tokio::select! {
            () = telpora_client::shutdown_signal() => break,
            ev = events.recv() => {
                match ev {
                    Ok(TunnelEvent::Connected(grant)) => {
                        for route in &grant.routes {
                            if let Some(ref host) = route.host {
                                let url = format!("https://{host}");
                                println!("Forwarding  {url}  ->  {local_display}");
                                if args.qr && !printed_qr && let Ok(qr) = render_qr_terminal(&url) {
                                    printed_qr = true;
                                    println!("\n{qr}");
                                }
                            }
                        }
                    }
                    Ok(TunnelEvent::Shutdown(reason)) => {
                        println!("\nTunnel disconnected ({reason}).");
                        break;
                    }
                    Ok(TunnelEvent::Rejected(rej)) => {
                        eprintln!("\nTunnel rejected ({:?}): {}", rej.code, rej.message);
                        break;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                }
            }
        }
    }
    handle.shutdown();
    Ok(())
}

async fn run_standalone_tcp(
    args: &TcpArgs,
    profile_override: Option<&str>,
    config_dir: &Path,
) -> Result<(), String> {
    let store = load_store(config_dir)?;
    let profile = resolve_profile(&store, profile_override)?;
    let kc = open_keychain(config_dir);
    let coordinator = telpora_client::daemon::refresh::TokenRefreshCoordinator::new();
    let token = coordinator
        .resolve_fresh_token(profile, &kc, TokenSlot::Interactive)
        .await
        .map_err(|e| format!("no active session for '{}': {e}", profile.name))?;

    let edge_ws_url = profile.websocket_connect_url().map_err(|e| e.to_string())?;
    let local_target = std::sync::Arc::new(LocalTarget::parse(&args.target, false)?);
    let target_addr = local_target.connect_addr();

    let policy_cfg = TunnelPolicyConfig {
        allow_cidrs: args.allow_ip.clone(),
        deny_cidrs: args.deny_ip.clone(),
        ..Default::default()
    };
    let route_policy = policy_cfg.to_public_policy().map_err(|e| e.to_string())?;
    let mut routing = std::collections::HashMap::new();
    routing.insert(
        "tcp_0".to_owned(),
        telpora_client::tunnel::forwarder::TunnelRouteTable::single("tcp_0", local_target),
    );

    let handle = telpora_client::tunnel::connect_with_routing(
        TunnelConfig {
            edge_ws_url,
            token,
            token_provider: None,
            workspace_id: profile.workspace_id,
            client_version: telpora_client::BUILD_VERSION.to_owned(),
            requested_region: args
                .region
                .clone()
                .or_else(|| profile.default_region.clone()),
            routes: vec![RouteRequest {
                id: "tcp_0".to_owned(),
                kind: RouteKind::Tcp,
                subdomain: None,
                domain: None,
                port: args.remote_port,
                target: target_addr.clone(),
                policy: route_policy,
                extra: None,
            }],
            reconnect: ReconnectPolicy::default(),
            inspector: None,
        },
        routing,
    )
    .await
    .map_err(|e| e.to_string())?;

    let edge_host = profile_host_domain(&profile.server_url);

    if let Some(grant) = handle.current_grant() {
        for route in &grant.routes {
            if let Some(port) = route.port {
                println!(
                    "Forwarding  tcp://{}:{port}  ->  {target_addr}",
                    route.host.as_deref().unwrap_or(&edge_host)
                );
            }
        }
    }

    let mut events = handle.subscribe();
    loop {
        tokio::select! {
            () = telpora_client::shutdown_signal() => break,
            ev = events.recv() => {
                match ev {
                    Ok(TunnelEvent::Connected(grant)) => {
                        for route in &grant.routes {
                            if let Some(port) = route.port {
                                println!(
                                    "Forwarding  tcp://{}:{port}  ->  {target_addr}",
                                    route.host.as_deref().unwrap_or(&edge_host)
                                );
                            }
                        }
                    }
                    Ok(TunnelEvent::Shutdown(reason)) => {
                        println!("\nTunnel disconnected ({reason}).");
                        break;
                    }
                    Ok(TunnelEvent::Rejected(rej)) => {
                        eprintln!("\nTunnel rejected ({:?}): {}", rej.code, rej.message);
                        break;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                }
            }
        }
    }
    handle.shutdown();
    Ok(())
}

async fn run_login(
    args: LoginArgs,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let mut store = load_store(config_dir)?;
    let profile_name = args
        .name
        .as_deref()
        .or(profile_override)
        .or_else(|| store.active_name())
        .unwrap_or("cloud")
        .to_owned();

    let server_url = match args.server {
        Some(url) => url,
        None => store
            .get(&profile_name)
            .map(|p| p.server_url.clone())
            .unwrap_or_else(telpora_client::oauth::default_cloud_url),
    };

    let client = DiscoveryClient::new().map_err(|e| e.to_string())?;
    let caps = client.capabilities(&server_url).await.ok();
    let edition = caps.as_ref().map_or(Edition::Cloud, |c| c.edition);

    let direct_token = if args.stdin {
        Some(read_stdin_token()?)
    } else {
        args.token
    };

    let normalized_target = telpora_client::profile::normalize_server_url(&server_url)
        .unwrap_or_else(|_| server_url.clone());
    let existing_same_server = store
        .get(&profile_name)
        .filter(|p| p.server_url == normalized_target);
    let profile = Profile::new(
        &profile_name,
        &server_url,
        edition,
        existing_same_server.and_then(|p| p.workspace_id),
        existing_same_server
            .and_then(|p| p.default_region.clone())
            .or_else(|| {
                if edition == Edition::Cloud {
                    Some("auto".to_owned())
                } else {
                    None
                }
            }),
    )
    .map_err(|e| e.to_string())?;

    let kc = open_keychain(config_dir);
    let slot = if args.mcp {
        TokenSlot::Mcp
    } else {
        TokenSlot::Interactive
    };

    match direct_token {
        Some(tok) => {
            kc.store_token(&profile, slot, &tok)
                .map_err(|e| e.to_string())?;
        }
        None if args.device || args.mcp => {
            let scopes = if args.mcp {
                Some(vec![
                    "tunnel:http".to_owned(),
                    "inspector:read".to_owned(),
                    "inspector:replay".to_owned(),
                    "tunnels:read".to_owned(),
                ])
            } else {
                None
            };
            let code = client
                .start_device_flow(&server_url, Some("telpora-cli"), scopes)
                .await
                .map_err(|e| format!("device login failed: {e}"))?;

            eprintln!("Open this URL in your browser to authorize Telpora:");
            eprintln!(
                "  {}",
                code.verification_uri_complete
                    .as_deref()
                    .unwrap_or(&code.verification_uri)
            );
            eprintln!("  Code: {}", code.user_code);
            let approved = client
                .poll_device_flow(
                    &server_url,
                    &code.device_code,
                    Duration::from_secs(code.interval.max(2)),
                    Duration::from_secs(u64::try_from(code.expires_in.max(60)).unwrap_or(300)),
                )
                .await
                .map_err(|e| format!("device authorization did not complete: {e}"))?;
            kc.store_token(&profile, slot, &approved.access_token)
                .map_err(|e| e.to_string())?;
        }
        None => {
            let cancel = telpora_client::oauth::CancellationToken::new();
            let device_label =
                telpora_client::os_hostname().unwrap_or_else(|| "Telpora CLI".to_owned());
            let bundle = telpora_client::oauth::run_oauth_loopback_login(
                &server_url,
                telpora_client::oauth::OAUTH_CLIENT_CLI,
                Some(&device_label),
                cancel,
                |auth_url| {
                    eprintln!("Opening browser to sign in to Telpora:");
                    eprintln!("  {auth_url}");
                    let _ = open_browser_url(auth_url);
                    Ok(())
                },
            )
            .await
            .map_err(|e| format!("browser login failed: {e}"))?;
            kc.store_bundle(&profile, &bundle)
                .map_err(|e| e.to_string())?;
        }
    }

    store.upsert(profile.clone()).map_err(|e| e.to_string())?;
    store.set_active(&profile.name).map_err(|e| e.to_string())?;
    save_store(&store)?;

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "profile": profile.name,
                "server_url": profile.server_url,
                "edition": profile.edition,
                "slot": if args.mcp { "mcp" } else { "interactive" },
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!("Signed in to '{}' ({}).", profile.name, profile.server_url);
    }
    Ok(())
}

async fn run_workspace_action(
    action: WorkspaceAction,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let mut store = load_store(config_dir)?;
    let profile = resolve_profile(&store, profile_override)?.clone();
    if profile.edition != Edition::Cloud {
        return Err("Workspaces are only available on Telpora Cloud connections.".to_owned());
    }
    let kc = open_keychain(config_dir);
    let refresh = telpora_client::daemon::refresh::TokenRefreshCoordinator::new();
    let token = refresh
        .resolve_fresh_token(&profile, &kc, TokenSlot::Interactive)
        .await
        .map_err(|e| e.to_string())?;
    let api = telpora_client::api_client::ControlPlaneApi::new(&profile.server_url, token)
        .with_workspace(profile.workspace_id);
    let workspaces = api.list_workspaces().await?;

    match action {
        WorkspaceAction::List => {
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "active_workspace_id": profile.workspace_id,
                        "workspaces": workspaces,
                    }))
                    .map_err(|e| e.to_string())?
                );
                return Ok(());
            }
            for ws in &workspaces {
                let marker = if profile.workspace_id.map(|u| u.to_string()).as_deref()
                    == Some(ws.id.as_str())
                {
                    "*"
                } else {
                    " "
                };
                println!("{marker} {:20} {:24} ({})", ws.slug, ws.name, ws.plan);
            }
            Ok(())
        }
        WorkspaceAction::Use { workspace } => {
            let needle = workspace.trim().to_ascii_lowercase();
            let found = workspaces
                .iter()
                .find(|w| {
                    w.id.eq_ignore_ascii_case(&needle) || w.slug.to_ascii_lowercase() == needle
                })
                .ok_or_else(|| format!("Workspace '{workspace}' not found."))?;
            let ws_uuid = uuid::Uuid::parse_str(&found.id).map_err(|e| e.to_string())?;
            let mut updated = profile;
            updated.workspace_id = Some(ws_uuid);
            store.upsert(updated).map_err(|e| e.to_string())?;
            save_store(&store)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "workspace": found }))
                        .map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Switched active workspace to {} ({}).",
                    found.name, found.slug
                );
            }
            Ok(())
        }
    }
}

fn open_browser_url(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open").arg(url).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // `rundll32 url.dll,FileProtocolHandler` avoids `cmd /C start` splitting URLs on `&`.
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        Ok(())
    }
}

async fn run_logout(
    profile_override: Option<&str>,
    all: bool,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let mut store = load_store(config_dir)?;
    let kc = open_keychain(config_dir);
    let daemon = DaemonClient::try_connect_in(config_dir)
        .await
        .ok()
        .flatten();

    if all {
        let names: Vec<String> = store.list().iter().map(|p| p.name.clone()).collect();
        let mut any_local_removed = false;
        for name in names {
            if let Some(ref d) = daemon
                && d.profiles_logout(&name).await.is_ok()
            {
                store.remove(&name);
                continue;
            }
            if let Some(p) = store.get(&name).cloned() {
                if let Ok(Some(bundle)) = kc.resolve_bundle(&p, &p.server_url) {
                    let target = bundle
                        .refresh_token
                        .as_deref()
                        .unwrap_or(&bundle.access_token);
                    telpora_client::oauth::revoke_oauth_token(&p.server_url, target).await;
                }
                if let Ok(Some(mcp)) = kc.resolve_token(&p, TokenSlot::Mcp, &p.server_url) {
                    telpora_client::oauth::revoke_oauth_token(&p.server_url, &mcp).await;
                }
                let _ = kc.delete_token(&p, TokenSlot::Interactive);
                let _ = kc.delete_token(&p, TokenSlot::Mcp);
                store.remove(&p.name);
                any_local_removed = true;
            }
        }
        if any_local_removed || daemon.is_none() {
            save_store(&store)?;
        }
        if json_out {
            println!("{}", json!({ "logged_out_all": true }));
        } else {
            println!("Signed out of all connections.");
        }
        return Ok(());
    }

    let profile = resolve_profile(&store, profile_override)?.clone();
    if let Some(ref d) = daemon {
        d.profiles_logout(&profile.name).await?;
    } else {
        if let Ok(Some(bundle)) = kc.resolve_bundle(&profile, &profile.server_url) {
            let target = bundle
                .refresh_token
                .as_deref()
                .unwrap_or(&bundle.access_token);
            telpora_client::oauth::revoke_oauth_token(&profile.server_url, target).await;
        }
        if let Ok(Some(mcp)) = kc.resolve_token(&profile, TokenSlot::Mcp, &profile.server_url) {
            telpora_client::oauth::revoke_oauth_token(&profile.server_url, &mcp).await;
        }
        let _ = kc.delete_token(&profile, TokenSlot::Interactive);
        let _ = kc.delete_token(&profile, TokenSlot::Mcp);
        store.remove(&profile.name);
        save_store(&store)?;
    }

    if json_out {
        println!("{}", json!({ "logged_out": profile.name }));
    } else {
        println!("Signed out of '{}'.", profile.name);
    }
    Ok(())
}

async fn run_whoami(
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let store = load_store(config_dir)?;
    let profile = resolve_profile(&store, profile_override)?;
    let kc = open_keychain(config_dir);
    let coordinator = telpora_client::daemon::refresh::TokenRefreshCoordinator::new();
    let token = coordinator
        .resolve_fresh_token(profile, &kc, TokenSlot::Interactive)
        .await
        .map_err(|e| format!("no active session for '{}': {e}", profile.name))?;

    let client = DiscoveryClient::new().map_err(|e| e.to_string())?;
    let whoami = client
        .whoami(profile, &token)
        .await
        .map_err(|e| e.to_string())?;

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&whoami).map_err(|e| e.to_string())?
        );
    } else {
        println!("Profile:     {}", profile.name);
        println!("Server:      {}", profile.server_url);
        println!("Edition:     {:?}", whoami.edition);
        println!("Token kind:  {:?}", whoami.token_prefix);
        if !whoami.email.is_empty() {
            println!("User:        {}", whoami.email);
        }
        if let Some(ref ws) = whoami.workspace_slug {
            println!("Workspace:   {ws}");
        }
        if let Some(ref plan) = whoami.plan {
            println!("Plan:        {plan}");
        }
    }
    Ok(())
}

async fn run_status(
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let svc = telpora_client::daemon::service::service_status().ok();
    let daemon_health = match DaemonClient::try_connect_in(config_dir).await? {
        Some(client) => client.health().await.ok(),
        None => None,
    };

    let store = load_store(config_dir)?;
    let profile = resolve_profile(&store, profile_override).ok().cloned();

    let (caps, whoami) = if let Some(ref p) = profile {
        let client = DiscoveryClient::new().ok();
        let caps = match &client {
            Some(c) => c.capabilities(&p.server_url).await.ok(),
            None => None,
        };
        let kc = open_keychain(config_dir);
        let whoami = match (
            &client,
            kc.resolve_token(p, TokenSlot::Interactive, &p.server_url)
                .ok()
                .flatten(),
        ) {
            (Some(c), Some(tok)) => c.whoami(p, &tok).await.ok(),
            _ => None,
        };
        (caps, whoami)
    } else {
        (None, None)
    };

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "running": daemon_health.is_some(),
                "daemon": daemon_health,
                "service": svc,
                "profile": profile,
                "capabilities": caps,
                "whoami": whoami,
            }))
            .map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    println!("{}", ui::brand_header("status"));
    match daemon_health {
        Some(h) => {
            println!(
                "{}",
                ui::kv(
                    "Daemon",
                    &format!(
                        "{} (pid {}, uptime {}s)",
                        ui::status_badge("running"),
                        h.pid,
                        h.uptime_secs
                    )
                )
            );
            println!(
                "{}",
                ui::kv(
                    "Tunnels",
                    &format!("{} active / {} total", h.active_tunnels, h.total_tunnels)
                )
            );
            let insp = h
                .inspector_url
                .as_deref()
                .map(ui::link)
                .unwrap_or_else(|| "disabled".to_owned());
            println!("{}", ui::kv("Inspector", &insp));
            println!("{}", ui::kv("Log file", &h.log_path));
        }
        None => {
            println!(
                "{}",
                ui::kv(
                    "Daemon",
                    &format!(
                        "{} (run `telpora daemon start`)",
                        ui::status_badge("stopped")
                    )
                )
            );
        }
    }

    if let Some(s) = svc {
        println!(
            "{}",
            ui::kv(
                "OS service",
                &format!(
                    "{} ({})",
                    if s.installed {
                        "installed"
                    } else {
                        "not installed"
                    },
                    s.platform
                )
            )
        );
    }

    if let Some(p) = profile {
        println!(
            "{}",
            ui::kv("Profile", &format!("{} ({:?})", p.name, p.edition))
        );
        println!("{}", ui::kv("Server", &ui::link(&p.server_url)));
        if let Some(c) = caps {
            println!(
                "{}",
                ui::kv(
                    "Protocol",
                    &format!(
                        "v{} (reachable, min client {})",
                        c.protocol_version, c.minimum_client_version
                    )
                )
            );
        } else {
            println!("{}", ui::kv("Reachable", &ui::status_badge("offline")));
        }
        if let Some(w) = whoami {
            let ident = if !w.email.is_empty() {
                w.email
            } else {
                w.workspace_slug
                    .unwrap_or_else(|| format!("{:?}", w.token_prefix))
            };
            println!("{}", ui::kv("Identity", &ident));
        }
    } else {
        println!("{}", ui::kv("Profile", "(none — run `telpora auth login`)"));
    }
    Ok(())
}

async fn run_profile_action(
    action: ProfileAction,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    match action {
        ProfileAction::List => {
            let store = load_store(config_dir)?;
            let active = store.active_name().map(str::to_owned);
            let list = store.list();
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "active": active,
                        "profiles": list,
                    }))
                    .map_err(|e| e.to_string())?
                );
                return Ok(());
            }
            if list.is_empty() {
                println!("No profiles configured.");
                return Ok(());
            }
            for p in list {
                let marker = if active.as_deref() == Some(p.name.as_str()) {
                    "*"
                } else {
                    " "
                };
                println!("{marker} {:<16} {:<8?} {}", p.name, p.edition, p.server_url);
            }
            Ok(())
        }
        ProfileAction::Use { name } => {
            if let Some(client) = DaemonClient::try_connect_in(config_dir).await? {
                let snap = client.profiles_select(&name).await?;
                if json_out {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?
                    );
                } else {
                    println!("Switched active profile to '{name}'.");
                }
                return Ok(());
            }
            let mut store = load_store(config_dir)?;
            store.set_active(&name).map_err(|e| e.to_string())?;
            save_store(&store)?;
            if json_out {
                println!("{}", json!({ "active": name }));
            } else {
                println!("Switched active profile to '{name}'.");
            }
            Ok(())
        }
        ProfileAction::Add {
            name,
            server_url,
            edition,
            region,
        } => {
            let ed: Edition = edition.into();
            if let Some(client) = DaemonClient::try_connect_in(config_dir).await? {
                let rec = client
                    .profiles_save(&SaveProfileRequest {
                        name: name.clone(),
                        server_url,
                        edition: ed,
                        workspace_id: None,
                        default_region: region,
                    })
                    .await?;
                if json_out {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&rec).map_err(|e| e.to_string())?
                    );
                } else {
                    println!("Saved profile '{}'.", rec.name);
                }
                return Ok(());
            }
            let mut store = load_store(config_dir)?;
            let profile =
                Profile::new(&name, &server_url, ed, None, region).map_err(|e| e.to_string())?;
            let make_active = store.active_name().is_none();
            store.upsert(profile.clone()).map_err(|e| e.to_string())?;
            if make_active {
                store.set_active(&profile.name).map_err(|e| e.to_string())?;
            }
            save_store(&store)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&profile).map_err(|e| e.to_string())?
                );
            } else {
                println!("Saved profile '{}' ({}).", profile.name, profile.server_url);
            }
            Ok(())
        }
        ProfileAction::Remove { name } => {
            if let Some(client) = DaemonClient::try_connect_in(config_dir).await? {
                client.profiles_delete(&name).await?;
                if json_out {
                    println!("{}", json!({ "removed": name }));
                } else {
                    println!("Removed profile '{name}'.");
                }
                return Ok(());
            }
            let mut store = load_store(config_dir)?;
            let removed = store.remove(&name).is_some();
            save_store(&store)?;
            if !removed {
                return Err(format!("profile '{name}' not found"));
            }
            if json_out {
                println!("{}", json!({ "removed": name }));
            } else {
                println!("Removed profile '{name}'.");
            }
            Ok(())
        }
        ProfileAction::Status => {
            let store = load_store(config_dir)?;
            let p = resolve_profile(&store, profile_override)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(p).map_err(|e| e.to_string())?
                );
            } else {
                println!("Name:       {}", p.name);
                println!("Server URL: {}", p.server_url);
                println!("Edition:    {:?}", p.edition);
                if let Some(ref reg) = p.default_region {
                    println!("Region:     {reg}");
                }
                println!("Token ref:  {}", p.token_ref);
            }
            Ok(())
        }
    }
}

fn run_token_action(
    action: TokenAction,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let store = load_store(config_dir)?;
    let profile = resolve_profile(&store, profile_override)?;
    let kc = open_keychain(config_dir);

    match action {
        TokenAction::Set { token, stdin, mcp } => {
            let raw = if stdin {
                read_stdin_token()?
            } else {
                token.ok_or_else(|| "provide a token argument or pass `--stdin`".to_owned())?
            };
            let slot = if mcp {
                TokenSlot::Mcp
            } else {
                TokenSlot::Interactive
            };
            kc.store_token(profile, slot, &raw)
                .map_err(|e| e.to_string())?;
            if json_out {
                println!(
                    "{}",
                    json!({
                        "profile": profile.name,
                        "slot": if mcp { "mcp" } else { "interactive" },
                        "masked": Keychain::mask_token(&raw),
                    })
                );
            } else {
                println!(
                    "Stored {} token ({}) for profile '{}'.",
                    if mcp { "MCP" } else { "interactive" },
                    Keychain::mask_token(&raw),
                    profile.name
                );
            }
            Ok(())
        }
        TokenAction::Show { mcp } => {
            let slot = if mcp {
                TokenSlot::Mcp
            } else {
                TokenSlot::Interactive
            };
            let tok = kc
                .resolve_token(profile, slot, &profile.server_url)
                .map_err(|e| e.to_string())?;
            let masked = tok.as_deref().map(Keychain::mask_token);
            if json_out {
                println!(
                    "{}",
                    json!({
                        "profile": profile.name,
                        "slot": if mcp { "mcp" } else { "interactive" },
                        "configured": masked.is_some(),
                        "masked": masked,
                    })
                );
            } else {
                match masked {
                    Some(m) => println!("{m}"),
                    None => println!("(no token configured)"),
                }
            }
            Ok(())
        }
    }
}

async fn run_regions(
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let store = load_store(config_dir)?;
    let profile = resolve_profile(&store, profile_override)?;
    let token = resolve_fresh_interactive_token(profile, config_dir)
        .await
        .ok();

    let client = DiscoveryClient::new().map_err(|e| e.to_string())?;
    let regions = client
        .regions(&profile.server_url, token.as_deref())
        .await
        .map_err(|e| e.to_string())?;

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&regions).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    if regions.is_empty() {
        println!("No regions advertised by {}.", profile.server_url);
        return Ok(());
    }
    println!("{:<12} {:<24} {:<10} WS URL", "SLUG", "NAME", "HEALTHY");
    for r in regions {
        println!(
            "{:<12} {:<24} {:<10} {}",
            r.slug, r.name, r.healthy, r.ws_url
        );
    }
    Ok(())
}

async fn print_saved_target_notice(
    daemon: &DaemonClient,
    kind: telpora_client::targets::TargetKind,
    target: &str,
) {
    let Ok(key) = telpora_client::targets::canonical_target_key(kind, target) else {
        return;
    };
    if let Ok(list) = daemon.targets_list(Some(kind)).await
        && let Some(saved) = list.into_iter().find(|t| t.target_key == key)
    {
        let label = saved.name.as_deref().unwrap_or(&saved.target);
        let summary = saved.summary_tags();
        if summary.is_empty() {
            eprintln!("Applying saved target '{label}' ({})", saved.id);
        } else {
            eprintln!(
                "Applying saved target '{label}' ({}) [{}]",
                saved.id,
                summary.join(", ")
            );
        }
    }
}

async fn run_target_action(
    action: TargetAction,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let daemon = DaemonClient::ensure_running_in(config_dir, None).await?;
    match action {
        TargetAction::Ls { kind } => {
            let parsed_kind = match kind.as_deref() {
                Some("http") => Some(telpora_client::targets::TargetKind::Http),
                Some("static") => Some(telpora_client::targets::TargetKind::Static),
                Some("tcp") => Some(telpora_client::targets::TargetKind::Tcp),
                _ => None,
            };
            let list = daemon.targets_list(parsed_kind).await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?
                );
            } else if list.is_empty() {
                println!("No saved targets for the active profile/workspace.");
            } else {
                for t in &list {
                    let label = t.name.as_deref().unwrap_or("-");
                    let summary = t.summary_tags();
                    let extra = if summary.is_empty() {
                        String::new()
                    } else {
                        format!("  [{}]", summary.join(", "))
                    };
                    println!("{}  {:?}  {}  ({}){}", t.id, t.kind, t.target, label, extra);
                }
            }
            Ok(())
        }
        TargetAction::Show { id } => {
            let list = daemon.targets_list(None).await?;
            let found = list
                .into_iter()
                .find(|t| t.id == id || t.name.as_deref() == Some(id.as_str()) || t.target == id)
                .ok_or_else(|| format!("saved target '{id}' not found"))?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?
                );
            } else {
                println!("ID:      {}", found.id);
                println!("Kind:    {:?}", found.kind);
                println!("Target:  {}", found.target);
                if let Some(name) = &found.name {
                    println!("Name:    {name}");
                }
                if let Some(sub) = &found.subdomain {
                    println!("Subdom:  {sub}");
                }
                if let Some(dom) = &found.domain {
                    println!("Domain:  {dom}");
                }
                let summary = found.summary_tags();
                if !summary.is_empty() {
                    println!("Summary: {}", summary.join(", "));
                }
            }
            Ok(())
        }
        TargetAction::Start { id, detach, qr } => {
            let list = daemon.targets_list(None).await?;
            let resolved_id = list
                .into_iter()
                .find(|t| t.id == id || t.name.as_deref() == Some(id.as_str()) || t.target == id)
                .map(|t| t.id)
                .unwrap_or(id);
            let snap = daemon
                .targets_start(
                    &resolved_id,
                    &telpora_client::daemon::protocol::StartSavedTargetRequest::default(),
                )
                .await?;
            print_tunnel_started(&daemon, &snap, qr, detach, json_out).await?;
            if !detach {
                stream_foreground_tunnel(&daemon, &snap).await;
            }
            Ok(())
        }
        TargetAction::Rm { id } => {
            let list = daemon.targets_list(None).await?;
            let resolved_id = list
                .into_iter()
                .find(|t| t.id == id || t.name.as_deref() == Some(id.as_str()) || t.target == id)
                .map(|t| t.id)
                .unwrap_or(id);
            let removed = daemon.targets_delete(&resolved_id).await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "id": resolved_id, "deleted": removed }))
                        .map_err(|e| e.to_string())?
                );
            } else if removed {
                println!("Removed saved target {resolved_id}");
            } else {
                println!("Saved target {resolved_id} not found");
            }
            Ok(())
        }
    }
}

async fn run_config_action(
    action: ConfigAction,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    match action {
        ConfigAction::Regions => run_regions(profile_override, config_dir, json_out).await,
        ConfigAction::Decoder { action } => run_decoders_action(action, config_dir, json_out).await,
        ConfigAction::Warning { action } => run_warning_action(action, config_dir, json_out).await,
        ConfigAction::Path => {
            let paths = json!({
                "config_dir": config_dir.display().to_string(),
                "profiles": config_dir.join("profiles.toml").display().to_string(),
                "credentials": config_dir.join("credentials.toml").display().to_string(),
                "mcp_allowlist": config_dir.join("mcp-allowlist.toml").display().to_string(),
                "decoders_dir": config_dir.join("decoders").display().to_string(),
                "daemon_meta": config_dir.join("telporad.json").display().to_string(),
                "daemon_log": config_dir.join("logs").join("telporad.log").display().to_string(),
                "default_credentials_fallback": FileFallback::default_path().ok().map(|p| p.display().to_string()),
            });
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&paths).map_err(|e| e.to_string())?
                );
            } else {
                println!("Config dir:   {}", config_dir.display());
                println!(
                    "Profiles:     {}",
                    config_dir.join("profiles.toml").display()
                );
                println!("Decoders dir: {}", config_dir.join("decoders").display());
                println!(
                    "Daemon meta:  {}",
                    config_dir.join("telporad.json").display()
                );
                println!(
                    "Daemon log:   {}",
                    config_dir.join("logs").join("telporad.log").display()
                );
            }
            Ok(())
        }
        ConfigAction::Validate { file, kind } => {
            let schema_kind = match kind.as_str() {
                "stack" => telpora_client::toml_lint::TomlSchemaKind::Stack,
                "preset" => telpora_client::toml_lint::TomlSchemaKind::Preset,
                "decoder" => telpora_client::toml_lint::TomlSchemaKind::Decoder,
                other => return Err(format!("unknown schema kind '{other}'")),
            };
            let raw = std::fs::read_to_string(&file)
                .map_err(|e| format!("failed reading {}: {e}", file.display()))?;
            let diags = telpora_client::toml_lint::validate_toml(schema_kind, &raw);
            let error_count = diags
                .iter()
                .filter(|d| d.severity == telpora_client::toml_lint::TomlSeverity::Error)
                .count();
            let warning_count = diags
                .iter()
                .filter(|d| d.severity == telpora_client::toml_lint::TomlSeverity::Warning)
                .count();

            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "file": file.display().to_string(),
                        "kind": kind,
                        "valid": error_count == 0,
                        "error_count": error_count,
                        "warning_count": warning_count,
                        "diagnostics": diags,
                    }))
                    .map_err(|e| e.to_string())?
                );
            } else if diags.is_empty() {
                println!("OK: {} ({kind}) is valid.", file.display());
            } else {
                for d in &diags {
                    let sev = match d.severity {
                        telpora_client::toml_lint::TomlSeverity::Error => "error",
                        telpora_client::toml_lint::TomlSeverity::Warning => "warning",
                        telpora_client::toml_lint::TomlSeverity::Info => "info",
                    };
                    if let Some(hint) = &d.hint {
                        eprintln!(
                            "{}:{}:{}: {sev}: {} ({hint})",
                            file.display(),
                            d.line,
                            d.column,
                            d.message
                        );
                    } else {
                        eprintln!(
                            "{}:{}:{}: {sev}: {}",
                            file.display(),
                            d.line,
                            d.column,
                            d.message
                        );
                    }
                }
                if error_count == 0 {
                    println!(
                        "OK: {} ({kind}) is valid with {warning_count} warning(s).",
                        file.display()
                    );
                }
            }

            if error_count > 0 {
                Err(format!(
                    "{} failed validation with {error_count} error(s) and {warning_count} warning(s)",
                    file.display()
                ))
            } else {
                Ok(())
            }
        }
    }
}

async fn run_warning_action(
    action: WarningAction,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let daemon = DaemonClient::ensure_running_in(config_dir, None).await?;
    match action {
        WarningAction::List => {
            let keys = daemon.list_dismissed_warnings().await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "dismissed": keys }))
                        .map_err(|e| e.to_string())?
                );
            } else if keys.is_empty() {
                println!("No dismissed proxy warnings.");
            } else {
                for key in keys {
                    println!("  {key}");
                }
            }
        }
        WarningAction::Dismiss { key } => {
            daemon.dismiss_warning(&key).await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "dismissed": key }))
                        .map_err(|e| e.to_string())?
                );
            } else {
                println!("Dismissed warning '{key}'. It will not be shown again.");
            }
        }
        WarningAction::Reset { key } => {
            daemon.reset_dismissed_warnings(key.as_deref()).await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "reset": key }))
                        .map_err(|e| e.to_string())?
                );
            } else if let Some(k) = key {
                println!("Reset dismissed warning '{k}'.");
            } else {
                println!("Reset all dismissed proxy warnings.");
            }
        }
    }
    Ok(())
}

async fn run_update(check_only: bool, json_out: bool) -> Result<(), String> {
    let check = check_for_update(telpora_client::BUILD_VERSION).await?;
    if check_only || !check.update_available {
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&check).map_err(|e| e.to_string())?
            );
        } else if check.update_available {
            println!(
                "Update available: {} -> {} (run `telpora update` to install)",
                check.current_version, check.latest_version
            );
        } else {
            println!("telpora {} is up to date.", check.current_version);
        }
        return Ok(());
    }

    let pubkey = std::env::var("TELPORA_SIGNING_PUBLIC_KEY")
        .ok()
        .or_else(|| option_env!("TELPORA_SIGNING_PUBLIC_KEY").map(str::to_owned));
    let msg = apply_update(&check, pubkey.as_deref()).await?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "updated": true,
                "message": msg,
                "version": check.latest_version,
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!("{msg}");
    }
    Ok(())
}
