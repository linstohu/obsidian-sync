//! Management commands run on the host, e.g.
//! `docker compose exec obsync obsync device create ...`.
//!
//! They call the same services as the admin API and are recorded in the
//! audit log with actor `cli`. Passwords are never accepted as arguments
//! (they would leak through `ps` and shell history): they are read from
//! stdin or generated and shown once.

use std::{
    io::{BufRead as _, IsTerminal as _},
    path::Path,
};

/// `println!` that ignores write errors, so that piping into `head` or a
/// closed pager does not panic after the command has already succeeded.
macro_rules! outln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

use anyhow::Context as _;
use clap::{Args, Subcommand, ValueEnum};
use zeroize::Zeroizing;

use super::{ConfigArgs, open_store};
use crate::{
    config::Config,
    crypto::{MasterKey, PasswordHasher},
    domain::{
        device::{Access, Platform},
        time::now_ms,
    },
    observe,
    service::{
        self, Actor,
        admins::PasswordSet,
        devices::{IssuedDevice, NewDeviceRequest},
    },
    store::{MasterKeyCheck, Store},
};

#[derive(Debug, Subcommand)]
pub(super) enum AdminCommand {
    /// Create an administrator.
    Create {
        username: String,
        #[command(flatten)]
        password: PasswordArgs,
    },
    /// Set a new password and end all of the administrator's sessions.
    ResetPassword {
        username: String,
        #[command(flatten)]
        password: PasswordArgs,
    },
    /// List administrators.
    List,
}

#[derive(Debug, Args)]
pub(super) struct PasswordArgs {
    /// Read the password from the first line of stdin instead of generating
    /// one. A generated password must be changed at first login.
    #[arg(long)]
    password_stdin: bool,
}

#[derive(Debug, Subcommand)]
pub(super) enum UserCommand {
    /// Create a user (a person whose vaults are synced; users never log in).
    Create {
        /// Short name: a-z, 0-9 and '-'; prefixes device logins.
        name: String,
        /// Name shown in the console; defaults to the short name.
        #[arg(long)]
        display_name: Option<String>,
    },
    /// List users.
    List,
}

