//! Command-line entry point. See `docs/08-deployment-operations.md` §4.

mod manage;

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::Context as _;
use clap::{Args, Parser, Subcommand};

use url::Url;
use zeroize::Zeroizing;

use crate::{
    bootstrap::{self, AdminBootstrap, InitialAdmin, Provenance},
    config::Config,
    couch::{CouchAdmin, CouchError, Unreachable, forward::Upstream},
    crypto::{PasswordHasher, random},
    observe, plane, reconcile,
    service::{
        admin_auth::AdminAuth, device_auth::DeviceAuthenticator, sync_activity::SyncActivity,
        sync_auth_budget::SyncAuthGuard, sync_breaker::SyncBreaker, sync_limits::DeviceLimits,
    },
    store::{MasterKeyCheck, MigrationReport, Store},
};

/// Environment variables for the initial administrator; read only while the
/// control store has no administrator.
const ENV_ADMIN_USERNAME: &str = "OBSYNC_ADMIN_USERNAME";
const ENV_ADMIN_PASSWORD: &str = "OBSYNC_ADMIN_PASSWORD";
const ENV_ADMIN_PASSWORD_FILE: &str = "OBSYNC_ADMIN_PASSWORD_FILE";
const DEFAULT_ADMIN_USERNAME: &str = "admin";

/// How long `serve` waits for CouchDB to accept the admin credentials.
const COUCHDB_STARTUP_TIMEOUT: Duration = Duration::from_secs(120);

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
    /// Print the admin API's OpenAPI document (JSON) and exit.
    Openapi,
    /// Manage administrators.
    Admin {
        #[command(flatten)]
        config: ConfigArgs,
        #[command(subcommand)]
        command: manage::AdminCommand,
    },
    /// Manage users (temporary until the admin console exists).
    User {
        #[command(flatten)]
        config: ConfigArgs,
        #[command(subcommand)]
        command: manage::UserCommand,
    },
    /// Manage vaults (temporary until the admin console exists).
    Vault {
        #[command(flatten)]
        config: ConfigArgs,
        #[command(subcommand)]
        command: manage::VaultCommand,
    },
    /// Manage devices (temporary until the admin console exists).
    Device {
        #[command(flatten)]
        config: ConfigArgs,
        #[command(subcommand)]
        command: manage::DeviceCommand,
    },
    /// Write a consistent backup of the control store while obsync runs.
    Backup {
        #[command(flatten)]
        config: ConfigArgs,
        /// Directory in which to create `obsync-backup-<UTC time>/`.
        output: PathBuf,
    },
    /// Restore the control store from a backup. obsync must be stopped.
    Restore {
        #[command(flatten)]
        config: ConfigArgs,
        /// A directory written by `obsync backup`.
        backup: PathBuf,
        /// Saved master key to install when `storage.master_key_file` is missing.
        #[arg(long)]
        master_key: Option<PathBuf>,
        /// Restore even though the store's -wal/-shm files exist (left over
        /// from a crash). Never use while obsync is running.
        #[arg(long)]
        force: bool,
    },
    /// Print version information.
    Version,
}

#[derive(Debug, Args)]
struct ConfigArgs {
    /// Path to the configuration file.
    #[arg(
        long,
        global = true,
        env = "OBSYNC_CONFIG",
        default_value = "/etc/obsync/config.toml"
    )]
    config: PathBuf,
}

