//! End-to-end checks of the two planes over real sockets.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers fail loudly by design"
)]

use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{net::SocketAddr, sync::Arc, time::Duration};

use figment::{
    Figment,
    providers::{Format as _, Toml},
};
use obsync::{
    config::Config,
    couch::forward::Upstream,
    crypto::MasterKey,
    crypto::PasswordHasher,
    observe::metrics::Metrics,
    plane::{
        Bound,
        admin::{AdminRuntime, AdminState},
        sync::SyncState,
    },
    service::{
        Actor,
        admin_auth::AdminAuth,
        admins,
        device_auth::DeviceAuthenticator,
        forwarding_check::ForwardingCheck,
        readiness::{NotReady, Readiness},
        sync_activity::SyncActivity,
        sync_auth_budget::SyncAuthGuard,
        sync_breaker::SyncBreaker,
        sync_limits::DeviceLimits,
    },
    store::Store,
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
    sync::oneshot,
};

const OPS_PASSWORD: &str = "violet-harbor-quantum-7x";

const PRIVATE_LOOPBACK: &str = r#"
    access = "private"
    allowed_cidrs = ["127.0.0.1/32"]
"#;

fn test_config(admin: &str) -> Config {
    let config = Config::extract(Figment::from(Toml::string(&format!(
        r#"
        [sync]
        listen = "127.0.0.1:0"
        public_url = "https://sync.example.com"

        [admin]
        listen = "127.0.0.1:0"
        {admin}
        "#,
    ))))
    .expect("test config parses");
    config.validate().expect("test config is valid");
    config
}

/// Sends a minimal HTTP/1.1 request and returns the raw response.
async fn request(addr: SocketAddr, raw: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    stream.write_all(raw.as_bytes()).await.expect("write");
    let mut response = String::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_string(&mut response))
        .await
        .expect("response within timeout")
        .expect("read");
    response
}

/// Asserts that the server closes the connection without sending anything.
/// A reset is as good as a clean close: the request was never read.
async fn assert_closed_unanswered(addr: SocketAddr, raw: &str) {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let _ = stream.write_all(raw.as_bytes()).await;
    let mut response = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut response))
        .await
        .expect("closed within timeout");
    assert!(
        read.is_err() || response.is_empty(),
        "unexpected response: {}",
        String::from_utf8_lossy(&response)
    );
}

fn get(path: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n")
}

struct Running {
    _dir: tempfile::TempDir,
    db: std::path::PathBuf,
    readiness: Arc<Readiness>,
    sync: SocketAddr,
    admin: SocketAddr,
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
    /// Stops the event watcher when dropped.
    _watcher: tokio::sync::watch::Sender<bool>,
}

async fn start() -> Running {
    start_with(PRIVATE_LOOPBACK).await
}

async fn start_with(admin: &str) -> Running {
    start_full(admin, Readiness::ready_now()).await
}

async fn start_full(admin: &str, readiness: Readiness) -> Running {
    let readiness = Arc::new(readiness);
    let master_key = Arc::new(MasterKey::generate().0);
    let config = test_config(admin);
    let bound = Bound::bind(&config).await.expect("bind");
    let sync = bound.sync_addr().unwrap();
    let admin = bound.admin_addr().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
    let sync_auth = Arc::new(SyncAuthGuard::new(store.clone(), &config.sync.auth_budget));
    let breaker = SyncBreaker::new(store.clone(), &config.sync.breaker);
    let metrics = Arc::new(Metrics::new());
    let activity = SyncActivity::new(store.clone());
    let limits = DeviceLimits::new(&config.sync.limits);
    let state = Arc::new(SyncState {
        store: store.clone(),
        auth: DeviceAuthenticator::new(store.clone(), Arc::clone(&master_key)).unwrap(),
        // Nothing is forwarded in these tests.
        upstream: Upstream::new(&config.couchdb.url),
        activity: Arc::clone(&activity),
        auth_guard: Arc::clone(&sync_auth),
        limits: Arc::clone(&limits),
        breaker: Arc::clone(&breaker),
        reconcile: None,
        trusted_proxies: Vec::new(),
        forwarding: Arc::new(ForwardingCheck::new(store.clone(), "sync")),
        max_request_body: config.sync.max_request_body.as_u64(),
        server_uuid: "0".repeat(32),
        metrics: Some(Arc::clone(&metrics)),
        readiness: Arc::clone(&readiness),
    });
    let hasher = PasswordHasher::insecure_fast();
    // One administrator who must change the password, one who need not.
    admins::create(&store, &hasher, Actor::Cli, "fresh", None)
        .await
        .unwrap();
    admins::create(&store, &hasher, Actor::Cli, "ops", Some(OPS_PASSWORD))
        .await
        .unwrap();
    let auth = AdminAuth::new(store.clone(), hasher, &config.admin).unwrap();
    let admin_state = Arc::new(AdminState::new(
        &config,
        store,
        auth,
        AdminRuntime {
            couch: None,
            master_key,
            reconcile: None,
            sync_auth,
            breaker,
            sync_activity: activity,
            sync_limits: limits,
            metrics,
            readiness: Arc::clone(&readiness),
        },
    ));
    let (watcher, watcher_stopped) = tokio::sync::watch::channel(false);
    tokio::spawn(obsync::plane::admin::events::watch(
        Arc::clone(&admin_state),
        watcher_stopped,
    ));
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        bound
            .serve(&config, state, admin_state, async {
                let _ = stopped.await;
            })
            .await
    });
    Running {
        db: dir.path().join("obsync.db"),
        readiness,
        _dir: dir,
        sync,
        admin,
        stop,
        task,
        _watcher: watcher,
    }
}

