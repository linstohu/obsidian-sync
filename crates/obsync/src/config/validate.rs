//! Startup validation. See `docs/08-deployment-operations.md` §3.1.
//!
//! Problems that make the deployment unsafe or inconsistent are errors and
//! abort startup; questionable but workable settings are returned as warnings.

use std::{net::SocketAddr, path::PathBuf};

use ipnet::IpNet;
use url::Url;

use super::{AdminAccess, Config};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("configuration file not found: {}", .0.display())]
    NotFound(PathBuf),
    #[error("failed to load configuration: {0}")]
    Load(#[source] Box<figment::Error>),
    #[error("invalid configuration:\n{}", format_problems(.0))]
    Invalid(Vec<String>),
}

fn format_problems(problems: &[String]) -> String {
    problems
        .iter()
        .map(|problem| format!("  - {problem}"))
        .collect::<Vec<_>>()
        .join("\n")
}

impl Config {
    /// Validates cross-field rules. Returns warnings on success; all errors
    /// are reported together.
    pub fn validate(&self) -> Result<Vec<String>, ConfigError> {
        let mut errors = Vec::new();
        let mut warnings = Vec::new();

        self.validate_sync(&mut errors, &mut warnings);
        self.validate_admin(&mut errors, &mut warnings);
        self.validate_infrastructure(&mut errors);

        if listeners_conflict(self.sync.listen, self.admin.listen) {
            errors.push(format!(
                "sync.listen ({}) and admin.listen ({}) must not share a port",
                self.sync.listen, self.admin.listen
            ));
        }

        if errors.is_empty() {
            Ok(warnings)
        } else {
            Err(ConfigError::Invalid(errors))
        }
    }

    fn validate_sync(&self, errors: &mut Vec<String>, warnings: &mut Vec<String>) {
        let sync = &self.sync;
        match sync.public_url.scheme() {
            "https" => {}
            "http" => warnings.push(
                "sync.public_url is not HTTPS: device credentials will travel in clear text"
                    .to_owned(),
            ),
            other => errors.push(format!(
                "sync.public_url must use http or https, not `{other}`"
            )),
        }
        if sync.cors_origins.is_empty() {
            errors.push("sync.cors_origins must not be empty".to_owned());
        }
        if sync.max_request_body.as_u64() == 0 {
            errors.push("sync.max_request_body must be greater than zero".to_owned());
        }

        let limits = &sync.limits;
        for (name, value) in [
            ("sync.limits.rate_per_second", limits.rate_per_second),
            ("sync.limits.burst", limits.burst),
            ("sync.limits.max_in_flight", limits.max_in_flight),
            ("sync.limits.max_longpoll", limits.max_longpoll),
        ] {
            require_positive(errors, name, value);
        }

        let budget = &sync.auth_budget;
        require_rule(
            errors,
            "sync.auth_budget.ip",
            budget.ip.failures,
            budget.ip.window,
        );
        require_rule(
            errors,
            "sync.auth_budget.login_ip",
            budget.login_ip.failures,
            budget.login_ip.window,
        );
        require_rule(
            errors,
            "sync.auth_budget.leak_alert",
            budget.leak_alert.distinct_ips,
            budget.leak_alert.window,
        );
        if budget.lock_initial.is_zero() || budget.lock_initial > budget.lock_max {
            errors.push("sync.auth_budget requires 0 < lock_initial <= lock_max".to_owned());
        }

        let breaker = &sync.breaker;
        if breaker.window.is_zero() {
            errors.push("sync.breaker.window must be greater than zero".to_owned());
        }
        require_positive(errors, "sync.breaker.min_requests", breaker.min_requests);
        require_positive(
            errors,
            "sync.breaker.consecutive_connect_failures",
            breaker.consecutive_connect_failures,
        );
        if !(breaker.failure_ratio > 0.0 && breaker.failure_ratio <= 1.0) {
            errors.push("sync.breaker.failure_ratio must be in (0, 1]".to_owned());
        }
        if breaker.open_initial.is_zero() || breaker.open_initial > breaker.open_max {
            errors.push("sync.breaker requires 0 < open_initial <= open_max".to_owned());
        }
    }

