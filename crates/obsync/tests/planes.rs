//! End-to-end checks of the two planes over real sockets.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers fail loudly by design"
)]

use std::{net::SocketAddr, sync::Arc, time::Duration};

use figment::{
    Figment,
    providers::{Format as _, Toml},
};
use obsync::{
    config::Config,
    couch::forward::Upstream,
    crypto::MasterKey,
    plane::{Bound, admin::AdminState, sync::SyncState},
    service::{device_auth::DeviceAuthenticator, sync_activity::SyncActivity},
    store::Store,
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
    sync::oneshot,
};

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
    sync: SocketAddr,
    admin: SocketAddr,
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
}

async fn start() -> Running {
    start_with(PRIVATE_LOOPBACK).await
}

async fn start_with(admin: &str) -> Running {
    let config = test_config(admin);
    let bound = Bound::bind(&config).await.expect("bind");
    let sync = bound.sync_addr().unwrap();
    let admin = bound.admin_addr().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
    let state = Arc::new(SyncState {
        store: store.clone(),
        auth: DeviceAuthenticator::new(store.clone(), Arc::new(MasterKey::generate().0)).unwrap(),
        // Nothing is forwarded in these tests.
        upstream: Upstream::new(&config.couchdb.url),
        activity: SyncActivity::new(store.clone()),
        reconcile: None,
        trusted_proxies: Vec::new(),
        max_request_body: config.sync.max_request_body.as_u64(),
        server_uuid: "0".repeat(32),
    });
    let admin_state = AdminState::new(&config, store);
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        bound
            .serve(&config, state, &admin_state, async {
                let _ = stopped.await;
            })
            .await
    });
    Running {
        _dir: dir,
        sync,
        admin,
        stop,
        task,
    }
}

impl Running {
    async fn shutdown(self) {
        self.stop.send(()).expect("server still running");
        tokio::time::timeout(Duration::from_secs(5), self.task)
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
    // ...and CouchDB-style paths do not exist on the admin plane.
    let on_admin = request(server.admin, &get("/_all_dbs")).await;
    assert!(on_admin.starts_with("HTTP/1.1 404"), "{on_admin}");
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
