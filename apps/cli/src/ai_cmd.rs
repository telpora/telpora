//! `telpora mcp`, `telpora ai`, and `telpora decoders` command handlers.

use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use serde_json::json;
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::load_or_create_oob_secret;
use telpora_client::daemon::protocol::ConfirmMcpPortRequest;
use telpora_client::decoder::DecoderRegistry;
use telpora_client::mcp::client_configs::{
    detect_mcp_clients, install_mcp_client, install_skill, skill_status, uninstall_mcp_client,
};
use telpora_client::mcp::expose::start_stdio_http_bridge;
use telpora_client::mcp::{
    HARD_BLOCKED_PORTS, McpPortPolicy, PortAllowlistEntry, serve_daemon_http, serve_daemon_stdio,
};
use telpora_client::tunnel::manager::{StartHttpTunnelRequest, TunnelOrigin};
use time::OffsetDateTime;

#[derive(Debug, Args)]
pub struct McpArgs {
    /// Serve MCP over loopback Streamable HTTP instead of stdio (e.g. `127.0.0.1:4041`).
    #[arg(long)]
    pub http: Option<String>,

    /// Restrict MCP server to read-only inspection tools only.
    #[arg(long)]
    pub read_only: bool,

    #[command(subcommand)]
    pub action: Option<McpAction>,
}

#[derive(Debug, Subcommand)]
pub enum McpAction {
    /// Run the daemon-backed MCP server (default when no subcommand is provided).
    Serve {
        /// Serve over loopback Streamable HTTP (e.g. `127.0.0.1:4041`).
        #[arg(long)]
        http: Option<String>,
        /// Restrict to read-only inspection tools.
        #[arg(long)]
        read_only: bool,
    },
    /// Wrap a local stdio MCP server in a Streamable HTTP bridge and expose it over HTTPS.
    Expose(McpExposeArgs),
    /// Out-of-band human confirmation to allow a sensitive local port for MCP tunnels.
    AllowPort {
        port: u16,
        /// Explicit human justification stored in the signed user-level allowlist.
        #[arg(long)]
        reason: String,
        /// Confirm interactively without prompting (for scripted human confirmations only).
        #[arg(long)]
        yes: bool,
    },
    /// Revoke an out-of-band MCP port override.
    RevokePort { port: u16 },
    /// List active out-of-band verified MCP port overrides.
    ListPorts,
}

