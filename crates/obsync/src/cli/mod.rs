//! Command-line entry point. See `docs/08-deployment-operations.md` §4.

use std::path::PathBuf;

use anyhow::Context as _;
use clap::{Args, Parser, Subcommand};

use crate::{
    config::Config,
    crypto::MasterKey,
    observe, plane,
    store::{MasterKeyCheck, MigrationReport, Store},
};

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
    Serve(ConfigArgs),
    /// Apply pending control store migrations and exit.
    Migrate(ConfigArgs),
    /// Print version information.
    Version,
}

#[derive(Debug, Args)]
struct ConfigArgs {
    /// Path to the configuration file.
    #[arg(long, env = "OBSYNC_CONFIG", default_value = "/etc/obsync/config.toml")]
    config: PathBuf,
}

/// Parses the command line and runs the selected command.
pub async fn run() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Serve(args) => serve(args).await,
        Command::Migrate(args) => migrate(args).await,
        Command::Version => {
            println!("obsync {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
    }
}

/// Loads and validates the configuration, then installs logging.
fn prepare(args: &ConfigArgs) -> anyhow::Result<Config> {
    let config = Config::load(&args.config)?;
    let warnings = config.validate()?;
    observe::logging::init(&config.log)?;
    for warning in &warnings {
        tracing::warn!(target: "obsync::config", "{warning}");
    }
    Ok(config)
}

/// Opens and migrates the control store, logging what happened.
async fn open_store(config: &Config) -> anyhow::Result<Store> {
    let path = &config.storage.path;
    let (store, report) = Store::open(path)
        .await
        .with_context(|| format!("failed to open control store {}", path.display()))?;
    log_migrations(&report);
    Ok(store)
}

fn log_migrations(report: &MigrationReport) {
    if let Some(snapshot) = &report.snapshot {
        tracing::info!(snapshot = %snapshot.display(), "control store snapshot written before migrating");
    }
    if report.applied.is_empty() {
        tracing::info!(
            version = report.version,
            "control store schema is up to date"
        );
    } else {
        tracing::info!(version = report.version, applied = ?report.applied, "control store migrated");
    }
}

async fn migrate(args: ConfigArgs) -> anyhow::Result<()> {
    let config = prepare(&args)?;
    let store = open_store(&config).await?;
    store.close().await;
    Ok(())
}

async fn serve(args: ConfigArgs) -> anyhow::Result<()> {
    let config = prepare(&args)?;

    // Startup order follows docs/02-architecture.md §4.5.
    let store = open_store(&config).await?;
    let master_key = MasterKey::load(&config.storage.master_key_file)?;
    match store.verify_master_key(&master_key).await? {
        MasterKeyCheck::Initialised => {
            tracing::info!("master key recorded; keep it with your backups");
        }
        MasterKeyCheck::Verified => tracing::debug!("master key verified"),
    }
    let installation_id = store.installation_id().await?;

    let bound = plane::Bound::bind(&config).await?;
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        sync = %bound.sync_addr().context("sync listener address")?,
        admin = %bound.admin_addr().context("admin listener address")?,
        access = %config.admin.access,
        installation_id,
        "obsync started",
    );

    bound.serve(&config, shutdown_signal()).await?;
    store.close().await;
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
