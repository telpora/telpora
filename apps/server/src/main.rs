//! Entrypoint for `telpora-server` (single-binary personal self-hosted server).

use std::path::PathBuf;

use clap::Parser;
use telpora_server::App;
use telpora_server::config::Config;
use tokio_util::sync::CancellationToken;
use tracing::{error, info};

#[derive(Debug, Parser)]
#[command(
    name = "telpora-server",
    version,
    about = "Telpora single-binary personal self-hosted tunnel server"
)]
struct Cli {
    /// Path to optional TOML configuration file (server.toml).
    #[arg(short, long, env = "TELPORA_CONFIG")]
    config: Option<PathBuf>,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "telpora_server=info,telpora_edge=info".into()),
        )
        .init();

    let cli = Cli::parse();
    let config = match Config::load(cli.config.as_deref()) {
        Ok(cfg) => cfg,
        Err(err) => {
            error!(error = %err, "failed to load configuration");
            std::process::exit(1);
        }
    };

    let app = match App::build(config).await {
        Ok(app) => app,
        Err(err) => {
            error!(error = %err, "failed to initialize telpora-server");
            std::process::exit(1);
        }
    };

    let shutdown = CancellationToken::new();
    let sig_cancel = shutdown.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        info!("shutdown signal received");
        sig_cancel.cancel();
    });

    if let Err(err) = app.run(shutdown).await {
        error!(error = %err, "server exited with error");
        std::process::exit(1);
    }
}