#[derive(Debug, Args)]
pub struct McpExposeArgs {
    /// Optional subdomain to request.
    #[arg(long)]
    pub subdomain: Option<String>,
    /// Optional custom domain to bind.
    #[arg(long)]
    pub domain: Option<String>,
    /// Optional region slug (or `auto`).
    #[arg(long)]
    pub region: Option<String>,
    /// Optional bearer token protecting the exposed HTTPS MCP endpoint.
    #[arg(long)]
    pub bearer_token: Option<String>,
    /// Command & arguments of the local stdio MCP server (pass after `--`).
    #[arg(last = true, required = true)]
    pub command: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum AiAction {
    /// Show detected AI coding clients, MCP installation state, and Agent Skill status.
    Status,
    /// Install the `telpora` MCP server into a supported AI IDE/agent (`antigravity`, `claude-desktop`, `claude-code`, `cursor`, `windsurf`, `vscode`).
    InstallMcp {
        client: String,
        /// Configure the AI client in read-only inspection mode.
        #[arg(long)]
        read_only: bool,
    },
    /// Uninstall the `telpora` MCP server from a supported AI IDE/agent.
    UninstallMcp { client: String },
    /// Install the Telpora Agent Skill (`SKILL.md`) into `.agents/skills/telpora/` (or `--global`).
    InstallSkill {
        /// Install globally under `~/.agents/skills/telpora/SKILL.md`.
        #[arg(long)]
        global: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum DecodersAction {
    /// List all built-in (16) and custom TOML webhook/AI decoders.
    List,
    /// Validate a custom TOML decoder file (or all files in `<config_dir>/decoders/`).
    Validate {
        /// Optional path to a specific `.toml` decoder file.
        path: Option<PathBuf>,
    },
    /// Hot-reload custom TOML decoders inside the running `telporad` daemon.
    Reload,
}

pub async fn run_mcp(
    args: McpArgs,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    match args.action {
        None => {
            let daemon = DaemonClient::ensure_running_in(config_dir, None)
                .await?
                .with_mcp_origin();
            if let Some(bind) = args.http {
                eprintln!("Telpora MCP HTTP server listening on http://{bind}/mcp");
                serve_daemon_http(daemon, &bind, args.read_only).await
            } else {
                serve_daemon_stdio(daemon, args.read_only)
                    .await
                    .map_err(|e| e.to_string())
            }
        }
        Some(McpAction::Serve { http, read_only }) => {
            let daemon = DaemonClient::ensure_running_in(config_dir, None)
                .await?
                .with_mcp_origin();
            let ro = read_only || args.read_only;
            if let Some(bind) = http.or(args.http) {
                eprintln!("Telpora MCP HTTP server listening on http://{bind}/mcp");
                serve_daemon_http(daemon, &bind, ro).await
            } else {
                serve_daemon_stdio(daemon, ro)
                    .await
                    .map_err(|e| e.to_string())
            }
        }
        Some(McpAction::Expose(expose_args)) => {
            run_mcp_expose(expose_args, profile_override, config_dir, json_out).await
        }
        Some(McpAction::AllowPort { port, reason, yes }) => {
            // Security invariant (LOW-8 / AGENTS.md §2.7): out-of-band human confirmation
            // MUST happen on an interactive terminal so an AI agent subprocess cannot
            // silently execute `telpora mcp allow-port 5432 --yes`.
            if !io::stdin().is_terminal() {
                return Err(
                    "mcp allow-port requires an interactive terminal for out-of-band human confirmation"
                        .to_owned(),
                );
            }

            if !yes {
                print!(
                    "Confirm out-of-band MCP override to expose localhost:{port} (reason: '{reason}')? [y/N]: "
                );
                io::stdout().flush().map_err(|e| e.to_string())?;
                let mut answer = String::new();
                io::stdin()
                    .read_line(&mut answer)
                    .map_err(|e| e.to_string())?;
                if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                    return Err("port override cancelled".to_owned());
                }
            }

            let confirmed_by = std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .unwrap_or_else(|_| "local-user".to_owned());

            // Prefer live daemon IPC when running so Desktop/MCP see it immediately; otherwise write directly.
            if let Some(client) = DaemonClient::try_connect_in(config_dir).await? {
                let snap = client
                    .mcp_policy_confirm(&ConfirmMcpPortRequest {
                        port,
                        reason: reason.clone(),
                        confirmation_phrase: format!("ALLOW PORT {port}"),
                    })
                    .await?;
                if json_out {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?
                    );
                } else {
                    println!("Authorized MCP override for localhost:{port}.");
                }
                return Ok(());
            }

            let allowlist_path = config_dir.join("mcp-allowlist.toml");
            let secret = load_or_create_oob_secret(&config_dir.join("mcp-oob.secret"));
            let mut policy = McpPortPolicy::load(&allowlist_path).map_err(|e| e.to_string())?;
            let entry = PortAllowlistEntry::confirm(
                port,
                &reason,
                &confirmed_by,
                OffsetDateTime::now_utc().unix_timestamp(),
                &secret,
            );
            policy.add_confirmed_override(entry);
            policy.save().map_err(|e| e.to_string())?;
            if json_out {
                println!("{}", json!({ "port": port, "authorized": true }));
            } else {
                println!(
                    "Authorized MCP override for localhost:{port} in {}.",
                    allowlist_path.display()
                );
            }
            Ok(())
        }
        Some(McpAction::RevokePort { port }) => {
            if let Some(client) = DaemonClient::try_connect_in(config_dir).await? {
                let snap = client.mcp_policy_revoke(port).await?;
                if json_out {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?
                    );
                } else {
                    println!("Revoked MCP override for localhost:{port}.");
                }
                return Ok(());
            }

            let allowlist_path = config_dir.join("mcp-allowlist.toml");
            let mut policy = McpPortPolicy::load(&allowlist_path).map_err(|e| e.to_string())?;
            let removed = policy.revoke(port);
            policy.save().map_err(|e| e.to_string())?;
            if json_out {
                println!("{}", json!({ "port": port, "revoked": removed }));
            } else if removed {
                println!("Revoked MCP override for localhost:{port}.");
            } else {
                println!("No override found for port {port}.");
            }
            Ok(())
        }
        Some(McpAction::ListPorts) => {
            if let Some(client) = DaemonClient::try_connect_in(config_dir).await? {
                let snap = client.mcp_policy_get().await?;
                if json_out {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?
                    );
                    return Ok(());
                }
                println!("Hard-blocked ports: {:?}", snap.hard_blocked_ports);
                if snap.overrides.is_empty() {
                    println!("Verified overrides: (none)");
                } else {
                    for o in snap.overrides {
                        println!(
                            "  port {} — {} (confirmed_at={})",
                            o.port, o.reason, o.confirmed_at_unix
                        );
                    }
                }
                return Ok(());
            }

            let allowlist_path = config_dir.join("mcp-allowlist.toml");
            let secret = load_or_create_oob_secret(&config_dir.join("mcp-oob.secret"));
            let policy = McpPortPolicy::load(&allowlist_path).map_err(|e| e.to_string())?;
            let entries = policy.verified_entries(&secret);
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "hard_blocked_ports": HARD_BLOCKED_PORTS,
                        "overrides": entries,
                    }))
                    .map_err(|e| e.to_string())?
                );
            } else {
                println!("Hard-blocked ports: {HARD_BLOCKED_PORTS:?}");
                if entries.is_empty() {
                    println!("Verified overrides: (none)");
                } else {
                    for e in entries {
                        println!("  port {} — {} (by {})", e.port, e.reason, e.confirmed_by);
                    }
                }
            }
            Ok(())
        }
    }
}

