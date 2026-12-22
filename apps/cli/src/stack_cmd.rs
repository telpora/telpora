//! CLI commands for Multi-Stack Registry, 3-Tier Preset Library, and `telpora init` (`D20`).

use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use serde_json::json;
use telpora_client::daemon::client::DaemonClient;
use telpora_client::daemon::protocol::SavePresetRequest;
use telpora_client::stacks::{
    PresetScope, builtin_presets, detect_project_stack, normalize_preset_slug,
};
use telpora_client::tunnel::config::ProjectConfig;

#[derive(Debug, Subcommand)]
pub enum StackAction {
    /// Scaffold a `telpora.toml` file from a preset or auto-detect the current folder.
    Init(InitArgs),
    /// Browse, save, or delete Official, Workspace, and Local stack presets.
    Preset {
        #[command(subcommand)]
        action: PresetAction,
    },
    /// List all saved & file-linked stacks and their live running status.
    #[command(visible_alias = "list")]
    Ls,
    /// Start a saved stack by name or ID.
    Up {
        /// Stack name or ID.
        target: String,
    },
    /// Stop a running saved stack by name or ID.
    Down {
        /// Stack name or ID.
        target: String,
    },
    /// Print `.env` URL exports for a running stack.
    Env {
        /// Stack name or ID.
        target: String,
    },
    /// Remove a saved stack from `telporad` (stops it first if running).
    #[command(visible_alias = "delete")]
    Rm {
        /// Stack name or ID.
        target: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum PresetAction {
    /// List available stack presets across Official, Workspace, and Local scopes.
    #[command(visible_alias = "list")]
    Ls {
        /// Optional category filter (fullstack, webhooks, databases, ai, static, custom).
        #[arg(long)]
        category: Option<String>,
        /// Optional scope filter (system, workspace, local).
        #[arg(long)]
        scope: Option<String>,
        /// Bypass ETag cache and refresh from Telpora Cloud.
        #[arg(long)]
        refresh: bool,
    },
    /// Save a `telpora.toml` file as a Local or Cloud Workspace preset.
    Save {
        /// Unique lowercase slug (e.g. my-billing-stack).
        slug: String,
        /// Path to the `telpora.toml` file to save as a preset.
        #[arg(short, long, default_value = "telpora.toml")]
        file: PathBuf,
        /// Display name (defaults to slug).
        #[arg(long)]
        name: Option<String>,
        /// Short description.
        #[arg(long, default_value = "")]
        description: String,
        /// Category (fullstack, webhooks, databases, ai, static, custom).
        #[arg(long, default_value = "custom")]
        category: String,
        /// Save to the active Cloud Workspace so teammates can use it.
        #[arg(long)]
        workspace: bool,
    },
    /// Delete a Local or Cloud Workspace preset by slug or ID.
    #[command(visible_alias = "delete")]
    Rm {
        /// Preset slug or ID.
        target: String,
        /// Delete from the active Cloud Workspace instead of local storage.
        #[arg(long)]
        workspace: bool,
    },
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// Initialize `telpora.toml` from a preset slug (run `telpora stack preset ls` to browse).
    #[arg(long)]
    pub preset: Option<String>,
    /// Auto-detect local frameworks (Next.js, Laravel, Vite, Docker Compose, Rust) in the folder.
    #[arg(long)]
    pub detect: bool,
    /// Output file path.
    #[arg(short, long, default_value = "telpora.toml")]
    pub output: PathBuf,
    /// Overwrite an existing `telpora.toml` if present.
    #[arg(short, long)]
    pub force: bool,
}

pub async fn run_stack_action(
    action: StackAction,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    match action {
        StackAction::Init(args) => {
            return run_init(args, profile_override, config_dir, json_out).await;
        }
        StackAction::Preset { action } => {
            return run_preset_action(action, profile_override, config_dir, json_out).await;
        }
        _ => {}
    }

    let daemon = DaemonClient::ensure_running_in(config_dir, None).await?;
    match action {
        StackAction::Init(_) | StackAction::Preset { .. } => unreachable!(),
        StackAction::Ls => {
            let stacks = daemon.stacks_list().await?;
            let tunnels = daemon.tunnels_list().await.unwrap_or_default();
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "stacks": stacks,
                        "running": tunnels.iter().filter(|t| t.stack_id.is_some()).collect::<Vec<_>>(),
                    }))
                    .map_err(|e| e.to_string())?
                );
                return Ok(());
            }
            if stacks.is_empty() {
                println!(
                    "No saved stacks. Run `telpora stack init --detect` or create one in Telpora Desktop."
                );
                return Ok(());
            }
            println!("{:<22} {:<10} {:<14} SOURCE", "NAME", "STATUS", "PROFILE");
            for s in stacks {
                let running = tunnels
                    .iter()
                    .find(|t| t.stack_id.as_deref() == Some(s.id.as_str()));
                let status = running.map_or("stopped", |t| t.status.as_str());
                let profile = s.profile.as_deref().unwrap_or("active");
                let source = s.file_path.as_deref().unwrap_or("app-managed");
                println!("{:<22} {:<10} {:<14} {}", s.name, status, profile, source);
            }
            Ok(())
        }
        StackAction::Up { target } => {
            let snap = daemon.stacks_start(&target).await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?
                );
            } else {
                println!("Stack '{}' started ({})", snap.name, snap.status);
                for url in &snap.public_urls {
                    println!("  -> {url}");
                }
            }
            Ok(())
        }
        StackAction::Down { target } => {
            let ok = daemon.stacks_stop(&target).await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "stopped": ok, "target": target }))
                        .map_err(|e| e.to_string())?
                );
            } else if ok {
                println!("Stopped stack '{target}'.");
            } else {
                println!("Stack '{target}' was not running.");
            }
            Ok(())
        }
        StackAction::Env { target } => {
            let resp = daemon.stacks_env(&target).await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&resp).map_err(|e| e.to_string())?
                );
            } else if !resp.running {
                return Err(format!(
                    "stack '{target}' is not currently running; run `telpora stack up {target}` first"
                ));
            } else if !resp.env.is_empty() {
                println!("{}", resp.env);
            }
            Ok(())
        }
        StackAction::Rm { target } => {
            let ok = daemon.stacks_delete(&target).await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "deleted": ok, "target": target }))
                        .map_err(|e| e.to_string())?
                );
            } else if ok {
                println!("Removed stack '{target}'.");
            } else {
                return Err(format!("stack '{target}' not found"));
            }
            Ok(())
        }
    }
}

