//! The admin plane's accept loop.
//!
//! Unlike the sync plane it does not use `axum::serve`: the entry guard must
//! be able to close a connection without sending any response, which only
//! works by failing the hyper service. See `docs/05-admin-plane.md` §2.

use std::{convert::Infallible, error::Error, fmt, io, net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    response::{IntoResponse as _, Response},
};
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::{net::TcpListener, sync::watch, task::JoinSet};
use tower::ServiceExt as _;

use super::{
    error::ApiError,
    guard::{Admission, Guard},
};
use crate::plane::wait;

/// Time a client may take to send request headers.
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// How long open connections may finish after shutdown starts; event
/// streams never finish on their own, so what remains is then dropped.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
/// Pause after an accept error that is not about a single connection
/// (e.g. too many open files), so the loop does not spin.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

/// Returned by the service to make hyper drop the connection unanswered.
#[derive(Debug)]
struct Refused;

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("refused by the admin entry guard")
    }
}

impl Error for Refused {}

/// Serves `router` behind `guard` until `stopped` fires, then lets open
/// connections finish their current request.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    guard: Guard,
    stopped: watch::Receiver<()>,
) -> io::Result<()> {
    let guard = Arc::new(guard);
    let mut connections = JoinSet::new();
    loop {
        while connections.try_join_next().is_some() {}
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(error) if is_connection_error(&error) => continue,
                Err(error) => {
                    tracing::error!(%error, "admin plane failed to accept a connection");
                    tokio::time::sleep(ACCEPT_BACKOFF).await;
                    continue;
                }
            },
            () = wait(stopped.clone()) => break,
        };
        if !guard.admits_peer(peer.ip()) {
            tracing::debug!(peer = %peer.ip(), "admin connection refused by the entry guard");
            continue;
        }

        let guard = Arc::clone(&guard);
        let router = router.clone();
        let stopped = stopped.clone();
        connections.spawn(async move {
            let service = service_fn(move |request| {
                handle(Arc::clone(&guard), router.clone(), peer, request)
            });
            let connection = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_READ_TIMEOUT)
                .serve_connection(TokioIo::new(stream), service);
            tokio::pin!(connection);
            let result = tokio::select! {
                result = connection.as_mut() => result,
                () = wait(stopped) => {
                    connection.as_mut().graceful_shutdown();
                    connection.await
                }
            };
            if let Err(error) = result {
                tracing::debug!(%error, "admin connection ended with an error");
            }
        });
    }
    drop(listener);
    let drained = tokio::time::timeout(SHUTDOWN_GRACE, async {
        while connections.join_next().await.is_some() {}
    })
    .await;
    if drained.is_err() {
        tracing::debug!(
            open = connections.len(),
            "closing remaining admin connections"
        );
        connections.shutdown().await;
    }
    Ok(())
}

async fn handle(
    guard: Arc<Guard>,
    router: Router,
    peer: SocketAddr,
    request: hyper::Request<Incoming>,
) -> Result<Response, Refused> {
    match guard.admit(peer.ip(), request.headers()) {
        Admission::Close => {
            tracing::debug!(peer = %peer.ip(), "admin request refused by the entry guard");
            Err(Refused)
        }
        Admission::NotHttps => {
            tracing::warn!(
                peer = %peer.ip(),
                "admin request did not arrive over HTTPS through a trusted proxy; check \
                 admin.trusted_proxies and that the proxy sets X-Forwarded-Proto",
            );
            Ok(ApiError::https_required().into_response())
        }
        Admission::Admit(client) => {
            let mut request = request.map(Body::new);
            request.extensions_mut().insert(client);
            request
                .extensions_mut()
                .insert(crate::observe::http::ClientIp(client.ip));
            request.extensions_mut().insert(ConnectInfo(peer));
            router
                .oneshot(request)
                .await
                .map_err(|never: Infallible| match never {})
        }
    }
}

/// Errors that concern only the connection being accepted.
fn is_connection_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}