impl Running {
    async fn shutdown(self) {
        self.stop.send(()).expect("server still running");
        // Open event streams are closed after the admin plane's 5 s grace.
        tokio::time::timeout(Duration::from_secs(10), self.task)
            .await
            .expect("graceful shutdown within timeout")
            .expect("task joined")
            .expect("serve returned Ok");
    }
}

#[tokio::test]
async fn admin_healthz_is_ok() {
    let server = start().await;
    let response = request(server.admin, &get("/healthz")).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains(r#"{"status":"ok"}"#), "{response}");
    assert!(
        response.to_ascii_lowercase().contains("x-request-id:"),
        "{response}"
    );
    server.shutdown().await;
}

#[tokio::test]
async fn sync_plane_denies_everything_with_uniform_401() {
    let server = start().await;
    for path in ["/", "/_all_dbs", "/v_abc/_changes", "/healthz"] {
        let response = request(server.sync, &get(path)).await;
        assert!(response.starts_with("HTTP/1.1 401"), "{path}: {response}");
        assert!(
            response.contains(r#"WWW-Authenticate: Basic realm="obsync""#)
                || response.contains(r#"www-authenticate: Basic realm="obsync""#),
            "{path}: {response}"
        );
        assert!(
            response.contains(r#""error":"unauthorized""#),
            "{path}: {response}"
        );
    }
    server.shutdown().await;
}

#[tokio::test]
async fn planes_do_not_share_routes() {
    let server = start().await;
    // The admin health endpoint does not exist on the sync plane...
    let on_sync = request(server.sync, &get("/healthz")).await;
    assert!(on_sync.starts_with("HTTP/1.1 401"), "{on_sync}");
    // ...and CouchDB-style paths are not forwarded by the admin plane: they
    // get the console's index page (client-side routes) or, when the
    // console is not built, a 404.
    let on_admin = request(server.admin, &get("/_all_dbs")).await;
    let lower = on_admin.to_ascii_lowercase();
    assert!(
        on_admin.starts_with("HTTP/1.1 404") || lower.contains("content-type: text/html"),
        "{on_admin}"
    );
    assert!(!lower.contains("couchdb"), "{on_admin}");
    server.shutdown().await;
}

#[tokio::test]
async fn client_supplied_request_id_is_replaced() {
    let server = start().await;
    let response = request(
        server.admin,
        "GET /healthz HTTP/1.1\r\nHost: test\r\nX-Request-Id: attacker\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(!response.contains("attacker"), "{response}");
    server.shutdown().await;
}

#[tokio::test]
async fn private_admin_closes_connections_outside_allowed_cidrs() {
    let server = start_with(
        r#"
        access = "private"
        allowed_cidrs = ["192.0.2.0/24"]
        "#,
    )
    .await;
    assert_closed_unanswered(server.admin, &get("/healthz")).await;
    server.shutdown().await;
}

#[tokio::test]
async fn private_admin_judges_each_request_behind_a_trusted_proxy() {
    let server = start_with(
        r#"
        access = "private"
        allowed_cidrs = ["192.0.2.0/24"]
        trusted_proxies = ["127.0.0.1/32"]
        "#,
    )
    .await;
    let forwarded = |client: &str| {
        format!(
            "GET /healthz HTTP/1.1\r\nHost: test\r\nX-Forwarded-For: {client}\r\n\
             Connection: close\r\n\r\n"
        )
    };
    let inside = request(server.admin, &forwarded("192.0.2.10")).await;
    assert!(inside.starts_with("HTTP/1.1 200"), "{inside}");
    assert_closed_unanswered(server.admin, &forwarded("203.0.113.1")).await;
    server.shutdown().await;
}

#[tokio::test]
async fn public_admin_requires_https_through_a_trusted_proxy() {
    let server = start_with(
        r#"
        access = "public"
        public_url = "https://admin.example.com"
        trusted_proxies = ["127.0.0.1/32"]
        "#,
    )
    .await;
    let plain = request(server.admin, &get("/healthz")).await;
    assert!(plain.starts_with("HTTP/1.1 421"), "{plain}");
    assert!(plain.contains(r#""code":"https_required""#), "{plain}");
    let https = request(
        server.admin,
        "GET /healthz HTTP/1.1\r\nHost: admin.example.com\r\nX-Forwarded-For: 203.0.113.1\r\n\
         X-Forwarded-Proto: https\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(https.starts_with("HTTP/1.1 200"), "{https}");
    assert!(
        https
            .to_ascii_lowercase()
            .contains("strict-transport-security:"),
        "{https}"
    );
    server.shutdown().await;
}

#[tokio::test]
async fn admin_refuses_cross_origin_writes() {
    let server = start().await;
    let response = request(
        server.admin,
        "POST /api/auth/logout HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://evil.example\r\n\
         Content-Length: 0\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 403"), "{response}");
    assert!(
        response.contains(r#""code":"origin_mismatch""#),
        "{response}"
    );
    server.shutdown().await;
}

/// Sends a JSON request to the admin plane with a same-origin `Origin`.
async fn admin_call(
    addr: SocketAddr,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<&str>,
) -> String {
    let mut raw = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nConnection: close\r\n"
    );
    if let Some(cookie) = cookie {
        raw.push_str(&format!("Cookie: obsync_session={cookie}\r\n"));
    }
    match body {
        Some(body) => raw.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )),
        None => raw.push_str("Content-Length: 0\r\n\r\n"),
    }
    request(addr, &raw).await
}

fn status(response: &str) -> u16 {
    response[9..12].parse().unwrap()
}

fn session_cookie(response: &str) -> String {
    let line = response
        .lines()
        .find(|line| {
            line.to_ascii_lowercase()
                .starts_with("set-cookie: obsync_session=")
        })
        .unwrap_or_else(|| panic!("no session cookie: {response}"));
    let value = &line["set-cookie: obsync_session=".len()..];
    value.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn admin_login_session_and_logout() {
    let server = start().await;
    let addr = server.admin;
    let me = admin_call(addr, "GET", "/api/auth/me", None, None).await;
    assert_eq!(status(&me), 401, "{me}");
    assert!(me.contains(r#""code":"unauthenticated""#), "{me}");

    let wrong = admin_call(
        addr,
        "POST",
        "/api/auth/login",
        None,
        Some(r#"{"username":"ops","password":"wrong"}"#),
    )
    .await;
    assert_eq!(status(&wrong), 401, "{wrong}");
    assert!(wrong.contains(r#""code":"invalid_credentials""#), "{wrong}");

    let login = admin_call(
        addr,
        "POST",
        "/api/auth/login",
        None,
        Some(&format!(
            r#"{{"username":"ops","password":"{OPS_PASSWORD}"}}"#
        )),
    )
    .await;
    assert_eq!(status(&login), 200, "{login}");
    assert!(login.contains("HttpOnly; SameSite=Strict"), "{login}");
    let cookie = session_cookie(&login);

    let me = admin_call(addr, "GET", "/api/auth/me", Some(&cookie), None).await;
    assert_eq!(status(&me), 200, "{me}");
    assert!(me.contains(r#""username":"ops""#), "{me}");
    let sessions = admin_call(addr, "GET", "/api/auth/sessions", Some(&cookie), None).await;
    assert!(sessions.contains(r#""current":true"#), "{sessions}");
    let lockouts = admin_call(addr, "GET", "/api/security/lockouts", Some(&cookie), None).await;
    assert_eq!(status(&lockouts), 200, "{lockouts}");

    let logout = admin_call(addr, "POST", "/api/auth/logout", Some(&cookie), None).await;
    assert_eq!(status(&logout), 204, "{logout}");
    assert!(logout.contains("Max-Age=0"), "{logout}");
    let me = admin_call(addr, "GET", "/api/auth/me", Some(&cookie), None).await;
    assert_eq!(status(&me), 401, "{me}");
    server.shutdown().await;
}

#[tokio::test]
async fn admin_must_change_a_generated_password_first() {
    let server = start().await;
    let addr = server.admin;
    // `fresh` was created with a generated password: give it a known one
    // and keep the must-change flag, as after a first start.
    let store = Store::open(&server._dir.path().join("obsync.db"))
        .await
        .unwrap()
        .0;
    admins::reset_password(
        &store,
        &PasswordHasher::insecure_fast(),
        Actor::Cli,
        "fresh",
        Some("amber-lantern-orbit-42"),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE admins SET must_change_password = 1 WHERE username = 'fresh'")
        .execute(store.pool())
        .await
        .unwrap();

    let login = admin_call(
        addr,
        "POST",
        "/api/auth/login",
        None,
        Some(r#"{"username":"fresh","password":"amber-lantern-orbit-42"}"#),
    )
    .await;
    assert_eq!(status(&login), 200, "{login}");
    assert!(login.contains(r#""must_change_password":true"#), "{login}");
    let cookie = session_cookie(&login);

    let blocked = admin_call(addr, "GET", "/api/auth/sessions", Some(&cookie), None).await;
    assert_eq!(status(&blocked), 403, "{blocked}");
    assert!(
        blocked.contains(r#""code":"password_change_required""#),
        "{blocked}"
    );

    let weak = admin_call(
        addr,
        "POST",
        "/api/auth/password",
        Some(&cookie),
        Some(r#"{"current_password":"amber-lantern-orbit-42","new_password":"short"}"#),
    )
    .await;
    assert!(weak.contains(r#""code":"password_too_short""#), "{weak}");
    let changed = admin_call(
        addr,
        "POST",
        "/api/auth/password",
        Some(&cookie),
        Some(r#"{"current_password":"amber-lantern-orbit-42","new_password":"copper-meadow-signal-93"}"#),
    )
    .await;
    assert_eq!(status(&changed), 204, "{changed}");
    let allowed = admin_call(addr, "GET", "/api/auth/sessions", Some(&cookie), None).await;
    assert_eq!(status(&allowed), 200, "{allowed}");
    server.shutdown().await;
}

#[tokio::test]
async fn readyz_needs_a_session() {
    let server = start().await;
    let anonymous = request(server.admin, &get("/readyz")).await;
    assert!(anonymous.starts_with("HTTP/1.1 401"), "{anonymous}");
    let login = admin_call(
        server.admin,
        "POST",
        "/api/auth/login",
        None,
        Some(&format!(
            r#"{{"username":"ops","password":"{OPS_PASSWORD}"}}"#
        )),
    )
    .await;
    let cookie = session_cookie(&login);
    let ready = admin_call(server.admin, "GET", "/readyz", Some(&cookie), None).await;
    assert_eq!(status(&ready), 200, "{ready}");
    assert!(ready.contains(r#""status":"ready""#), "{ready}");
    server.shutdown().await;
}

#[tokio::test]
async fn metrics_need_a_session_or_a_metrics_cidr() {
    let server = start().await;
    let anonymous = request(server.admin, &get("/metrics")).await;
    assert!(anonymous.starts_with("HTTP/1.1 401"), "{anonymous}");
    let cookie = login_ops(server.admin).await;
    let scraped = admin_call(server.admin, "GET", "/metrics", Some(&cookie), None).await;
    assert_eq!(status(&scraped), 200, "{scraped}");
    server.shutdown().await;
}

#[tokio::test]
async fn metrics_count_sync_requests_and_auth_failures() {
    let server = start_with(
        r#"
    access = "private"
    allowed_cidrs = ["127.0.0.1/32"]
    metrics_cidrs = ["127.0.0.1/32"]
"#,
    )
    .await;
    // Two unauthenticated sync requests and one failed admin login.
    for _ in 0..2 {
        let refused = request(server.sync, &get("/")).await;
        assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    }
    let failed = admin_call(
        server.admin,
        "POST",
        "/api/auth/login",
        None,
        Some(r#"{"username":"ops","password":"wrong-password-entirely"}"#),
    )
    .await;
    assert_eq!(status(&failed), 401, "{failed}");

    let scraped = request(server.admin, &get("/metrics")).await;
    assert!(scraped.starts_with("HTTP/1.1 200"), "{scraped}");
    assert!(
        scraped.contains("content-type: application/openmetrics-text"),
        "{scraped}"
    );
    let has = |line: &str| scraped.lines().any(|l| l == line);
    for line in [
        r#"obsync_sync_requests_total{route="none",status="401"} 2"#,
        r#"obsync_sync_request_duration_seconds_count{route="none"} 2"#,
        r#"obsync_auth_failures_total{plane="sync"} 2"#,
        r#"obsync_auth_failures_total{plane="admin"} 1"#,
        "obsync_breaker_state 0",
        "obsync_couchdb_up 0",
        "obsync_sync_active_longpolls 0",
    ] {
        assert!(has(line), "missing {line:?} in {scraped}");
    }
    // The 401 bodies went down to the devices.
    let down = scraped
        .lines()
        .find_map(|l| l.strip_prefix(r#"obsync_sync_bytes_total{direction="down"} "#))
        .expect("bytes down");
    assert!(down.parse::<u64>().unwrap() > 0, "{scraped}");
    // Admin requests are not counted as sync requests.
    assert!(!scraped.contains(r#"route="metrics""#), "{scraped}");
    server.shutdown().await;
}

#[tokio::test]
async fn before_ready_the_sync_plane_forwards_nothing_and_readyz_says_why() {
    let readiness = Readiness::new();
    readiness.set_not_ready(NotReady {
        code: "couchdb_name_resolution",
        message: "the host name `couchdb` cannot be resolved".to_owned(),
        hint: None,
    });
    let server = start_full(PRIVATE_LOOPBACK, readiness).await;
    let cookie = login_ops(server.admin).await;
    let call = |method: &'static str, path: String, body: Option<String>| {
        let cookie = cookie.clone();
        let addr = server.admin;
        async move { admin_call(addr, method, &path, Some(&cookie), body.as_deref()).await }
    };

    // The console works and says why obsync is not ready.
    for path in ["/readyz", "/api/system", "/api/overview"] {
        let response = call("GET", path.into(), None).await;
        assert!(
            response.contains(r#""couchdb_name_resolution""#),
            "{path}: {response}"
        );
    }
    let ready = call("GET", "/readyz".into(), None).await;
    assert_eq!(status(&ready), 503, "{ready}");

    // Desired state can still be written.
    let user = call(
        "POST",
        "/api/users".into(),
        Some(r#"{"name":"alice"}"#.into()),
    )
    .await;
    let user_id = json_field(&user, "id");
    let vault = call(
        "POST",
        "/api/vaults".into(),
        Some(format!(r#"{{"user_id":"{user_id}","name":"Notes"}}"#)),
    )
    .await;
    assert_eq!(status(&vault), 202, "{vault}");
    let vault_id = json_field(&vault, "id");
    let db = json_field(&vault, "couch_db");
    let device = call(
        "POST",
        "/api/devices".into(),
        Some(format!(r#"{{"vault_id":"{vault_id}","name":"Mac"}}"#)),
    )
    .await;
    let login = json_field(&device, "username");
    let token = json_field(&device, "password");
    // As if a previous run had reconciled the vault.
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", server.db.display()))
        .await
        .unwrap();
    sqlx::query("UPDATE vaults SET state = 'ready' WHERE id = ?")
        .bind(&vault_id)
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let auth = STANDARD.encode(format!("{login}:{token}"));
    let sync = |path: String| {
        let auth = auth.clone();
        let addr = server.sync;
        async move {
            request(
                addr,
                &format!(
                    "GET {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Basic {auth}\r\n\
                     Connection: close\r\n\r\n"
                ),
            )
            .await
        }
    };
    // Answered by obsync itself.
    let info = sync("/".into()).await;
    assert_eq!(status(&info), 200, "{info}");
    // Needs CouchDB: refused without forwarding (nothing listens on the
    // configured CouchDB URL, which would otherwise give 503 as well, but
    // also count towards the breaker).
    let db_info = sync(format!("/{db}")).await;
    assert_eq!(status(&db_info), 503, "{db_info}");
    assert!(db_info.contains("retry-after: 5"), "{db_info}");
    // A wrong token is still a 401: authentication does not wait.
    let wrong = request(
        server.sync,
        &format!(
            "GET /{db} HTTP/1.1\r\nHost: x\r\nAuthorization: Basic {}\r\nConnection: close\r\n\r\n",
            STANDARD.encode(format!("{login}:obs_wrong"))
        ),
    )
    .await;
    assert_eq!(status(&wrong), 401, "{wrong}");

    // Once ready, the reason disappears.
    server.readiness.set_ready();
    let system = call("GET", "/api/system".into(), None).await;
    assert!(!system.contains("couchdb_name_resolution"), "{system}");
    assert!(system.contains(r#""not_ready":null"#), "{system}");
    server.shutdown().await;
}

#[tokio::test]
async fn untrusted_forwarding_is_warned_once_per_plane() {
    // Neither plane trusts 127.0.0.1 as a proxy here.
    let server = start().await;
    let forwarded = |path: &str| {
        format!(
            "GET {path} HTTP/1.1\r\nHost: x\r\nX-Forwarded-For: 198.51.100.7\r\nConnection: close\r\n\r\n"
        )
    };
    for _ in 0..3 {
        request(server.sync, &forwarded("/")).await;
        request(server.admin, &forwarded("/healthz")).await;
    }
    request(server.sync, &get("/")).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", server.db.display()))
        .await
        .unwrap();
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT detail FROM audit_events WHERE action = 'system.config_warning' ORDER BY detail",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    pool.close().await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows[0].0.contains(r#""plane":"admin""#), "{rows:?}");
    assert!(
        rows[0].0.contains("not in admin.trusted_proxies"),
        "{rows:?}"
    );
    assert!(rows[1].0.contains(r#""plane":"sync""#), "{rows:?}");
    assert!(rows[1].0.contains(r#""peer":"127.0.0.1""#), "{rows:?}");
    server.shutdown().await;
}

/// Extracts the string value of `"key":"…"` from a JSON response.
fn json_field(response: &str, key: &str) -> String {
    let body = &response[response.find("\r\n\r\n").unwrap() + 4..];
    let value: serde_json::Value = serde_json::from_str(body).unwrap();
    fn find(value: &serde_json::Value, key: &str) -> Option<String> {
        match value {
            serde_json::Value::Object(map) => map
                .get(key)
                .and_then(|v| v.as_str().map(str::to_owned))
                .or_else(|| map.values().find_map(|v| find(v, key))),
            serde_json::Value::Array(items) => items.iter().find_map(|v| find(v, key)),
            _ => None,
        }
    }
    find(&value, key).unwrap_or_else(|| panic!("no {key} in {body}"))
}

async fn login_ops(addr: SocketAddr) -> String {
    let login = admin_call(
        addr,
        "POST",
        "/api/auth/login",
        None,
        Some(&format!(
            r#"{{"username":"ops","password":"{OPS_PASSWORD}"}}"#
        )),
    )
    .await;
    assert_eq!(status(&login), 200, "{login}");
    session_cookie(&login)
}

#[tokio::test]
async fn admin_manages_users_vaults_and_devices() {
    let server = start().await;
    let addr = server.admin;
    let cookie = login_ops(addr).await;
    let call = |method: &'static str, path: String, body: Option<String>| {
        let cookie = cookie.clone();
        async move { admin_call(addr, method, &path, Some(&cookie), body.as_deref()).await }
    };

    let user = call(
        "POST",
        "/api/users".into(),
        Some(r#"{"name":"alice","note":"phone + mac"}"#.into()),
    )
    .await;
    assert_eq!(status(&user), 201, "{user}");
    let user_id = json_field(&user, "id");
    let duplicate = call(
        "POST",
        "/api/users".into(),
        Some(r#"{"name":"alice"}"#.into()),
    )
    .await;
    assert_eq!(status(&duplicate), 409, "{duplicate}");
    assert!(
        duplicate.contains(r#""code":"already_exists""#),
        "{duplicate}"
    );

    let vault = call(
        "POST",
        "/api/vaults".into(),
        Some(format!(r#"{{"user_id":"{user_id}","name":"Notes"}}"#)),
    )
    .await;
    assert_eq!(status(&vault), 202, "{vault}");
    assert!(vault.contains(r#""state":"provisioning""#), "{vault}");
    let vault_id = json_field(&vault, "id");

    let device = call(
        "POST",
        "/api/devices".into(),
        Some(format!(
            r#"{{"vault_id":"{vault_id}","name":"My iPhone","platform":"iphone"}}"#
        )),
    )
    .await;
    assert_eq!(status(&device), 201, "{device}");
    assert!(
        device.contains("cache-control: no-store") || device.contains("Cache-Control: no-store"),
        "{device}"
    );
    assert_eq!(
        json_field(&device, "server_url"),
        "https://sync.example.com"
    );
    assert_eq!(json_field(&device, "username"), "alice-my-iphone");
    assert!(json_field(&device, "password").starts_with("obs_"));
    let device_id = json_field(&device, "id");

    // The storage account is listed without its password; maintenance waits
    // until the vault is ready.
    let accounts = call(
        "GET",
        format!("/api/vaults/{vault_id}/storage-accounts"),
        None,
    )
    .await;
    assert_eq!(status(&accounts), 200, "{accounts}");
    assert!(accounts.contains(r#""state":"active""#), "{accounts}");
    assert!(accounts.contains(r#""devices":1"#), "{accounts}");
    assert!(!accounts.contains("password"), "{accounts}");
    let account_id = json_field(&accounts, "id");
    for path in [
        format!("/api/vaults/{vault_id}/storage-accounts/{account_id}/rotate"),
        format!("/api/vaults/{vault_id}/compact"),
    ] {
        let refused = call("POST", path, None).await;
        assert_eq!(status(&refused), 409, "{refused}");
        assert!(refused.contains(r#""code":"vault_state""#), "{refused}");
    }

    // The token is never shown again.
    let shown = call("GET", format!("/api/devices/{device_id}"), None).await;
    assert_eq!(status(&shown), 200, "{shown}");
    assert!(!shown.contains("obs_"), "{shown}");
    assert!(shown.contains(r#""online":false"#), "{shown}");

    let patched = call(
        "PATCH",
        format!("/api/devices/{device_id}"),
        Some(r#"{"access":"read_only","status":"disabled"}"#.into()),
    )
    .await;
    assert!(patched.contains(r#""access":"read_only""#), "{patched}");
    let filtered = call(
        "GET",
        format!("/api/devices?vault_id={vault_id}&status=disabled"),
        None,
    )
    .await;
    assert!(filtered.contains(&device_id), "{filtered}");
    let bad_query = call("GET", "/api/devices?status=gone".into(), None).await;
    assert_eq!(status(&bad_query), 400, "{bad_query}");

    let rotated = call(
        "POST",
        format!("/api/devices/{device_id}/rotate-token"),
        None,
    )
    .await;
    assert_eq!(status(&rotated), 200, "{rotated}");
    assert!(json_field(&rotated, "password").starts_with("obs_"));

    // A user with vaults cannot be deleted.
    let refused = call("DELETE", format!("/api/users/{user_id}"), None).await;
    assert!(refused.contains(r#""code":"user_has_vaults""#), "{refused}");

    // Deleting a vault needs its name and a recent password.
    let wrong_name = call(
        "DELETE",
        format!("/api/vaults/{vault_id}"),
        Some(r#"{"confirm_name":"Work"}"#.into()),
    )
    .await;
    assert_eq!(status(&wrong_name), 400, "{wrong_name}");
    let store = Store::open(&server._dir.path().join("obsync.db"))
        .await
        .unwrap()
        .0;
    sqlx::query("UPDATE admin_sessions SET reauth_at = 0")
        .execute(store.pool())
        .await
        .unwrap();
    let stale = call(
        "DELETE",
        format!("/api/vaults/{vault_id}"),
        Some(r#"{"confirm_name":"Notes"}"#.into()),
    )
    .await;
    assert!(stale.contains(r#""code":"reauth_required""#), "{stale}");
    let reauth = call(
        "POST",
        "/api/auth/reauth".into(),
        Some(format!(r#"{{"password":"{OPS_PASSWORD}"}}"#)),
    )
    .await;
    assert_eq!(status(&reauth), 200, "{reauth}");
    let deleting = call(
        "DELETE",
        format!("/api/vaults/{vault_id}"),
        Some(r#"{"confirm_name":"Notes"}"#.into()),
    )
    .await;
    assert_eq!(status(&deleting), 202, "{deleting}");
    assert!(deleting.contains(r#""state":"deleting""#), "{deleting}");

    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit_events WHERE actor_kind = 'admin' ORDER BY ts, id",
    )
    .fetch_all(store.pool())
    .await
    .unwrap();
    for expected in [
        "user.created",
        "vault.created",
        "device.created",
        "device.updated",
        "device.token_rotated",
        "vault.delete_requested",
    ] {
        assert!(
            actions.iter().any(|a| a == expected),
            "{expected}: {actions:?}"
        );
    }
    server.shutdown().await;
}

#[tokio::test]
async fn admin_accounts_need_reauth_and_keep_the_last_one() {
    let server = start().await;
    let addr = server.admin;
    let cookie = login_ops(addr).await;
    let created = admin_call(
        addr,
        "POST",
        "/api/admins",
        Some(&cookie),
        Some(r#"{"username":"second"}"#),
    )
    .await;
    assert_eq!(status(&created), 201, "{created}");
    assert!(json_field(&created, "generated_password").len() >= 20);
    let me_id = json_field(
        &admin_call(addr, "GET", "/api/auth/me", Some(&cookie), None).await,
        "id",
    );
    let self_delete = admin_call(
        addr,
        "DELETE",
        &format!("/api/admins/{me_id}"),
        Some(&cookie),
        None,
    )
    .await;
    assert!(
        self_delete.contains(r#""code":"cannot_delete_self""#),
        "{self_delete}"
    );
    let listed = admin_call(addr, "GET", "/api/admins", Some(&cookie), None).await;
    assert!(listed.contains(r#""username":"second""#), "{listed}");
    assert!(!listed.contains("password_hash"), "{listed}");
    server.shutdown().await;
}

#[tokio::test]
async fn event_stream_reports_vault_changes() {
    let server = start().await;
    let addr = server.admin;
    let cookie = login_ops(addr).await;

    let mut events = TcpStream::connect(addr).await.unwrap();
    events
        .write_all(
            format!(
                "GET /api/events HTTP/1.1\r\nHost: {addr}\r\nCookie: obsync_session={cookie}\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();

    let user = admin_call(
        addr,
        "POST",
        "/api/users",
        Some(&cookie),
        Some(r#"{"name":"alice"}"#),
    )
    .await;
    let user_id = json_field(&user, "id");
    let vault = admin_call(
        addr,
        "POST",
        "/api/vaults",
        Some(&cookie),
        Some(&format!(r#"{{"user_id":"{user_id}","name":"Notes"}}"#)),
    )
    .await;
    let vault_id = json_field(&vault, "id");

    let mut received = String::new();
    let mut buffer = [0u8; 4096];
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while !received.contains(&vault_id) {
        let read = tokio::time::timeout_at(deadline, events.read(&mut buffer))
            .await
            .unwrap_or_else(|_| panic!("no vault event in time: {received}"))
            .unwrap();
        assert!(read > 0, "stream closed: {received}");
        received.push_str(&String::from_utf8_lossy(&buffer[..read]));
    }
    assert!(received.starts_with("HTTP/1.1 200"), "{received}");
    assert!(received.contains("text/event-stream"), "{received}");
    assert!(received.contains("event: vault.updated"), "{received}");
    assert!(received.contains(r#""state":"provisioning""#), "{received}");
    assert!(received.contains("id: "), "{received}");

    // A position from another run cannot be replayed.
    let mut stale = TcpStream::connect(addr).await.unwrap();
    stale
        .write_all(
            format!(
                "GET /api/events HTTP/1.1\r\nHost: {addr}\r\nCookie: obsync_session={cookie}\r\n\
                 Last-Event-ID: 00000000-1\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut first = String::new();
    while !first.contains("event: resync") {
        let read = tokio::time::timeout(Duration::from_secs(5), stale.read(&mut buffer))
            .await
            .unwrap()
            .unwrap();
        assert!(read > 0, "{first}");
        first.push_str(&String::from_utf8_lossy(&buffer[..read]));
    }
    drop(events);
    drop(stale);
    server.shutdown().await;
}

#[tokio::test]
async fn overview_system_alerts_and_audit() {
    let server = start().await;
    let addr = server.admin;
    let cookie = login_ops(addr).await;
    let get = |path: &'static str| {
        let cookie = cookie.clone();
        async move { admin_call(addr, "GET", path, Some(&cookie), None).await }
    };

    let overview = get("/api/overview").await;
    assert_eq!(status(&overview), 200, "{overview}");
    assert!(overview.contains(r#""control_store":"ok""#), "{overview}");
    assert!(
        overview.contains(r#""unacknowledged_alerts":0"#),
        "{overview}"
    );

    let system = get("/api/system").await;
    assert_eq!(status(&system), 200, "{system}");
    assert!(system.contains(r#""access":"private""#), "{system}");
    assert!(!system.contains("password"), "{system}");
    let check = admin_call(addr, "POST", "/api/system/check", Some(&cookie), None).await;
    assert_eq!(status(&check), 200, "{check}");

    let store = Store::open(&server._dir.path().join("obsync.db"))
        .await
        .unwrap()
        .0;
    store
        .raise_alert(&obsync::store::NewAlert {
            kind: "reconcile_failed",
            severity: obsync::store::Severity::Warning,
            target: Some(("vault", "v1")),
            dedupe_key: "reconcile_failed:v1",
            message: "boom",
        })
        .await
        .unwrap();
    let open = get("/api/alerts?open=true&acked=false").await;
    let alert_id = json_field(&open, "id");
    let acked = admin_call(
        addr,
        "POST",
        &format!("/api/alerts/{alert_id}/ack"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status(&acked), 200, "{acked}");
    assert!(acked.contains(r#""acked_by":""#), "{acked}");
    let unacked = get("/api/alerts?acked=false").await;
    assert!(unacked.contains(r#""items":[]"#), "{unacked}");
    let missing = admin_call(addr, "POST", "/api/alerts/nope/ack", Some(&cookie), None).await;
    assert_eq!(status(&missing), 404, "{missing}");

    let audit = get("/api/audit?action=auth.admin.&limit=1").await;
    assert_eq!(status(&audit), 200, "{audit}");
    assert!(audit.contains(r#""action":"auth.admin.login""#), "{audit}");
    let acks = get("/api/audit?action=alert.acked").await;
    assert!(acks.contains(&alert_id), "{acks}");
    server.shutdown().await;
}

#[tokio::test]
async fn backup_reminder_appears_when_overdue_and_can_be_dismissed() {
    let server = start().await;
    let addr = server.admin;
    let cookie = login_ops(addr).await;
    let call = |method: &'static str, path: &'static str| {
        let cookie = cookie.clone();
        async move { admin_call(addr, method, path, Some(&cookie), None).await }
    };

    // A new installation is not due, so there is nothing to dismiss.
    let overview = call("GET", "/api/overview").await;
    assert!(
        overview.contains(r#""backup":{"last_at":null,"due":false,"reminder_days":30}"#),
        "{overview}"
    );
    let refused = call("POST", "/api/backup/reminder/dismiss").await;
    assert_eq!(status(&refused), 409, "{refused}");
    assert!(refused.contains(r#""code":"not_due""#), "{refused}");

    // The last backup was 31 days ago.
    let store = Store::open(&server.db).await.unwrap().0;
    let long_ago = obsync::domain::time::now_ms() - 31 * 86_400_000;
    store.set_last_backup_at(Some(long_ago)).await.unwrap();
    let overview = call("GET", "/api/overview").await;
    assert!(overview.contains(r#""due":true"#), "{overview}");
    let system = call("GET", "/api/system").await;
    assert!(system.contains(r#""due":true"#), "{system}");
    assert!(system.contains(r#""backup_reminder_days":30"#), "{system}");

    let dismissed = call("POST", "/api/backup/reminder/dismiss").await;
    assert_eq!(status(&dismissed), 200, "{dismissed}");
    assert!(dismissed.contains(r#""due":false"#), "{dismissed}");
    let overview = call("GET", "/api/overview").await;
    assert!(overview.contains(r#""due":false"#), "{overview}");
    let audit = call("GET", "/api/audit?action=system.backup_reminder_dismissed").await;
    assert!(audit.contains(r#""actor_kind":"admin""#), "{audit}");
    server.shutdown().await;
}

#[tokio::test]
async fn shutdown_closes_open_event_streams() {
    let server = start().await;
    let addr = server.admin;
    let cookie = login_ops(addr).await;
    let mut events = TcpStream::connect(addr).await.unwrap();
    events
        .write_all(
            format!(
                "GET /api/events HTTP/1.1\r\nHost: {addr}\r\nCookie: obsync_session={cookie}\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut buffer = [0u8; 1024];
    let read = events.read(&mut buffer).await.unwrap();
    assert!(String::from_utf8_lossy(&buffer[..read]).starts_with("HTTP/1.1 200"));
    server.shutdown().await;
    drop(events);
}

#[tokio::test]
async fn admin_serves_the_console_outside_the_api() {
    let server = start().await;
    // Console routes need no session; whether the console was built only
    // changes the body (index page or a "not built" notice).
    let page = request(server.admin, &get("/vaults/abc")).await;
    let lower = page.to_ascii_lowercase();
    assert!(
        page.starts_with("HTTP/1.1 200") || page.contains("was not built"),
        "{page}"
    );
    assert!(
        lower.contains(
            "content-security-policy: default-src 'self'; style-src 'self' 'unsafe-inline'"
        ),
        "{page}"
    );
    assert!(!lower.contains("cache-control: no-store"), "{page}");

    let api = request(server.admin, &get("/api/nothing-here")).await;
    assert!(api.starts_with("HTTP/1.1 404"), "{api}");
    assert!(api.contains(r#""code":"not_found""#), "{api}");
    server.shutdown().await;
}

#[tokio::test]
async fn wrong_device_tokens_lock_out_until_an_administrator_lifts_it() {
    let server = start().await;
    let addr = server.admin;
    let cookie = login_ops(addr).await;
    let call = |method: &'static str, path: String, body: Option<String>| {
        let cookie = cookie.clone();
        async move { admin_call(addr, method, &path, Some(&cookie), body.as_deref()).await }
    };
    let user = call(
        "POST",
        "/api/users".into(),
        Some(r#"{"name":"alice"}"#.into()),
    )
    .await;
    let user_id = json_field(&user, "id");
    let vault = call(
        "POST",
        "/api/vaults".into(),
        Some(format!(r#"{{"user_id":"{user_id}","name":"Notes"}}"#)),
    )
    .await;
    let vault_id = json_field(&vault, "id");
    let device = call(
        "POST",
        "/api/devices".into(),
        Some(format!(r#"{{"vault_id":"{vault_id}","name":"Mac"}}"#)),
    )
    .await;
    assert_eq!(status(&device), 201, "{device}");

    let wrong = STANDARD.encode("alice-mac:obs_wrong");
    for _ in 0..5 {
        let response = request(
            server.sync,
            &format!("GET / HTTP/1.1\r\nHost: x\r\nAuthorization: Basic {wrong}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 401"), "{response}");
    }

    let key = "sync_login:alice-mac@127.0.0.1";
    let lockouts = call("GET", "/api/security/lockouts".into(), None).await;
    assert!(lockouts.contains(key), "{lockouts}");
    let cleared = call("DELETE", format!("/api/security/lockouts/{key}"), None).await;
    assert_eq!(status(&cleared), 204, "{cleared}");
    let lockouts = call("GET", "/api/security/lockouts".into(), None).await;
    assert!(!lockouts.contains(key), "{lockouts}");
    let again = call("DELETE", format!("/api/security/lockouts/{key}"), None).await;
    assert_eq!(status(&again), 404, "{again}");
    server.shutdown().await;
}