    fn validate_admin(&self, errors: &mut Vec<String>, warnings: &mut Vec<String>) {
        let admin = &self.admin;
        match admin.access {
            AdminAccess::Private => {
                if admin.allowed_cidrs.is_empty() {
                    errors
                        .push("admin.access = \"private\" requires admin.allowed_cidrs".to_owned());
                }
                if let Some(net) = admin.allowed_cidrs.iter().find(|net| is_catch_all(net)) {
                    errors.push(format!(
                        "admin.allowed_cidrs contains {net}, which allows every address; \
                         use admin.access = \"public\" instead"
                    ));
                }
                if let Some(url) = &admin.public_url {
                    check_admin_url_scheme(errors, url);
                }
            }
            AdminAccess::Public => {
                match &admin.public_url {
                    None => errors
                        .push("admin.access = \"public\" requires admin.public_url".to_owned()),
                    Some(url) if url.scheme() != "https" => errors.push(
                        "admin.access = \"public\" requires an https:// admin.public_url"
                            .to_owned(),
                    ),
                    Some(_) => {}
                }
                if admin.trusted_proxies.is_empty() {
                    warnings.push(
                        "admin.access = \"public\" without admin.trusted_proxies: \
                         requests cannot be confirmed as HTTPS and will be rejected"
                            .to_owned(),
                    );
                }
                if !admin.allowed_cidrs.is_empty() {
                    warnings.push(
                        "admin.allowed_cidrs is ignored when admin.access = \"public\"".to_owned(),
                    );
                }
            }
        }

        for (name, value) in [
            ("admin.session_idle", admin.session_idle),
            ("admin.session_max", admin.session_max),
            ("admin.reauth_window", admin.reauth_window),
        ] {
            if value.is_zero() {
                errors.push(format!("{name} must be greater than zero"));
            }
        }
        if admin.session_idle > admin.session_max {
            errors.push("admin.session_idle must not exceed admin.session_max".to_owned());
        }

        let budget = &admin.login_budget;
        require_rule(
            errors,
            "admin.login_budget.ip",
            budget.ip.failures,
            budget.ip.window,
        );
        require_rule(
            errors,
            "admin.login_budget.global_surge",
            budget.global_surge.failures,
            budget.global_surge.window,
        );
    }

    fn validate_infrastructure(&self, errors: &mut Vec<String>) {
        // CouchDB lives on the internal network; TLS is out of scope.
        if self.couchdb.url.scheme() != "http" {
            errors.push(
                "couchdb.url must use http:// (CouchDB is only reached on the internal network)"
                    .to_owned(),
            );
        }
        if self.couchdb.admin_user.is_empty() {
            errors.push("couchdb.admin_user must not be empty".to_owned());
        }
        if self.log.level.trim().is_empty() {
            errors.push("log.level must not be empty".to_owned());
        }
        if self.storage.audit_retention < MIN_AUDIT_RETENTION {
            errors.push("storage.audit_retention must be at least 1 day".to_owned());
        }
        let reminder = self.storage.backup_reminder;
        if !reminder.is_zero() && reminder < MIN_BACKUP_REMINDER {
            errors.push("storage.backup_reminder must be 0s (off) or at least 1 day".to_owned());
        }
    }
}

/// Shortest accepted `storage.audit_retention`.
const MIN_AUDIT_RETENTION: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Shortest accepted `storage.backup_reminder` other than zero.
const MIN_BACKUP_REMINDER: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

fn check_admin_url_scheme(errors: &mut Vec<String>, url: &Url) {
    if !matches!(url.scheme(), "http" | "https") {
        errors.push("admin.public_url must use http or https".to_owned());
    }
}

fn require_positive(errors: &mut Vec<String>, name: &str, value: u32) {
    if value == 0 {
        errors.push(format!("{name} must be greater than zero"));
    }
}

fn require_rule(errors: &mut Vec<String>, name: &str, count: u32, window: std::time::Duration) {
    if count == 0 || window.is_zero() {
        errors.push(format!("{name} requires a positive count and window"));
    }
}

fn is_catch_all(net: &IpNet) -> bool {
    net.prefix_len() == 0
}