/// Parses the command line and runs the selected command.
pub async fn run() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Serve(args) => serve(args).await,
        Command::Migrate(args) => migrate(args).await,
        Command::Openapi => {
            print!("{}", plane::admin::openapi::document()?);
            Ok(())
        }
        Command::Admin { config, command } => manage::admin(config, command).await,
        Command::User { config, command } => manage::user(config, command).await,
        Command::Vault { config, command } => manage::vault(config, command).await,
        Command::Device { config, command } => manage::device(config, command).await,
        Command::Backup { config, output } => manage::backup(config, &output).await,
        Command::Restore {
            config,
            backup,
            master_key,
            force,
        } => manage::restore(config, &backup, master_key.as_deref(), force).await,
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

    let initial_admin = initial_admin_from_env()?;

    // Startup order follows docs/02-architecture.md §4.5. The CouchDB
    // password comes first: the CouchDB container waits for this file.
    let couchdb_password_file = &config.couchdb.admin_password_file;
    let (couchdb_password, provenance) =
        bootstrap::ensure_secret_file(couchdb_password_file, || Ok(random::machine_secret()?))?;
    if provenance == Provenance::Generated {
        tracing::info!(path = %couchdb_password_file.display(), "generated CouchDB admin password");
    }

    let store = open_store(&config).await?;

    let master_key_file = &config.storage.master_key_file;
    let (master_key, provenance) = bootstrap::ensure_master_key(master_key_file, &store).await?;
    if provenance == Provenance::Generated {
        tracing::warn!(
            path = %master_key_file.display(),
            "generated a new master key; back it up together with the data directory",
        );
    }
    match store.verify_master_key(&master_key).await? {
        MasterKeyCheck::Initialised => tracing::info!("master key recorded in the control store"),
        MasterKeyCheck::Verified => tracing::debug!("master key verified"),
    }

    match bootstrap::ensure_admin(&store, &PasswordHasher::production(), &initial_admin).await? {
        AdminBootstrap::AlreadyPresent { password_ignored } => {
            if password_ignored {
                tracing::warn!(
                    "{ENV_ADMIN_PASSWORD} / {ENV_ADMIN_PASSWORD_FILE} is ignored because an \
                     administrator already exists; remove it from the environment"
                );
            }
        }
        AdminBootstrap::Created {
            username,
            generated_password: Some(password),
        } => {
            print_generated_admin_password(&username, &password);
            tracing::warn!(
                username,
                "created the initial administrator with a generated password (printed once to \
                 stderr); it must be changed at first login",
            );
        }
        AdminBootstrap::Created {
            username,
            generated_password: None,
        } => tracing::info!(username, "created the initial administrator"),
    }

    let installation_id = store.installation_id().await?;

    let couch = CouchAdmin::new(
        config.couchdb.url.clone(),
        &config.couchdb.admin_user,
        &couchdb_password,
    )?;
    drop(couchdb_password);
    tracing::info!(url = %config.couchdb.url, "waiting for CouchDB");
    let version = couch
        .wait_ready(COUCHDB_STARTUP_TIMEOUT)
        .await
        .map_err(|error| couchdb_not_ready(error, &config.couchdb.url))?;
    anyhow::ensure!(
        reconcile::version_supported(&version),
        "CouchDB {version} is not supported; {}.{} or newer is required",
        reconcile::MIN_COUCHDB_VERSION.0,
        reconcile::MIN_COUCHDB_VERSION.1,
    );
    tracing::info!(version, "CouchDB is ready");

    let master_key = Arc::new(master_key);
    let couch_for_admin = couch.clone();
    let reconciler = reconcile::Reconciler::new(store.clone(), couch, Arc::clone(&master_key));
    let (mut runner, reconcile_handle) = reconcile::Runner::new(reconciler);
    runner.full_pass().await;

    let activity = SyncActivity::new(store.clone());
    let sync_auth = Arc::new(SyncAuthGuard::new(store.clone(), &config.sync.auth_budget));
    let breaker = SyncBreaker::new(store.clone(), &config.sync.breaker);
    let sync_state = Arc::new(plane::sync::SyncState {
        store: store.clone(),
        auth: DeviceAuthenticator::new(store.clone(), Arc::clone(&master_key))?,
        upstream: Upstream::new(&config.couchdb.url),
        activity: Arc::clone(&activity),
        auth_guard: Arc::clone(&sync_auth),
        limits: DeviceLimits::new(&config.sync.limits),
        breaker: Arc::clone(&breaker),
        reconcile: Some(reconcile_handle.clone()),
        trusted_proxies: config.sync.trusted_proxies.clone(),
        max_request_body: config.sync.max_request_body.as_u64(),
        server_uuid: plane::sync::server_uuid(&installation_id),
    });

    let admin_state = Arc::new(plane::admin::AdminState::new(
        &config,
        store.clone(),
        AdminAuth::new(store.clone(), PasswordHasher::production(), &config.admin)?,
        plane::admin::AdminRuntime {
            couch: Some(couch_for_admin),
            master_key,
            reconcile: Some(reconcile_handle),
            sync_auth,
            breaker,
        },
    ));

    // Background tasks stop when `stop` turns true or is dropped.
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let reconciler_task = tokio::spawn(runner.run(stopped.clone()));
    let activity_task = tokio::spawn(activity.run(stopped.clone()));
    let events_task = tokio::spawn(plane::admin::events::watch(
        Arc::clone(&admin_state),
        stopped,
    ));

    let bound = plane::Bound::bind(&config).await?;
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        sync = %bound.sync_addr().context("sync listener address")?,
        admin = %bound.admin_addr().context("admin listener address")?,
        access = %config.admin.access,
        installation_id,
        "obsync started",
    );

    let served = bound
        .serve(&config, sync_state, Arc::clone(&admin_state), async move {
            shutdown_signal().await;
            let _ = stop.send(true);
        })
        .await;
    // Dropping the sender on an early error also stops the tasks.
    for (name, task) in [
        ("reconciler", reconciler_task),
        ("activity", activity_task),
        ("events", events_task),
    ] {
        if let Err(error) = task.await {
            tracing::error!(%error, task = name, "background task failed");
        }
    }
    served?;
    store.close().await;
    tracing::info!("obsync stopped");
    Ok(())
}

/// The startup error when CouchDB never became ready: the cause in words
/// and what to do next (docs/08 §3.1), with the original error as source.
fn couchdb_not_ready(error: CouchError, url: &Url) -> anyhow::Error {
    let message = match diagnose_couchdb(&error, url) {
        Some((cause, hint)) => format!("CouchDB did not become ready: {cause}\n  hint: {hint}"),
        None => "CouchDB did not become ready".to_owned(),
    };
    anyhow::Error::new(error).context(message)
}