#[derive(Debug, Subcommand)]
pub(super) enum VaultCommand {
    /// Create a vault. The CouchDB database is created by the reconciler.
    Create {
        /// Vault name, e.g. "Notes".
        name: String,
        /// Owner; may be omitted when only one user exists.
        #[arg(long)]
        user: Option<String>,
    },
    /// List vaults.
    List,
    /// Delete all data of a vault on the server. The reconciler deletes and
    /// recreates the database; devices keep their credentials.
    Reset {
        /// Vault name.
        name: String,
        /// Owner; may be omitted when only one user exists.
        #[arg(long)]
        user: Option<String>,
        /// Confirm that all synced data of the vault on the server is deleted.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub(super) enum DeviceCommand {
    /// Add a device to a vault and print its connection settings once.
    Create(DeviceCreateArgs),
    /// Issue a new token; the old one stops working immediately.
    RotateToken {
        /// Device login.
        login: String,
    },
    /// List devices.
    List,
}

#[derive(Debug, Args)]
pub(super) struct DeviceCreateArgs {
    /// Device name, e.g. "Alice's iPhone".
    name: String,
    /// Vault the device syncs.
    #[arg(long)]
    vault: String,
    /// Vault owner; may be omitted when only one user exists.
    #[arg(long)]
    user: Option<String>,
    #[arg(long, value_enum)]
    platform: Option<PlatformArg>,
    /// Allow pulling changes only.
    #[arg(long)]
    read_only: bool,
    /// Login to use instead of one derived from the user and device names.
    #[arg(long)]
    login: Option<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PlatformArg {
    Iphone,
    Ipad,
    Android,
    Mac,
    Windows,
    Linux,
    Other,
}

impl From<PlatformArg> for Platform {
    fn from(value: PlatformArg) -> Self {
        match value {
            PlatformArg::Iphone => Self::Iphone,
            PlatformArg::Ipad => Self::Ipad,
            PlatformArg::Android => Self::Android,
            PlatformArg::Mac => Self::Mac,
            PlatformArg::Windows => Self::Windows,
            PlatformArg::Linux => Self::Linux,
            PlatformArg::Other => Self::Other,
        }
    }
}

/// Loads the configuration with logging limited to warnings, so that
/// command output stays readable. `RUST_LOG` still takes precedence.
fn prepare_quiet(args: &ConfigArgs) -> anyhow::Result<Config> {
    let config = Config::load(&args.config)?;
    config.validate()?;
    let mut log = config.log.clone();
    log.level = "warn".to_owned();
    observe::logging::init(&log)?;
    Ok(config)
}

/// Loads the master key and checks it against the control store. Never
/// generates a key: that only happens on first `serve`.
async fn verified_master_key(config: &Config, store: &Store) -> anyhow::Result<MasterKey> {
    anyhow::ensure!(
        store.has_master_key().await?,
        "this installation has not been initialised; start `obsync serve` once first"
    );
    let key = MasterKey::load(&config.storage.master_key_file)?;
    match store.verify_master_key(&key).await? {
        MasterKeyCheck::Verified => Ok(key),
        MasterKeyCheck::Initialised => anyhow::bail!("master key check was missing"),
    }
}

fn read_password(args: &PasswordArgs) -> anyhow::Result<Option<Zeroizing<String>>> {
    if !args.password_stdin {
        return Ok(None);
    }
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        eprintln!("Password (input is visible; prefer piping it in): ");
    }
    let mut line = Zeroizing::new(String::new());
    stdin
        .lock()
        .read_line(&mut line)
        .context("failed to read the password from stdin")?;
    let password = Zeroizing::new(line.trim_end_matches(['\r', '\n']).to_owned());
    anyhow::ensure!(!password.is_empty(), "no password on stdin");
    Ok(Some(password))
}

pub(super) async fn admin(args: ConfigArgs, command: AdminCommand) -> anyhow::Result<()> {
    let config = prepare_quiet(&args)?;
    let store = open_store(&config).await?;
    let hasher = PasswordHasher::production();
    let result = match command {
        AdminCommand::Create { username, password } => {
            let password = read_password(&password)?;
            let set = service::admins::create(
                &store,
                &hasher,
                Actor::Cli,
                &username,
                password.as_deref().map(String::as_str),
            )
            .await?;
            print_password_set("administrator created", &username, set);
            Ok(())
        }
        AdminCommand::ResetPassword { username, password } => {
            let password = read_password(&password)?;
            let set = service::admins::reset_password(
                &store,
                &hasher,
                Actor::Cli,
                &username,
                password.as_deref().map(String::as_str),
            )
            .await?;
            print_password_set(
                "password reset; all sessions of this administrator ended",
                &username,
                set,
            );
            Ok(())
        }
        AdminCommand::List => {
            let admins = service::admins::list(&store).await?;
            let rows = admins
                .iter()
                .map(|a| {
                    vec![
                        a.username.clone(),
                        if a.must_change_password { "yes" } else { "no" }.to_owned(),
                        ago(Some(a.created_at)),
                        ago(a.last_login_at),
                    ]
                })
                .collect();
            print_table(
                &["USERNAME", "MUST CHANGE PASSWORD", "CREATED", "LAST LOGIN"],
                rows,
            );
            Ok(())
        }
    };
    store.close().await;
    result
}

fn print_password_set(what: &str, username: &str, set: PasswordSet) {
    outln!("{what}: {username}");
    if let Some(password) = set.generated_password {
        outln!();
        outln!("  password: {}", password.as_str());
        outln!();
        outln!("This password is shown only once and must be changed at first login.");
    }
}

pub(super) async fn user(args: ConfigArgs, command: UserCommand) -> anyhow::Result<()> {
    let config = prepare_quiet(&args)?;
    let store = open_store(&config).await?;
    let result = match command {
        UserCommand::Create { name, display_name } => {
            service::users::create(&store, Actor::Cli, &name, display_name.as_deref())
                .await
                .map(|user| outln!("user created: {} ({})", user.name, user.display_name))
        }
        UserCommand::List => service::users::list(&store).await.map(|users| {
            let rows = users
                .into_iter()
                .map(|u| {
                    vec![
                        u.name,
                        u.display_name,
                        u.status,
                        u.vaults.to_string(),
                        u.devices.to_string(),
                    ]
                })
                .collect();
            print_table(
                &["NAME", "DISPLAY NAME", "STATUS", "VAULTS", "DEVICES"],
                rows,
            );
        }),
    };
    store.close().await;
    result.map_err(Into::into)
}

pub(super) async fn vault(args: ConfigArgs, command: VaultCommand) -> anyhow::Result<()> {
    let config = prepare_quiet(&args)?;
    let store = open_store(&config).await?;
    let result = async {
        match command {
            VaultCommand::Create { name, user } => {
                let key = verified_master_key(&config, &store).await?;
                let (user, vault) =
                    service::vaults::create(&store, &key, Actor::Cli, user.as_deref(), &name)
                        .await?;
                outln!("vault created: {} (user {})", vault.name, user.name);
                outln!("  database: {}", vault.couch_db);
                outln!("  state:    {}", vault.state);
                outln!();
                outln!(
                    "Add devices with: obsync device create <device name> --vault {} --user {}",
                    shell_quote(&vault.name),
                    user.name
                );
            }
            VaultCommand::Reset { name, user, yes } => {
                if !yes {
                    anyhow::bail!(
                        "resetting deletes all data of the vault on the server; \
                         run again with --yes to confirm"
                    );
                }
                let vault =
                    service::vaults::reset(&store, Actor::Cli, user.as_deref(), &name).await?;
                outln!("vault reset requested: {}", vault.name);
                outln!("  database: {}", vault.couch_db);
                outln!();
                outln!("The reconciler empties the database within a few seconds;");
                outln!("check with: obsync vault list");
                outln!();
                outln!("Then, in Self-hosted LiveSync:");
                outln!("  1. on the device that holds the complete notes, overwrite the server");
                outln!("     with this device's files;");
                outln!("  2. on every other device, fetch everything from the server again.");
            }
            VaultCommand::List => {
                let rows = service::vaults::list(&store)
                    .await?
                    .into_iter()
                    .map(|v| {
                        vec![
                            v.user_name,
                            v.name,
                            v.state,
                            v.devices.to_string(),
                            v.couch_db,
                            v.last_error.unwrap_or_default(),
                        ]
                    })
                    .collect();
                print_table(
                    &[
                        "USER",
                        "VAULT",
                        "STATE",
                        "DEVICES",
                        "DATABASE",
                        "LAST ERROR",
                    ],
                    rows,
                );
            }
        }
        anyhow::Ok(())
    }
    .await;
    store.close().await;
    result
}

pub(super) async fn device(args: ConfigArgs, command: DeviceCommand) -> anyhow::Result<()> {
    let config = prepare_quiet(&args)?;
    let store = open_store(&config).await?;
    let public_url = &config.sync.public_url;
    let result = async {
        match command {
            DeviceCommand::Create(args) => {
                let issued = service::devices::create(
                    &store,
                    Actor::Cli,
                    public_url,
                    &NewDeviceRequest {
                        user_name: args.user.as_deref(),
                        vault_name: &args.vault,
                        name: &args.name,
                        platform: args.platform.map(Into::into),
                        access: if args.read_only {
                            Access::ReadOnly
                        } else {
                            Access::ReadWrite
                        },
                        login: args.login.as_deref(),
                    },
                )
                .await?;
                print_connection("device created", &issued);
            }
            DeviceCommand::RotateToken { login } => {
                let issued =
                    service::devices::rotate_token(&store, Actor::Cli, public_url, &login).await?;
                print_connection("token rotated; the previous token no longer works", &issued);
            }
            DeviceCommand::List => {
                let rows = service::devices::list(&store)
                    .await?
                    .into_iter()
                    .map(|d| {
                        vec![
                            d.login,
                            d.name,
                            format!("{}/{}", d.user_name, d.vault_name),
                            d.access,
                            d.status,
                            ago(d.last_seen_at),
                            d.last_ip.unwrap_or_default(),
                        ]
                    })
                    .collect();
                print_table(
                    &[
                        "LOGIN",
                        "NAME",
                        "VAULT",
                        "ACCESS",
                        "STATUS",
                        "LAST SEEN",
                        "LAST IP",
                    ],
                    rows,
                );
            }
        }
        anyhow::Ok(())
    }
    .await;
    store.close().await;
    result
}

fn print_connection(what: &str, issued: &IssuedDevice) {
    let info = &issued.connection;
    outln!(
        "{what}: {} ({}/{})",
        info.username,
        issued.user_name,
        issued.vault_name
    );
    outln!();
    outln!("Enter in Self-hosted LiveSync (Remote type: CouchDB):");
    outln!();
    outln!("  URI:           {}", info.server_url);
    outln!("  Username:      {}", info.username);
    outln!("  Password:      {}", info.password.as_str());
    outln!("  Database name: {}", info.database);
    outln!();
    outln!("The password is shown only once. If it is lost, rotate the token.");
    if issued.vault_state != "ready" {
        outln!(
            "Note: the vault is `{}`; sync starts working once it is ready.",
            issued.vault_state
        );
    }
}

/// Quotes a value for display in a suggested shell command.
fn shell_quote(value: &str) -> String {
    if value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', r"'\''"))
    }
}