pub async fn run_mcp_expose(
    args: McpExposeArgs,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let bridge = start_stdio_http_bridge(&args.command).await?;
    let daemon = DaemonClient::ensure_running_in(config_dir, None).await?;

    let mut req = StartHttpTunnelRequest {
        profile: profile_override.map(str::to_owned),
        name: Some("mcp-expose".to_owned()),
        target: bridge.local_url(),
        subdomain: args.subdomain,
        domain: args.domain,
        region: args.region,
        origin: TunnelOrigin::User,
        ..Default::default()
    };
    req.policy.bearer_token = args.bearer_token;

    let snap = daemon.tunnels_start_http(&req).await?;
    let public_base = snap.public_urls.first().cloned().unwrap_or_default();
    let mcp_endpoint = format!("{}/mcp", public_base.trim_end_matches('/'));

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "tunnel": snap,
                "local_bridge": bridge.local_url(),
                "mcp_endpoint": mcp_endpoint,
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!("Exposed local stdio MCP server over HTTPS:");
        println!("  Endpoint: {mcp_endpoint}");
        println!("  Local:    {}", bridge.local_url());
        println!("  Command:  {}", args.command.join(" "));
        println!("Press Ctrl+C to stop.");
    }

    let mut stopped_externally = false;
    if let Ok(mut rx) = daemon.subscribe_events().await {
        loop {
            tokio::select! {
                () = telpora_client::shutdown_signal() => break,
                maybe_evt = rx.recv() => {
                    let Some(evt) = maybe_evt else {
                        stopped_externally = true;
                        break;
                    };
                    match evt {
                        telpora_client::daemon::protocol::DaemonEvent::Tunnel(
                            telpora_client::tunnel::manager::TunnelManagerEvent::Disconnected { id, reason, .. },
                        ) if id == snap.id => {
                            if !json_out {
                                println!("\nMCP expose tunnel disconnected ({reason}).");
                            }
                            stopped_externally = true;
                            break;
                        }
                        telpora_client::daemon::protocol::DaemonEvent::Tunnel(
                            telpora_client::tunnel::manager::TunnelManagerEvent::Error { id, message, .. },
                        ) if id == snap.id => {
                            if !json_out {
                                eprintln!("\nMCP expose tunnel error: {message}");
                            }
                            stopped_externally = true;
                            break;
                        }
                        telpora_client::daemon::protocol::DaemonEvent::Tunnel(
                            telpora_client::tunnel::manager::TunnelManagerEvent::Updated { tunnels },
                        ) if !tunnels.iter().any(|t| t.id == snap.id) => {
                            if !json_out {
                                println!("\nMCP expose tunnel stopped.");
                            }
                            stopped_externally = true;
                            break;
                        }
                        telpora_client::daemon::protocol::DaemonEvent::Shutdown => {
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
        let _ = daemon.tunnels_stop(&snap.id).await;
    }
    bridge.shutdown();
    Ok(())
}

pub fn run_ai_action(action: AiAction, json_out: bool) -> Result<(), String> {
    match action {
        AiAction::Status => {
            let clients = detect_mcp_clients();
            let local_skill = skill_status(false, None)?;
            let global_skill = skill_status(true, None)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "clients": clients,
                        "local_skill": local_skill,
                        "global_skill": global_skill,
                    }))
                    .map_err(|e| e.to_string())?
                );
            } else {
                println!("AI Coding Clients (MCP):");
                for c in clients {
                    let state = if c.installed {
                        if c.read_only {
                            "installed (read-only)"
                        } else {
                            "installed"
                        }
                    } else if c.detected {
                        "detected (not configured)"
                    } else {
                        "not detected"
                    };
                    println!("  {:<16} {:<26} {}", c.id, state, c.config_path);
                }
                println!("\nTelpora Agent Skill (SKILL.md):");
                println!(
                    "  Local:  {} ({})",
                    if local_skill.installed {
                        "installed"
                    } else {
                        "not installed"
                    },
                    local_skill.path
                );
                println!(
                    "  Global: {} ({})",
                    if global_skill.installed {
                        "installed"
                    } else {
                        "not installed"
                    },
                    global_skill.path
                );
            }
            Ok(())
        }
        AiAction::InstallMcp { client, read_only } => {
            let status = install_mcp_client(&client, read_only)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Configured Telpora MCP for {} at {} (read_only={}).",
                    status.display_name, status.config_path, status.read_only
                );
            }
            Ok(())
        }
        AiAction::UninstallMcp { client } => {
            let status = uninstall_mcp_client(&client)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Removed Telpora MCP from {} ({}).",
                    status.display_name, status.config_path
                );
            }
            Ok(())
        }
        AiAction::InstallSkill { global } => {
            let status = install_skill(global, None)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).map_err(|e| e.to_string())?
                );
            } else {
                println!("Installed Telpora Agent Skill at {}.", status.path);
            }
            Ok(())
        }
    }
}

