//! Command-line entry point. See `docs/08-deployment-operations.md` §4.

use std::path::PathBuf;

use anyhow::Context as _;
use clap::{Args, Parser, Subcommand};

use crate::{config::Config, observe, plane};

#[derive(Debug, Parser)]
#[command(
    name = "obsync",
    version,
    about = "Self-hosted sync server for Obsidian Self-hosted LiveSync"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the sync plane and the admin plane.
    Serve(ServeArgs),
    /// Print version information.
    Version,
}

#[derive(Debug, Args)]
struct ServeArgs {
    /// Path to the configuration file.
    #[arg(long, env = "OBSYNC_CONFIG", default_value = "/etc/obsync/config.toml")]
    config: PathBuf,
}

/// Parses the command line and runs the selected command.
pub async fn run() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Serve(args) => serve(args).await,
        Command::Version => {
            println!("obsync {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
    }
}

async fn serve(args: ServeArgs) -> anyhow::Result<()> {
    let config = Config::load(&args.config)?;
    let warnings = config.validate()?;
    observe::logging::init(&config.log)?;
    for warning in &warnings {
        tracing::warn!(target: "obsync::config", "{warning}");
    }

    let bound = plane::Bound::bind(&config).await?;
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        sync = %bound.sync_addr().context("sync listener address")?,
        admin = %bound.admin_addr().context("admin listener address")?,
        access = %config.admin.access,
        "obsync started",
    );

    bound.serve(&config, shutdown_signal()).await?;
    tracing::info!("obsync stopped");
    Ok(())
}

/// Resolves on SIGINT or SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "failed to listen for SIGINT");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received, draining connections");
}