pub async fn run_preset_action(
    action: PresetAction,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    let daemon = DaemonClient::ensure_running_in(config_dir, None).await?;
    match action {
        PresetAction::Ls {
            category,
            scope,
            refresh,
        } => {
            let mut presets = daemon.presets_list(profile_override, refresh).await?;
            if let Some(cat) = category.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                presets.retain(|p| p.category.eq_ignore_ascii_case(cat));
            }
            if let Some(sc) = scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let want = match sc.to_ascii_lowercase().as_str() {
                    "system" | "official" => Some(PresetScope::System),
                    "workspace" | "team" => Some(PresetScope::Workspace),
                    "local" => Some(PresetScope::Local),
                    _ => {
                        return Err(format!(
                            "unknown scope '{sc}' (use system, workspace, or local)"
                        ));
                    }
                };
                if let Some(w) = want {
                    presets.retain(|p| p.scope == w);
                }
            }
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&presets).map_err(|e| e.to_string())?
                );
                return Ok(());
            }
            if presets.is_empty() {
                println!("No presets matched.");
                return Ok(());
            }
            println!("{:<22} {:<11} {:<11} NAME", "SLUG", "SCOPE", "CATEGORY");
            for p in presets {
                let scope_label = match p.scope {
                    PresetScope::System => "official",
                    PresetScope::Workspace => "workspace",
                    PresetScope::Local => "local",
                };
                println!(
                    "{:<22} {:<11} {:<11} {}",
                    p.slug, scope_label, p.category, p.name
                );
            }
            Ok(())
        }
        PresetAction::Save {
            slug,
            file,
            name,
            description,
            category,
            workspace,
        } => {
            let clean_slug = normalize_preset_slug(&slug)?;
            let raw = fs::read_to_string(&file)
                .map_err(|e| format!("failed reading {}: {e}", file.display()))?;
            let _ = ProjectConfig::parse_preset_toml(&raw)?;
            let saved = daemon
                .presets_save(&SavePresetRequest {
                    id: None,
                    scope: if workspace {
                        PresetScope::Workspace
                    } else {
                        PresetScope::Local
                    },
                    slug: clean_slug.clone(),
                    name: name.unwrap_or_else(|| clean_slug.clone()),
                    description,
                    category,
                    tags: Vec::new(),
                    toml: raw,
                    profile: profile_override.map(str::to_owned),
                })
                .await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&saved).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Saved {} preset '{}' ({}).",
                    if workspace { "workspace" } else { "local" },
                    saved.slug,
                    saved.id
                );
            }
            Ok(())
        }
        PresetAction::Rm { target, workspace } => {
            let scope = if workspace {
                PresetScope::Workspace
            } else {
                PresetScope::Local
            };
            let ok = daemon
                .presets_delete(&target, scope, profile_override)
                .await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "deleted": ok, "target": target }))
                        .map_err(|e| e.to_string())?
                );
            } else if ok {
                println!("Deleted preset '{target}'.");
            } else {
                return Err(format!("preset '{target}' not found"));
            }
            Ok(())
        }
    }
}

pub async fn run_init(
    args: InitArgs,
    profile_override: Option<&str>,
    config_dir: &Path,
    json_out: bool,
) -> Result<(), String> {
    if args.output.exists() && !args.force {
        return Err(format!(
            "{} already exists (pass --force to overwrite)",
            args.output.display()
        ));
    }

    let (toml_content, source_label) = if let Some(ref slug) = args.preset {
        let presets = match DaemonClient::try_connect_in(config_dir).await {
            Ok(Some(daemon)) => daemon
                .presets_list(profile_override, false)
                .await
                .unwrap_or_else(|_| builtin_presets()),
            _ => builtin_presets(),
        };
        let found = presets
            .into_iter()
            .find(|p| p.slug.eq_ignore_ascii_case(slug) || p.id == *slug)
            .ok_or_else(|| {
                format!(
                    "preset '{slug}' not found (run `telpora preset ls` to see available presets)"
                )
            })?;
        (found.toml, format!("preset:{}", found.slug))
    } else if args.detect {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let detected = detect_project_stack(&cwd)?;
        (
            detected.toml,
            format!("auto-detect ({})", detected.detected_frameworks.join(", ")),
        )
    } else {
        let starter = builtin_presets()
            .into_iter()
            .next()
            .map(|p| p.toml)
            .unwrap_or_else(|| {
                "name = \"my-app\"\n\n[tunnels.web]\nkind = \"http\"\ntarget = \"3000\"\n"
                    .to_owned()
            });
        (starter, "default".to_owned())
    };

    fs::write(&args.output, &toml_content)
        .map_err(|e| format!("failed writing {}: {e}", args.output.display()))?;

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "path": args.output.display().to_string(),
                "source": source_label,
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Created {} from {source_label}. Run `telpora up` to start.",
            args.output.display()
        );
    }
    Ok(())
}