pub async fn run_decoders_action(
    action: DecodersAction,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let custom_dir = config_dir.join("decoders");
    match action {
        DecodersAction::List => {
            let summaries = if let Some(client) = DaemonClient::try_connect_in(config_dir).await? {
                client.decoders_list().await?
            } else {
                let mut reg = DecoderRegistry::with_builtins();
                let _ = reg.load_toml_dir(&custom_dir);
                reg.summaries(Some(&custom_dir))
            };

            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&summaries).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "{:<14} {:<10} {:<10} DESCRIPTION",
                    "NAME", "CATEGORY", "SOURCE"
                );
                for d in summaries {
                    let src = if d.builtin { "builtin" } else { "custom" };
                    println!(
                        "{:<14} {:<10} {:<10} {}",
                        d.name, d.category, src, d.display_name
                    );
                }
            }
            Ok(())
        }
        DecodersAction::Validate { path } => {
            let files: Vec<PathBuf> = if let Some(p) = path {
                vec![p]
            } else if custom_dir.is_dir() {
                fs::read_dir(&custom_dir)
                    .map_err(|e| e.to_string())?
                    .filter_map(|e| e.ok().map(|d| d.path()))
                    .filter(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
                    })
                    .collect()
            } else {
                Vec::new()
            };

            if files.is_empty() {
                if json_out {
                    println!("{}", json!({ "validated": 0, "errors": [] }));
                } else {
                    println!("No custom TOML decoders found in {}.", custom_dir.display());
                }
                return Ok(());
            }

            let mut errors = Vec::new();
            for file in &files {
                let raw = match fs::read_to_string(file) {
                    Ok(s) => s,
                    Err(e) => {
                        errors.push(format!("{}: {e}", file.display()));
                        continue;
                    }
                };
                if let Err(e) = DecoderRegistry::parse_toml_str(&raw) {
                    errors.push(format!("{}: {e}", file.display()));
                }
            }

            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "validated": files.len(),
                        "errors": errors,
                    }))
                    .map_err(|e| e.to_string())?
                );
            } else if errors.is_empty() {
                println!("All {} custom decoder(s) are valid.", files.len());
            } else {
                for err in &errors {
                    eprintln!("invalid: {err}");
                }
            }

            if !errors.is_empty() {
                return Err(format!(
                    "{} decoder file(s) failed validation",
                    errors.len()
                ));
            }
            Ok(())
        }
        DecodersAction::Reload => {
            let client = DaemonClient::ensure_running_in(config_dir, None).await?;
            client.decoders_reload().await?;
            if json_out {
                println!("{}", json!({ "reloaded": true }));
            } else {
                println!("Reloaded custom TOML decoders in telporad.");
            }
            Ok(())
        }
    }
}
