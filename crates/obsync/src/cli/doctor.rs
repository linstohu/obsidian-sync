//! `obsync doctor`: read-only checks of an installation, each with a
//! verdict and, for problems, the next step. See
//! `docs/08-deployment-operations.md` §4.1.
//!
//! Nothing here writes: no secret is generated, the control store is not
//! migrated, CouchDB is not changed and no audit event is recorded. Details
//! name files and fingerprints, never secrets.

use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
    time::Duration,
};

use url::Url;
use zeroize::Zeroizing;

use crate::{
    bootstrap,
    config::Config,
    couch::{self, CouchAdmin, CouchError, Unreachable},
    crypto::MasterKey,
    reconcile,
    store::{Store, StoreError},
};

/// Per request to CouchDB with the admin credentials.
const COUCHDB_TIMEOUT: Duration = Duration::from_secs(5);
/// For the anonymous probe of the public host's CouchDB port.
pub(super) const EXPOSURE_TIMEOUT: Duration = Duration::from_secs(3);
/// For connecting to obsync's own listeners.
const LISTENER_TIMEOUT: Duration = Duration::from_secs(1);
/// The port CouchDB listens on by default.
const COUCHDB_PORT: u16 = 5984;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
    /// An earlier check failed, so this one cannot run.
    Skip,
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `pad` so that width and alignment apply.
        f.pad(match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
            Self::Skip => "skip",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Check {
    pub status: Status,
    pub name: &'static str,
    pub detail: String,
    pub hint: Option<String>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub checks: Vec<Check>,
}

impl Report {
    pub fn count(&self, status: Status) -> usize {
        self.checks.iter().filter(|c| c.status == status).count()
    }

    fn push(&mut self, status: Status, name: &'static str, detail: impl Into<String>) {
        self.checks.push(Check {
            status,
            name,
            detail: detail.into(),
            hint: None,
        });
    }

    fn ok(&mut self, name: &'static str, detail: impl Into<String>) {
        self.push(Status::Ok, name, detail);
    }

    fn warn(&mut self, name: &'static str, detail: impl Into<String>) {
        self.push(Status::Warn, name, detail);
    }

    fn fail(&mut self, name: &'static str, detail: impl Into<String>) {
        self.push(Status::Fail, name, detail);
    }

    fn skip(&mut self, name: &'static str, detail: impl Into<String>) {
        self.push(Status::Skip, name, detail);
    }

    /// Attaches a next step to the last check.
    fn hint(&mut self, hint: impl Into<String>) {
        if let Some(last) = self.checks.last_mut() {
            last.hint = Some(hint.into());
        }
    }
}

/// `obsync doctor`: prints one line per check (and its hint) to stdout and
/// fails when any check failed.
pub(super) async fn main(config_path: &Path) -> anyhow::Result<()> {
    let report = run(config_path).await;
    let mut out = String::new();
    for check in &report.checks {
        out.push_str(&format!(
            "{:<5} {:<14} {}\n",
            check.status, check.name, check.detail
        ));
        if let Some(hint) = &check.hint {
            out.push_str(&format!("{:<20} hint: {hint}\n", ""));
        }
    }
    let (failed, warned) = (report.count(Status::Fail), report.count(Status::Warn));
    out.push_str(&format!("\n{failed} failed, {warned} warning(s)\n"));
    {
        use std::io::Write as _;
        let _ = std::io::stdout().write_all(out.as_bytes());
    }
    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}

/// Runs every check against the configuration at `config_path`.
pub async fn run(config_path: &Path) -> Report {
    let mut report = Report::default();
    let config = match Config::load(config_path).and_then(|c| c.validate().map(|w| (c, w))) {
        Ok((config, warnings)) => {
            report.ok("config", config_path.display().to_string());
            for warning in warnings {
                report.warn("config", warning);
            }
            config
        }
        Err(error) => {
            report.fail("config", error.to_string());
            report.hint("fix the configuration (docs/08 §3); the other checks need it");
            return report;
        }
    };

    let password = check_couchdb_password(&mut report, &config);
    let store = open_store(&config).await;
    check_master_key(
        &mut report,
        &config,
        store.as_ref().ok().and_then(Option::as_ref),
    )
    .await;
    let store = check_store(&mut report, &config, store).await;
    let couch = check_couchdb(&mut report, &config, password).await;
    check_node_config(&mut report, couch.as_ref()).await;
    check_vaults(&mut report, store.as_ref()).await;
    check_exposure(&mut report, &config).await;
    check_listeners(&mut report, &config).await;
    if let Some(store) = store {
        store.close().await;
    }
    report
}

/// The cause in words and the next step for the CouchDB errors that have
/// one; shared with `serve`'s startup error (docs/08 §3.1).
pub fn diagnose_couchdb(error: &CouchError, url: &Url) -> Option<(String, String)> {
    let host = url.host_str().unwrap_or("?");
    let address = format!(
        "{host}:{}",
        url.port_or_known_default().unwrap_or(COUCHDB_PORT)
    );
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
                "CouchDB may be stopped (with docker compose, looking up a stopped \
                 container's name can hang), still starting or overloaded, or a firewall \
                 drops the connection; check docker compose ps and docker compose logs couchdb"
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

// ------------------------------------------------------------------ secrets

fn check_couchdb_password(report: &mut Report, config: &Config) -> Option<Zeroizing<String>> {
    let path = &config.couchdb.admin_password_file;
    if !path.exists() {
        report.warn(
            "secrets",
            format!(
                "CouchDB admin password file {} does not exist yet",
                path.display()
            ),
        );
        report.hint("obsync serve generates it on first start");
        return None;
    }
    match bootstrap::read_secret(path) {
        Ok(password) => {
            report.ok(
                "secrets",
                format!("CouchDB admin password file {}", path.display()),
            );
            check_mode(report, path);
            Some(password)
        }
        Err(error) => {
            report.fail("secrets", error.to_string());
            None
        }
    }
}

async fn check_master_key(report: &mut Report, config: &Config, store: Option<&Store>) {
    let path = &config.storage.master_key_file;
    let recorded = match store {
        Some(store) => store.has_master_key().await.ok(),
        None => Some(false),
    };
    if !path.exists() {
        if recorded == Some(true) {
            report.fail(
                "secrets",
                bootstrap::BootstrapError::MasterKeyMissing(path.clone()).to_string(),
            );
            report.hint(
                "restore the master key file from where you exported it (docs/08 §7.3); \
                 obsync refuses to start without it",
            );
        } else {
            report.warn(
                "secrets",
                format!("master key {} does not exist yet", path.display()),
            );
            report.hint("obsync serve generates it on first start; back it up afterwards");
        }
        return;
    }
    let key = match MasterKey::load(path) {
        Ok(key) => key,
        Err(error) => {
            report.fail("secrets", error.to_string());
            return;
        }
    };
    let described = format!("master key {} ({})", path.display(), key.fingerprint());
    // Only a recorded key is verified: verifying an unrecorded one would
    // record it, and doctor never writes.
    match (store, recorded) {
        (Some(store), Some(true)) => match store.verify_master_key(&key).await {
            Ok(_) => report.ok("secrets", format!("{described}, matches the control store")),
            Err(StoreError::MasterKeyMismatch) => {
                report.fail(
                    "secrets",
                    format!("{described} does not match the control store"),
                );
                report.hint(
                    "put back the master key file that belongs to this control store \
                     (docs/08 §7.3)",
                );
            }
            Err(error) => report.fail("secrets", format!("{described}: {error}")),
        },
        _ => report.ok(
            "secrets",
            format!("{described}, not yet recorded in the control store"),
        ),
    }
    check_mode(report, path);
}

/// Warns when a secret file can be read by anyone but its owner.
fn check_mode(report: &mut Report, path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Ok(metadata) = std::fs::metadata(path) {
            let mode = metadata.permissions().mode() & 0o777;
            if mode & 0o077 != 0 {
                report.warn(
                    "secrets",
                    format!(
                        "{} has mode {mode:o}; others than its owner can read it",
                        path.display()
                    ),
                );
                report.hint(format!("chmod 600 {}", path.display()));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (report, path);
}

// -------------------------------------------------------------------- store

/// `Ok(None)` when the store does not exist yet.
async fn open_store(config: &Config) -> Result<Option<Store>, StoreError> {
    match Store::open_existing(&config.storage.path).await {
        Ok(store) => Ok(Some(store)),
        Err(StoreError::Missing(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

async fn check_store(
    report: &mut Report,
    config: &Config,
    opened: Result<Option<Store>, StoreError>,
) -> Option<Store> {
    let path = config.storage.path.display();
    let store = match opened {
        Ok(Some(store)) => store,
        Ok(None) => {
            report.warn("store", format!("{path} does not exist yet"));
            report.hint("obsync serve creates it on first start");
            return None;
        }
        Err(error) => {
            report.fail("store", format!("{path}: {error}"));
            return None;
        }
    };
    let version = match store.schema_version().await {
        Ok(version) => version,
        Err(error) => {
            report.fail("store", format!("{path}: {error}"));
            return Some(store);
        }
    };
    let supported = Store::supported_schema_version();
    if version > supported {
        report.fail(
            "store",
            format!("{path} has schema version {version}; this obsync supports up to {supported}"),
        );
        report.hint("this obsync is older than the data; run the version that wrote it");
        return Some(store);
    }
    match store.inventory().await {
        Ok(inventory) => {
            report.ok(
                "store",
                format!(
                    "{path}, schema version {version}, {} administrator(s), {} vault(s), \
                     {} device(s)",
                    inventory.admins, inventory.vaults, inventory.devices
                ),
            );
            if inventory.admins == 0 {
                report.warn("store", "no administrator exists yet");
                report.hint("obsync serve creates the initial administrator on start");
            }
        }
        Err(error) => report.fail("store", format!("{path}: {error}")),
    }
    if version < supported {
        report.warn(
            "store",
            format!("schema version {version} is older than {supported}"),
        );
        report.hint("obsync serve migrates it on start, after writing a snapshot");
    }
    Some(store)
}

// ------------------------------------------------------------------ couchdb

async fn check_couchdb(
    report: &mut Report,
    config: &Config,
    password: Option<Zeroizing<String>>,
) -> Option<CouchAdmin> {
    let url = &config.couchdb.url;
    let Some(password) = password else {
        report.skip("couchdb", "the CouchDB admin password file is not usable");
        return None;
    };
    let couch = match CouchAdmin::new(url.clone(), &config.couchdb.admin_user, &password) {
        Ok(couch) => couch.with_timeout(COUCHDB_TIMEOUT),
        Err(error) => {
            report.fail("couchdb", error.to_string());
            return None;
        }
    };
    drop(password);
    match couch.version().await {
        Ok(version) if reconcile::version_supported(&version) => {
            report.ok("couchdb", format!("{url}, CouchDB {version}"));
            Some(couch)
        }
        Ok(version) => {
            let (major, minor) = reconcile::MIN_COUCHDB_VERSION;
            report.fail(
                "couchdb",
                format!("CouchDB {version} is not supported; {major}.{minor} or newer is required"),
            );
            None
        }
        Err(error) => {
            match diagnose_couchdb(&error, url) {
                Some((cause, hint)) => {
                    report.fail("couchdb", cause);
                    report.hint(hint);
                }
                None => report.fail("couchdb", error.to_string()),
            }
            None
        }
    }
}

async fn check_node_config(report: &mut Report, couch: Option<&CouchAdmin>) {
    let Some(couch) = couch else {
        report.skip("couchdb-config", "CouchDB is not reachable");
        return;
    };
    let mut differing = Vec::new();
    for (section, key, expected) in reconcile::NODE_CONFIG {
        match couch.config(section, key).await {
            Ok(current) if current.as_deref() == Some(*expected) => {}
            Ok(current) => differing.push(format!(
                "{section}/{key} is {}, expected {expected}",
                current.as_deref().unwrap_or("unset")
            )),
            Err(error) => {
                report.warn("couchdb-config", error.to_string());
                return;
            }
        }
    }
    if differing.is_empty() {
        report.ok(
            "couchdb-config",
            format!("{} node settings as expected", reconcile::NODE_CONFIG.len()),
        );
    } else {
        report.warn("couchdb-config", differing.join("; "));
        report.hint(
            "a running obsync sets these within a minute; if they stay different, check \
             docker compose logs obsync",
        );
    }
}

// ------------------------------------------------------------------- vaults

async fn check_vaults(report: &mut Report, store: Option<&Store>) {
    let Some(store) = store else {
        report.skip("vaults", "the control store is not usable");
        return;
    };
    let vaults = match store.list_vaults().await {
        Ok(vaults) => vaults,
        Err(error) => {
            report.fail("vaults", error.to_string());
            return;
        }
    };
    let mut problems = 0;
    for vault in &vaults {
        let name = format!("{}/{}", vault.user_name, vault.name);
        if let Some(error) = &vault.last_error {
            problems += 1;
            report.warn(
                "vaults",
                format!("{name} ({}): last reconcile failed: {error}", vault.state),
            );
            report.hint(
                "the reconciler retries; see obsync vault list and docker compose logs obsync",
            );
        } else if !matches!(vault.state.as_str(), "ready" | "disabled") {
            problems += 1;
            report.warn("vaults", format!("{name} is {}", vault.state));
            report.hint(
                "this is normal for a few seconds after a change; if it stays, obsync is \
                 not running or cannot reach CouchDB",
            );
        }
    }
    if problems == 0 {
        report.ok(
            "vaults",
            match vaults.len() {
                0 => "no vaults yet".to_owned(),
                n => format!("{n} vault(s) ready"),
            },
        );
    }
}

// ----------------------------------------------------------------- exposure

async fn check_exposure(report: &mut Report, config: &Config) {
    let Some(target) = exposure_target(&config.sync.public_url) else {
        report.skip("exposure", "sync.public_url has no host");
        return;
    };
    match couch::answers_as_couchdb(&target, EXPOSURE_TIMEOUT).await {
        Ok(true) => {
            report.fail("exposure", format!("CouchDB answers at {target}"));
            report.hint(
                "CouchDB must never be published: remove its port mapping and restart \
                 (docs/08 §1)",
            );
        }
        Ok(false) => report.ok(
            "exposure",
            format!("something answers at {target}, but not CouchDB"),
        ),
        Err(_) => report.ok(
            "exposure",
            format!("CouchDB is not reachable at {target} from here"),
        ),
    }
}

/// `http://<public host>:5984/`.
pub(super) fn exposure_target(public_url: &Url) -> Option<Url> {
    let host = public_url.host_str()?;
    let mut target = Url::parse("http://localhost/").ok()?;
    target.set_host(Some(host)).ok()?;
    target.set_port(Some(COUCHDB_PORT)).ok()?;
    Some(target)
}

// ---------------------------------------------------------------- listeners

async fn check_listeners(report: &mut Report, config: &Config) {
    for (plane, listen) in [("sync", config.sync.listen), ("admin", config.admin.listen)] {
        let target = connect_target(listen);
        let connected =
            tokio::time::timeout(LISTENER_TIMEOUT, tokio::net::TcpStream::connect(target)).await;
        if matches!(connected, Ok(Ok(_))) {
            report.ok(
                "listeners",
                format!("{plane} plane accepts connections at {target}"),
            );
        } else {
            report.warn(
                "listeners",
                format!("nothing accepts connections at {target} ({plane} plane)"),
            );
            report.hint(
                "obsync is not running here; that is expected under docker compose run, \
                 otherwise see docker compose ps and docker compose logs obsync",
            );
        }
    }
}

/// Where to connect to reach a listener: the loopback address for a
/// wildcard listen address.
fn connect_target(listen: SocketAddr) -> SocketAddr {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, listen.port())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposure_target_uses_the_public_host_and_the_couchdb_port() {
        let url = |s: &str| Url::parse(s).unwrap();
        assert_eq!(
            exposure_target(&url("https://sync.example.com/"))
                .unwrap()
                .as_str(),
            "http://sync.example.com:5984/"
        );
        assert_eq!(
            exposure_target(&url("http://192.168.1.10:8080"))
                .unwrap()
                .as_str(),
            "http://192.168.1.10:5984/"
        );
        assert_eq!(
            exposure_target(&url("http://[::1]:8080")).unwrap().as_str(),
            "http://[::1]:5984/"
        );
    }

    #[test]
    fn wildcard_listeners_are_reached_over_loopback() {
        let addr = |s: &str| s.parse::<SocketAddr>().unwrap();
        assert_eq!(connect_target(addr("0.0.0.0:8080")), addr("127.0.0.1:8080"));
        assert_eq!(connect_target(addr("[::]:8081")), addr("[::1]:8081"));
        assert_eq!(connect_target(addr("10.0.0.2:8080")), addr("10.0.0.2:8080"));
    }

    #[test]
    fn hints_attach_to_the_last_check() {
        let mut report = Report::default();
        report.ok("a", "fine");
        report.fail("b", "broken");
        report.hint("fix it");
        assert_eq!(report.checks[0].hint, None);
        assert_eq!(report.checks[1].hint.as_deref(), Some("fix it"));
        assert_eq!(report.count(Status::Fail), 1);
        assert_eq!(report.count(Status::Ok), 1);
    }
}