/// Writes a backup of the control store (docs/08 §7.1). Does not migrate.
pub(super) async fn backup(args: ConfigArgs, output: &Path) -> anyhow::Result<()> {
    let config = prepare_quiet(&args)?;
    let path = &config.storage.path;
    let store = Store::open_existing(path)
        .await
        .with_context(|| format!("failed to open control store {}", path.display()))?;
    let result = async {
        let key = if store.has_master_key().await? {
            Some(verified_master_key(&config, &store).await?)
        } else {
            None
        };
        Ok::<_, anyhow::Error>(service::backup::create(&store, key.as_ref(), output).await?)
    }
    .await;
    store.close().await;
    let backup = result?;

    let m = &backup.manifest;
    outln!("control store backed up");
    outln!("  created:      {}", m.created_at);
    outln!("  schema:       {}", m.schema_version);
    outln!(
        "  contents:     {} admins, {} users, {} vaults, {} devices",
        m.counts.admins,
        m.counts.users,
        m.counts.vaults,
        m.counts.devices
    );
    outln!(
        "  master key:   {} (not included; keep it separately)",
        m.master_key_fingerprint
            .as_deref()
            .unwrap_or("none recorded")
    );
    outln!("{}", backup.dir.display());
    Ok(())
}

/// Restores the control store from a backup (docs/08 §7.2).
pub(super) async fn restore(
    args: ConfigArgs,
    source: &Path,
    master_key: Option<&Path>,
    force: bool,
) -> anyhow::Result<()> {
    let config = prepare_quiet(&args)?;
    let restored = service::backup::restore(
        source,
        service::backup::RestoreTarget {
            store: &config.storage.path,
            master_key_file: &config.storage.master_key_file,
            install_master_key: master_key,
            force,
        },
    )
    .await?;

    let m = &restored.manifest;
    outln!("control store restored from the backup of {}", m.created_at);
    outln!(
        "  contents:     {} admins, {} users, {} vaults, {} devices",
        m.counts.admins,
        m.counts.users,
        m.counts.vaults,
        m.counts.devices
    );
    if restored.master_key_installed {
        outln!(
            "  master key:   installed at {}",
            config.storage.master_key_file.display()
        );
    }
    if let Some(aside) = &restored.moved_aside {
        outln!("  replaced store moved to {}", aside.display());
    }
    if restored.migration_pending {
        outln!("  the backup uses an older schema; `obsync serve` migrates it on start");
    }
    outln!();
    outln!("Start obsync; the reconciler then brings CouchDB in line with the restored store.");
    Ok(())
}

/// Coarse relative time, e.g. `3m ago`; `-` when absent.
fn ago(ms: Option<i64>) -> String {
    let Some(ms) = ms else {
        return "-".to_owned();
    };
    let seconds = (now_ms() - ms).max(0) / 1000;
    match seconds {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", seconds / 60),
        3600..86_400 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

/// Prints left-aligned columns; widths are measured in characters.
fn print_table(headers: &[&str], rows: Vec<Vec<String>>) {
    if rows.is_empty() {
        outln!("(none)");
        return;
    }
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let line = |cells: &mut dyn Iterator<Item = &str>| {
        let rendered: Vec<String> = cells
            .zip(&widths)
            .map(|(cell, width)| format!("{cell}{}", " ".repeat(width - cell.chars().count())))
            .collect();
        outln!("{}", rendered.join("  ").trim_end());
    };
    line(&mut headers.iter().copied());
    for row in &rows {
        line(&mut row.iter().map(String::as_str));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("Notes"), "Notes");
        assert_eq!(shell_quote("Work Notes"), "'Work Notes'");
        assert_eq!(shell_quote("Bob's"), r"'Bob'\''s'");
    }
}