/// Two listeners conflict when they use the same port and their addresses
/// overlap (identical, or either is a wildcard address). Port 0 asks the OS
/// for an ephemeral port and never conflicts.
fn listeners_conflict(a: SocketAddr, b: SocketAddr) -> bool {
    a.port() != 0
        && a.port() == b.port()
        && (a.ip() == b.ip() || a.ip().is_unspecified() || b.ip().is_unspecified())
}

#[cfg(test)]
mod tests {
    use figment::{
        Figment,
        providers::{Format as _, Toml},
    };

    use super::*;

    const PRIVATE: &str = r#"
        [sync]
        public_url = "https://sync.example.com"

        [admin]
        access = "private"
        allowed_cidrs = ["127.0.0.1/32"]
    "#;

    fn parse(toml: &str) -> Result<Config, ConfigError> {
        Config::extract(Figment::from(Toml::string(toml)))
    }

    fn problems(toml: &str) -> Vec<String> {
        match parse(toml).expect("config parses").validate() {
            Err(ConfigError::Invalid(problems)) => problems,
            other => panic!("expected validation errors, got {other:?}"),
        }
    }

    #[test]
    fn minimal_private_config_is_valid_with_defaults() {
        let config = parse(PRIVATE).unwrap();
        assert_eq!(config.validate().unwrap(), Vec::<String>::new());
        assert_eq!(config.sync.listen.port(), 8080);
        assert_eq!(config.admin.listen.port(), 8081);
        assert_eq!(config.sync.limits.max_longpoll, 2);
        assert_eq!(config.sync.max_request_body.as_u64(), 64 * 1024 * 1024);
        assert_eq!(config.log.format, super::super::LogFormat::Json);
    }

    #[test]
    fn admin_access_is_required() {
        let error = parse(
            r#"
            [sync]
            public_url = "https://sync.example.com"
            [admin]
            allowed_cidrs = ["127.0.0.1/32"]
            "#,
        )
        .unwrap_err();
        assert!(error.to_string().contains("access"), "{error}");
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let error = parse(&format!("{PRIVATE}\nsurprise = true\n")).unwrap_err();
        assert!(matches!(error, ConfigError::Load(_)), "{error}");
    }

    #[test]
    fn couchdb_url_must_be_plain_http() {
        let problems = problems(&format!(
            "{PRIVATE}\n[couchdb]\nurl = \"https://couchdb:5984\"\n"
        ));
        assert!(
            problems
                .iter()
                .any(|p| p.contains("couchdb.url must use http://"))
        );
    }

