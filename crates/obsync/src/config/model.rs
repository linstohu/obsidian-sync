//! Configuration schema. Every table rejects unknown keys.

use std::{net::SocketAddr, path::PathBuf, time::Duration};

use bytesize::ByteSize;
use ipnet::IpNet;
use serde::Deserialize;
use url::Url;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub sync: SyncConfig,
    pub admin: AdminConfig,
    #[serde(default)]
    pub couchdb: CouchDbConfig,
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub log: LogConfig,
}

// ---------------------------------------------------------------- sync plane

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncConfig {
    #[serde(default = "defaults::sync_listen")]
    pub listen: SocketAddr,
    /// Address devices use to reach the sync plane; written into connection info.
    pub public_url: Url,
    #[serde(default)]
    pub trusted_proxies: Vec<IpNet>,
    #[serde(default = "defaults::cors_origins")]
    pub cors_origins: Vec<String>,
    #[serde(default)]
    pub cors_extra_headers: Vec<String>,
    #[serde(default = "defaults::max_request_body")]
    pub max_request_body: ByteSize,
    #[serde(default)]
    pub limits: SyncLimits,
    #[serde(default)]
    pub auth_budget: SyncAuthBudget,
    #[serde(default)]
    pub breaker: BreakerConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SyncLimits {
    pub rate_per_second: u32,
    pub burst: u32,
    pub max_in_flight: u32,
    pub max_longpoll: u32,
}

impl Default for SyncLimits {
    fn default() -> Self {
        Self {
            rate_per_second: 20,
            burst: 200,
            max_in_flight: 16,
            max_longpoll: 2,
        }
    }
}

/// "At most `failures` failures within `window`".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowRule {
    pub failures: u32,
    #[serde(with = "humantime_serde")]
    pub window: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeakAlertRule {
    pub distinct_ips: u32,
    #[serde(with = "humantime_serde")]
    pub window: Duration,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SyncAuthBudget {
    pub ip: WindowRule,
    pub login_ip: WindowRule,
    pub leak_alert: LeakAlertRule,
    #[serde(with = "humantime_serde")]
    pub lock_initial: Duration,
    #[serde(with = "humantime_serde")]
    pub lock_max: Duration,
}

impl Default for SyncAuthBudget {
    fn default() -> Self {
        Self {
            ip: WindowRule {
                failures: 20,
                window: Duration::from_secs(10 * 60),
            },
            login_ip: WindowRule {
                failures: 5,
                window: Duration::from_secs(10 * 60),
            },
            leak_alert: LeakAlertRule {
                distinct_ips: 3,
                window: Duration::from_secs(60 * 60),
            },
            lock_initial: Duration::from_secs(60),
            lock_max: Duration::from_secs(60 * 60),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BreakerConfig {
    #[serde(with = "humantime_serde")]
    pub window: Duration,
    pub min_requests: u32,
    pub failure_ratio: f64,
    pub consecutive_connect_failures: u32,
    #[serde(with = "humantime_serde")]
    pub open_initial: Duration,
    #[serde(with = "humantime_serde")]
    pub open_max: Duration,
}

impl Default for BreakerConfig {
    fn default() -> Self {
        Self {
            window: Duration::from_secs(30),
            min_requests: 20,
            failure_ratio: 0.5,
            consecutive_connect_failures: 5,
            open_initial: Duration::from_secs(15),
            open_max: Duration::from_secs(2 * 60),
        }
    }
}

// --------------------------------------------------------------- admin plane

/// How the admin plane is exposed. Deliberately has no default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AdminAccess {
    /// Only clients inside `admin.allowed_cidrs` can reach the admin plane.
    Private,
    /// Anyone can reach the login page; HTTPS via a trusted proxy is mandatory.
    Public,
}

impl std::fmt::Display for AdminAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Private => "private",
            Self::Public => "public",
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminConfig {
    #[serde(default = "defaults::admin_listen")]
    pub listen: SocketAddr,
    pub access: AdminAccess,
    #[serde(default)]
    pub allowed_cidrs: Vec<IpNet>,
    #[serde(default)]
    pub public_url: Option<Url>,
    #[serde(default)]
    pub trusted_proxies: Vec<IpNet>,
    #[serde(default)]
    pub metrics_cidrs: Vec<IpNet>,
    #[serde(default = "defaults::session_idle", with = "humantime_serde")]
    pub session_idle: Duration,
    #[serde(default = "defaults::session_max", with = "humantime_serde")]
    pub session_max: Duration,
    #[serde(default = "defaults::reauth_window", with = "humantime_serde")]
    pub reauth_window: Duration,
    #[serde(default)]
    pub login_budget: AdminLoginBudget,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurgeRule {
    pub failures: u32,
    #[serde(with = "humantime_serde")]
    pub window: Duration,
    #[serde(with = "humantime_serde")]
    pub max_delay: Duration,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AdminLoginBudget {
    pub ip: WindowRule,
    pub global_surge: SurgeRule,
}

impl Default for AdminLoginBudget {
    fn default() -> Self {
        Self {
            ip: WindowRule {
                failures: 10,
                window: Duration::from_secs(10 * 60),
            },
            global_surge: SurgeRule {
                failures: 30,
                window: Duration::from_secs(60),
                max_delay: Duration::from_secs(5),
            },
        }
    }
}

// ------------------------------------------------------------ infrastructure

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CouchDbConfig {
    pub url: Url,
    pub admin_user: String,
    /// Generated on first start when missing; CouchDB must read the same file.
    pub admin_password_file: PathBuf,
}

impl Default for CouchDbConfig {
    fn default() -> Self {
        Self {
            url: defaults::couchdb_url(),
            admin_user: "admin".to_owned(),
            admin_password_file: PathBuf::from("/secrets/couchdb_admin_password"),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageConfig {
    pub path: PathBuf,
    /// Generated on first start when missing and the store is new.
    pub master_key_file: PathBuf,
    #[serde(with = "humantime_serde")]
    pub audit_retention: Duration,
    /// How long after the last backup the console reminds administrators
    /// to back up (docs/06 §3.1); zero turns the reminder off.
    #[serde(with = "humantime_serde")]
    pub backup_reminder: Duration,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            path: PathBuf::from("/data/obsync.db"),
            master_key_file: PathBuf::from("/data/master_key"),
            audit_retention: Duration::from_secs(180 * 24 * 60 * 60),
            backup_reminder: Duration::from_secs(30 * 24 * 60 * 60),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    #[default]
    Json,
    Pretty,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LogConfig {
    /// `tracing` filter directive, e.g. `info` or `obsync=debug,info`.
    pub level: String,
    pub format: LogFormat,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            level: "info".to_owned(),
            format: LogFormat::Json,
        }
    }
}

mod defaults {
    use std::{
        net::{Ipv4Addr, SocketAddr},
        time::Duration,
    };

    use bytesize::ByteSize;
    use url::Url;

    pub(super) fn sync_listen() -> SocketAddr {
        (Ipv4Addr::UNSPECIFIED, 8080).into()
    }

    pub(super) fn admin_listen() -> SocketAddr {
        (Ipv4Addr::UNSPECIFIED, 8081).into()
    }

    pub(super) fn cors_origins() -> Vec<String> {
        [
            "app://obsidian.md",
            "capacitor://localhost",
            "http://localhost",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }

    pub(super) fn max_request_body() -> ByteSize {
        ByteSize::mib(64)
    }

    pub(super) fn session_idle() -> Duration {
        Duration::from_secs(30 * 60)
    }

    pub(super) fn session_max() -> Duration {
        Duration::from_secs(12 * 60 * 60)
    }

    pub(super) fn reauth_window() -> Duration {
        Duration::from_secs(5 * 60)
    }

    #[expect(clippy::expect_used, reason = "constant, known-valid URL")]
    pub(super) fn couchdb_url() -> Url {
        Url::parse("http://couchdb:5984").expect("default CouchDB URL is valid")
    }
}
