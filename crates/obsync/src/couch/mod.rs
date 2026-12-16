//! CouchDB clients: the streaming forward client (storage-account identity)
//! and the operations client (CouchDB admin identity, reconciler and admin
//! plane only). See `docs/02-architecture.md` §2.
//!
//! CouchDB is only reachable on the internal network, so plain HTTP is used.

mod admin;
pub mod forward;
mod transport;

pub use admin::{CouchAdmin, Probe, Security, SecurityGroup, UserDoc};
pub use transport::basic_auth;

/// Whether something answering at `base` is CouchDB, asked without
/// credentials: by its `Server` header (`CouchDB/3.5.0 ...`) or by the
/// welcome document (`{"couchdb": "Welcome", ...}`). Used to detect a
/// CouchDB that is reachable where it must not be.
pub async fn answers_as_couchdb(
    base: &url::Url,
    timeout: std::time::Duration,
) -> Result<bool, CouchError> {
    let (_, server, body) = transport::get_anonymous(&transport::client(), base, timeout).await?;
    if server.is_some_and(|server| server.starts_with("CouchDB")) {
        return Ok(true);
    }
    Ok(serde_json::from_slice::<serde_json::Value>(&body)
        .is_ok_and(|welcome| welcome.get("couchdb").is_some()))
}

/// Why a request did not get a response from CouchDB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreachable {
    /// The host name in `couchdb.url` could not be resolved.
    NameResolution,
    /// The host answered, but nothing listens on the port.
    Refused,
    /// Connecting or waiting for the response took too long.
    Timeout,
    /// Anything else, e.g. a reset connection.
    Other,
}

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NameResolution => "name resolution failed",
            Self::Refused => "connection refused",
            Self::Timeout => "timed out",
            Self::Other => "connection failed",
        })
    }
}

/// Errors talking to CouchDB. Messages never contain credentials.
#[derive(Debug, thiserror::Error)]
pub enum CouchError {
    #[error("CouchDB is unreachable ({kind}): {detail}")]
    Unreachable { kind: Unreachable, detail: String },
    #[error("CouchDB rejected the obsync admin credentials")]
    AdminRejected,
    #[error("{method} {path}: document update conflict")]
    Conflict { method: String, path: String },
    #[error("{method} {path}: unexpected status {status}: {reason}")]
    Status {
        method: String,
        path: String,
        status: u16,
        reason: String,
    },
    #[error("{method} {path}: invalid response: {reason}")]
    InvalidResponse {
        method: String,
        path: String,
        reason: String,
    },
    #[error("invalid CouchDB URL: {0}")]
    InvalidUrl(String),
}

impl CouchError {
    /// Whether retrying later may succeed without anyone changing anything.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Unreachable { .. } | Self::Conflict { .. } => true,
            Self::Status { status, .. } => *status >= 500,
            Self::AdminRejected | Self::InvalidResponse { .. } | Self::InvalidUrl(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    /// Serves one canned HTTP response and returns its URL.
    async fn serve_once(response: &'static str) -> url::Url {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request).await;
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        url::Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
    }

    async fn answers(response: &'static str) -> bool {
        super::answers_as_couchdb(&serve_once(response).await, Duration::from_secs(5))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn couchdb_is_recognised_by_its_server_header() {
        assert!(
            answers(
                "HTTP/1.1 401 Unauthorized\r\nServer: CouchDB/3.5.3 (Erlang OTP/26)\r\n\
                 Content-Length: 24\r\n\r\n{\"error\":\"unauthorized\"}"
            )
            .await
        );
    }

    #[tokio::test]
    async fn couchdb_is_recognised_by_its_welcome_document() {
        assert!(
            answers(
                "HTTP/1.1 200 OK\r\nContent-Length: 39\r\n\r\n\
                 {\"couchdb\":\"Welcome\",\"version\":\"3.5.3\"}"
            )
            .await
        );
    }

    #[tokio::test]
    async fn other_servers_are_not_couchdb() {
        assert!(
            !answers(
                "HTTP/1.1 401 Unauthorized\r\nServer: nginx\r\nContent-Length: 24\r\n\r\n\
                 {\"error\":\"unauthorized\"}"
            )
            .await
        );
    }
}