    #[test]
    fn private_requires_cidrs() {
        let problems = problems(
            r#"
            [sync]
            public_url = "https://sync.example.com"
            [admin]
            access = "private"
            "#,
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("requires admin.allowed_cidrs"))
        );
    }

    #[test]
    fn private_rejects_catch_all_cidrs() {
        for cidr in ["0.0.0.0/0", "::/0"] {
            let problems = problems(&format!(
                r#"
                [sync]
                public_url = "https://sync.example.com"
                [admin]
                access = "private"
                allowed_cidrs = ["10.0.0.0/8", "{cidr}"]
                "#
            ));
            assert!(
                problems.iter().any(|p| p.contains("allows every address")),
                "{cidr}"
            );
        }
    }

    #[test]
    fn public_requires_https_url() {
        let missing = problems(
            r#"
            [sync]
            public_url = "https://sync.example.com"
            [admin]
            access = "public"
            trusted_proxies = ["10.0.0.1/32"]
            "#,
        );
        assert!(
            missing
                .iter()
                .any(|p| p.contains("requires admin.public_url"))
        );

        let plain = problems(
            r#"
            [sync]
            public_url = "https://sync.example.com"
            [admin]
            access = "public"
            public_url = "http://admin.example.com"
            trusted_proxies = ["10.0.0.1/32"]
            "#,
        );
        assert!(plain.iter().any(|p| p.contains("https://")));
    }

    #[test]
    fn public_without_trusted_proxies_warns() {
        let config = parse(
            r#"
            [sync]
            public_url = "https://sync.example.com"
            [admin]
            access = "public"
            public_url = "https://admin.example.com"
            "#,
        )
        .unwrap();
        let warnings = config.validate().unwrap();
        assert!(warnings.iter().any(|w| w.contains("trusted_proxies")));
    }

    #[test]
    fn plain_http_sync_url_warns() {
        let config = parse(&PRIVATE.replace("https://sync", "http://sync")).unwrap();
        let warnings = config.validate().unwrap();
        assert!(warnings.iter().any(|w| w.contains("clear text")));
    }

    #[test]
    fn listeners_must_not_share_a_port() {
        let problems = problems(
            r#"
            [sync]
            listen = "0.0.0.0:9000"
            public_url = "https://sync.example.com"
            [admin]
            listen = "127.0.0.1:9000"
            access = "private"
            allowed_cidrs = ["127.0.0.1/32"]
            "#,
        );
        assert!(problems.iter().any(|p| p.contains("must not share a port")));
    }

    #[test]
    fn distinct_addresses_on_same_port_are_allowed() {
        let a: SocketAddr = "127.0.0.1:9000".parse().unwrap();
        let b: SocketAddr = "10.0.0.5:9000".parse().unwrap();
        assert!(!listeners_conflict(a, b));
        let ephemeral: SocketAddr = "127.0.0.1:0".parse().unwrap();
        assert!(!listeners_conflict(ephemeral, ephemeral));
    }

    #[test]
    fn all_problems_are_reported_together() {
        let problems = problems(
            r#"
            [sync]
            public_url = "ftp://sync.example.com"
            [sync.limits]
            burst = 0
            [admin]
            access = "private"
            "#,
        );
        assert!(problems.len() >= 3, "{problems:?}");
    }

    #[test]
    fn durations_and_sizes_parse_from_human_strings() {
        let config = parse(&format!(
            "{PRIVATE}\n[storage]\naudit_retention = \"30days\"\n"
        ))
        .unwrap();
        assert_eq!(config.storage.audit_retention.as_secs(), 30 * 24 * 60 * 60);
    }

    #[test]
    fn backup_reminder_is_off_or_at_least_a_day() {
        let config = parse(PRIVATE).unwrap();
        assert_eq!(config.storage.backup_reminder.as_secs(), 30 * 24 * 60 * 60);
        for (value, ok) in [
            ("0s", true),
            ("1day", true),
            ("90days", true),
            ("12h", false),
        ] {
            let config = parse(&format!(
                "{PRIVATE}\n[storage]\nbackup_reminder = \"{value}\"\n"
            ))
            .unwrap();
            match config.validate() {
                Ok(_) => assert!(ok, "{value} should be rejected"),
                Err(error) => {
                    assert!(!ok, "{value}: {error}");
                    assert!(error.to_string().contains("backup_reminder"), "{error}");
                }
            }
        }
    }

    #[test]
    fn audit_retention_shorter_than_a_day_is_rejected() {
        let config = parse(&format!(
            "{PRIVATE}\n[storage]\naudit_retention = \"12h\"\n"
        ))
        .unwrap();
        let error = config.validate().unwrap_err();
        assert!(error.to_string().contains("audit_retention"), "{error}");
        let config = parse(&format!(
            "{PRIVATE}\n[storage]\naudit_retention = \"1day\"\n"
        ))
        .unwrap();
        config.validate().unwrap();
    }

    #[test]
    #[allow(clippy::result_large_err, reason = "figment::Jail's closure signature")]
    fn environment_overrides_file() {
        figment::Jail::expect_with(|jail| {
            jail.create_file("config.toml", PRIVATE)?;
            jail.set_env("OBSYNC__SYNC__PUBLIC_URL", "https://override.example.com");
            jail.set_env("OBSYNC__LOG__FORMAT", "pretty");
            let config = Config::load(std::path::Path::new("config.toml"))
                .map_err(|error| error.to_string())?;
            assert_eq!(
                config.sync.public_url.as_str(),
                "https://override.example.com/"
            );
            assert_eq!(config.log.format, super::super::LogFormat::Pretty);
            Ok(())
        });
    }

    #[test]
    fn missing_file_is_reported() {
        let error = Config::load(std::path::Path::new("/nonexistent/obsync.toml")).unwrap_err();
        assert!(matches!(error, ConfigError::NotFound(_)));
    }
}
