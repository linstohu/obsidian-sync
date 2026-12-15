//! The two network planes. Each plane is an independent router bound to its
//! own listener; neither exposes the other's routes.
//! See `docs/02-architecture.md` §2.

pub mod admin;
pub mod net;
pub mod sync;

use std::{fmt, future::Future, io, net::SocketAddr, sync::Arc};

use anyhow::Context as _;
use tokio::{net::TcpListener, sync::watch};

use crate::config::Config;

/// Identifies a plane in logs and metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plane {
    Sync,
    Admin,
}

impl fmt::Display for Plane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Sync => "sync",
            Self::Admin => "admin",
        })
    }
}

/// Both listeners, bound but not yet serving.
#[derive(Debug)]
pub struct Bound {
    sync: TcpListener,
    admin: TcpListener,
}

impl Bound {
    /// Binds the sync and admin listeners.
    pub async fn bind(config: &Config) -> anyhow::Result<Self> {
        let sync = TcpListener::bind(config.sync.listen)
            .await
            .with_context(|| format!("failed to bind sync listener on {}", config.sync.listen))?;
        let admin = TcpListener::bind(config.admin.listen)
            .await
            .with_context(|| format!("failed to bind admin listener on {}", config.admin.listen))?;
        Ok(Self { sync, admin })
    }

    pub fn sync_addr(&self) -> io::Result<SocketAddr> {
        self.sync.local_addr()
    }

    pub fn admin_addr(&self) -> io::Result<SocketAddr> {
        self.admin.local_addr()
    }

    /// Serves both planes until `shutdown` resolves, then drains in-flight
    /// requests. If either plane fails, the other is stopped as well.
    pub async fn serve(
        self,
        config: &Config,
        sync_state: Arc<sync::SyncState>,
        admin_state: Arc<admin::AdminState>,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> anyhow::Result<()> {
        let (stop, stopped) = watch::channel(());

        let sync = axum::serve(
            self.sync,
            sync::router(config, sync_state).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(wait(stopped.clone()));
        let admin = admin::serve(
            self.admin,
            admin::router(Arc::clone(&admin_state)),
            admin_state.guard.clone(),
            stopped,
        );

        tokio::spawn(async move {
            shutdown.await;
            drop(stop);
        });

        tokio::try_join!(async { sync.await.context("sync plane failed") }, async {
            admin.await.context("admin plane failed")
        },)?;
        Ok(())
    }
}

/// Resolves once the paired sender is dropped.
async fn wait(mut stopped: watch::Receiver<()>) {
    // `changed` errors when the sender is dropped, which is the stop signal.
    while stopped.changed().await.is_ok() {}
}