/// The cause and the next step for the CouchDB errors that have one.
fn diagnose_couchdb(error: &CouchError, url: &Url) -> Option<(String, String)> {
    let host = url.host_str().unwrap_or("?");
    let address = format!("{host}:{}", url.port_or_known_default().unwrap_or(5984));
    const RECREATE: &str = "docker compose down && docker compose up -d";
    Some(match error {
        CouchError::Unreachable { kind, .. } => match kind {
            Unreachable::NameResolution => (
                format!("the host name `{host}` cannot be resolved"),
                format!(
                    "obsync and CouchDB must share a network. With docker compose, recreate \
                     the whole project: {RECREATE} (docs/08 §6.1)"
                ),
            ),
            Unreachable::Refused => (
                format!("nothing is listening at {address}"),
                "check that CouchDB is running and not restarting: docker compose ps; \
                 docker compose logs couchdb"
                    .to_owned(),
            ),
            Unreachable::Timeout => (
                format!("{address} did not answer in time"),
                "CouchDB may be overloaded or still starting, or a firewall drops the \
                 connection; check docker compose logs couchdb"
                    .to_owned(),
            ),
            Unreachable::Other => return None,
        },
        CouchError::AdminRejected => (
            "CouchDB rejected the obsync admin credentials".to_owned(),
            format!(
                "the CouchDB password file no longer matches the one the CouchDB container \
                 was created with. With docker compose, recreate the whole project so that \
                 CouchDB picks up the current file: {RECREATE} (docs/08 §7.3)"
            ),
        ),
        _ => return None,
    })
}

/// Reads the initial administrator settings from the environment.
fn initial_admin_from_env() -> anyhow::Result<InitialAdmin> {
    let non_empty = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    };

    let username = non_empty(ENV_ADMIN_USERNAME).map_or_else(
        || DEFAULT_ADMIN_USERNAME.to_owned(),
        |name| name.trim().to_owned(),
    );
    let password = match (
        non_empty(ENV_ADMIN_PASSWORD),
        non_empty(ENV_ADMIN_PASSWORD_FILE),
    ) {
        (Some(_), Some(_)) => {
            anyhow::bail!("set only one of {ENV_ADMIN_PASSWORD} and {ENV_ADMIN_PASSWORD_FILE}")
        }
        (Some(password), None) => Some(Zeroizing::new(password)),
        (None, Some(path)) => {
            let contents =
                Zeroizing::new(std::fs::read_to_string(&path).with_context(|| {
                    format!("failed to read {ENV_ADMIN_PASSWORD_FILE} ({path})")
                })?);
            Some(Zeroizing::new(
                contents.trim_end_matches(['\r', '\n']).to_owned(),
            ))
        }
        (None, None) => None,
    };
    Ok(InitialAdmin { username, password })
}

/// Shows a generated administrator password exactly once. Written straight
/// to stderr rather than through structured logging so that it never reaches
/// log pipelines as a field.
fn print_generated_admin_password(username: &str, password: &str) {
    let rule = "=".repeat(64);
    eprintln!(
        "\n{rule}\n  obsync: initial administrator created\n\n    username: {username}\n    \
         password: {password}\n\n  This password is shown only once.\n  \
         You will be asked to change it at first login.\n{rule}\n"
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    fn unreachable(kind: Unreachable) -> CouchError {
        CouchError::Unreachable {
            kind,
            detail: "GET /: test".to_owned(),
        }
    }

    #[test]
    fn startup_errors_name_the_cause_and_the_next_step() {
        let url = Url::parse("http://couchdb:5984").unwrap();
        let message = |error: CouchError| format!("{:#}", couchdb_not_ready(error, &url));

        let dns = message(unreachable(Unreachable::NameResolution));
        assert!(
            dns.starts_with(
                "CouchDB did not become ready: the host name `couchdb` cannot be resolved\n  hint: "
            ),
            "{dns}"
        );
        assert!(
            dns.contains("docker compose down && docker compose up -d"),
            "{dns}"
        );
        // The original error stays in the chain.
        assert!(dns.contains("CouchDB is unreachable (name resolution failed): GET /: test"));

        let refused = message(unreachable(Unreachable::Refused));
        assert!(
            refused.contains("nothing is listening at couchdb:5984"),
            "{refused}"
        );
        let timeout = message(unreachable(Unreachable::Timeout));
        assert!(
            timeout.contains("couchdb:5984 did not answer in time"),
            "{timeout}"
        );
        let rejected = message(CouchError::AdminRejected);
        assert!(
            rejected.contains("rejected the obsync admin credentials"),
            "{rejected}"
        );
        assert!(rejected.contains("hint:"), "{rejected}");

        let other = message(unreachable(Unreachable::Other));
        assert!(
            other.starts_with("CouchDB did not become ready: CouchDB is unreachable"),
            "{other}"
        );
        assert!(!other.contains("hint:"), "{other}");
    }

    #[test]
    fn default_port_is_shown_when_the_url_has_none() {
        let url = Url::parse("http://db.internal").unwrap();
        let (cause, _) = diagnose_couchdb(&unreachable(Unreachable::Refused), &url).unwrap();
        assert_eq!(cause, "nothing is listening at db.internal:80");
    }
}
