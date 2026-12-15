//! Telpora single-binary personal self-hosted server (`telpora-server`).
//!
//! Embeds `telpora-edge` (`Memory` store, zero Redis/Postgres), SQLite in WAL mode,
//! tri-mode TLS (`auto` / `manual` / `proxy`), and the embedded React panel (`rust-embed`).

pub mod api;
pub mod auth;
pub mod bridge;
pub mod config;
pub mod routes;
pub mod storage;
pub mod tls;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as HyperAutoBuilder;
use hyper_util::service::TowerToHyperService;
use serde::Serialize;
use telpora_edge::{DefaultFallback, DefaultTcpGuard, Memory, Pool, Proxy, Tcp};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;
use tower::Service;
use tracing::{error, info, warn};

use crate::api::ApiState;
use crate::auth::Auth;
use crate::bridge::Bridge;
use crate::config::{Config, TlsMode};
use crate::storage::Storage;
use crate::tls::{ManualCertResolver, build_acme_state};

/// Unified server error type mapped cleanly to HTTP status codes.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("tls error: {0}")]
    Tls(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("unauthorized: {0}")]
    Unauthorized(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("internal error: {0}")]
    Internal(String),
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    error: &'a str,
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Config(_) | Self::Storage(_) | Self::Tls(_) | Self::Io(_) | Self::Internal(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        let msg = self.to_string();
        (status, Json(ErrorBody { error: &msg })).into_response()
    }
}

/// Constructed personal server application exposing the Axum router, `Pool`, `Tcp`, and `Storage`.
#[derive(Clone)]
pub struct App {
    pub config: Arc<Config>,
    pub storage: Storage,
    pub auth: Auth,
    pub bridge: Arc<Bridge>,
    pub pool: Pool<Memory>,
    pub proxy: Proxy<Memory, Bridge, DefaultFallback>,
    pub tcp: Tcp<Memory, DefaultTcpGuard>,
}

impl App {
    /// Initializes SQLite (WAL + migrations), resolves or generates the HMAC pepper,
    /// and wires `telpora_edge::{Memory, Pool, Proxy, Tcp}` with the in-process `Bridge`.
    pub async fn build(config: Config) -> Result<Self, Error> {
        config.validate()?;
        std::fs::create_dir_all(&config.data_dir)?;

        let storage = Storage::connect(&config.database_path()).await?;

        // Resolve base domain (persisted setting overrides default if present)
        let base_domain = match storage.get_setting("base_domain").await? {
            Some(saved) if !saved.is_empty() => saved,
            _ => {
                storage
                    .set_setting("base_domain", &config.base_domain)
                    .await?;
                config.base_domain.clone()
            }
        };

        // Resolve HMAC pepper: explicit config/env -> persisted setting -> freshly generated
        let pepper = match &config.token_pepper {
            Some(p) if !p.is_empty() => p.clone(),
            _ => match storage.get_setting("token_pepper").await? {
                Some(saved) if !saved.is_empty() => saved,
                _ => {
                    let generated = Auth::generate_pepper();
                    storage.set_setting("token_pepper", &generated).await?;
                    generated
                }
            },
        };

        let ephemeral_slots = storage
            .get_setting("ephemeral_slots")
            .await?
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|&n| n >= 1)
            .unwrap_or(config.ephemeral_slots);

        let auth = Auth::new(pepper);
        let bridge = Arc::new(Bridge::new(
            storage.clone(),
            auth.clone(),
            base_domain,
            ephemeral_slots,
        ));
        let store = Arc::new(Memory::new());
        let pool = Pool::new("personal-server", store);
        let proxy = Proxy::new(pool.clone(), Arc::clone(&bridge), Arc::new(DefaultFallback));
        let tcp = Tcp::new(pool.clone(), Arc::new(DefaultTcpGuard));

        Ok(Self {
            config: Arc::new(config),
            storage,
            auth,
            bridge,
            pool,
            proxy,
            tcp,
        })
    }

    /// Returns the fully wired Axum [`Router`] (suitable for both production serving and tests).
    pub fn router(&self) -> Router {
        let state = ApiState {
            config: Arc::clone(&self.config),
            storage: self.storage.clone(),
            auth: self.auth.clone(),
            bridge: Arc::clone(&self.bridge),
            pool: self.pool.clone(),
            pending_oauth_codes: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        };
        routes::build_router(state, self.proxy.clone())
    }

    /// Serves the HTTP application on a pre-bound [`TcpListener`] until `shutdown` is cancelled.
    pub async fn serve_plain(
        &self,
        listener: TcpListener,
        shutdown: CancellationToken,
    ) -> Result<(), Error> {
        let router = self.router();
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            shutdown.cancelled().await;
        })
        .await?;
        Ok(())
    }

    /// Serves a single static TCP tunnel port on `listener` until `shutdown` is cancelled.
    pub async fn serve_tcp_port(
        &self,
        listener: TcpListener,
        public_port: u16,
        shutdown: CancellationToken,
    ) -> Result<(), Error> {
        self.tcp
            .serve(listener, public_port, shutdown)
            .await
            .map_err(|e| Error::Internal(e.to_string()))
    }

    /// Runs the full server according to `config.tls_mode` (`auto` / `manual` / `proxy`)
    /// plus listeners for all configured static TCP ports until `shutdown` is cancelled.
    pub async fn run(&self, shutdown: CancellationToken) -> Result<(), Error> {
        // Spawn static TCP port listeners configured in SQLite.
        for rec in self.storage.list_tcp_ports().await? {
            let bind_addr = SocketAddr::from(([0, 0, 0, 0], rec.port));
            match TcpListener::bind(bind_addr).await {
                Ok(listener) => {
                    let tcp = self.tcp.clone();
                    let child = shutdown.child_token();
                    let port = rec.port;
                    info!(port, "listening for static TCP tunnel");
                    tokio::spawn(async move {
                        if let Err(err) = tcp.serve(listener, port, child).await {
                            warn!(port, error = %err, "TCP port listener exited with error");
                        }
                    });
                }
                Err(err) => {
                    warn!(port = rec.port, error = %err, "failed to bind static TCP port");
                }
            }
        }

        match self.config.tls_mode {
            TlsMode::Proxy => {
                let listener = TcpListener::bind(self.config.bind).await?;
                info!(addr = %listener.local_addr()?, mode = "proxy", "telpora-server listening");
                self.serve_plain(listener, shutdown).await
            }
            TlsMode::Manual => {
                let cert_path = self
                    .config
                    .cert_path
                    .clone()
                    .ok_or_else(|| Error::Config("missing cert_path for manual TLS".into()))?;
                let key_path = self
                    .config
                    .key_path
                    .clone()
                    .ok_or_else(|| Error::Config("missing key_path for manual TLS".into()))?;
                let resolver = ManualCertResolver::load(cert_path, key_path)?;
                let tls_cfg = resolver.build_server_config()?;
                Arc::clone(&resolver).spawn_mtime_watcher(shutdown.child_token());

                // Also reload certificate on SIGHUP on Unix systems.
                #[cfg(unix)]
                {
                    let sighup_resolver = Arc::clone(&resolver);
                    let sighup_cancel = shutdown.child_token();
                    tokio::spawn(async move {
                        if let Ok(mut sig) =
                            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())
                        {
                            loop {
                                tokio::select! {
                                    () = sighup_cancel.cancelled() => return,
                                    Some(()) = sig.recv() => {
                                        if let Err(err) = sighup_resolver.reload() {
                                            warn!(error = %err, "SIGHUP TLS reload failed");
                                        }
                                    }
                                }
                            }
                        }
                    });
                }

                let listener = TcpListener::bind(self.config.bind).await?;
                info!(addr = %listener.local_addr()?, mode = "manual", "telpora-server listening (TLS)");
                serve_tls(
                    listener,
                    TlsAcceptor::from(tls_cfg),
                    self.router(),
                    shutdown,
                )
                .await
            }
            TlsMode::Auto => {
                let base_domain = self.bridge.base_domain().await;
                let mut domains = vec![base_domain.clone()];
                domains.extend(self.bridge.slots().all_domains(&base_domain));
                for sub in self.storage.list_subdomains().await? {
                    domains.push(format!("{}.{base_domain}", sub.name));
                }
                for dom in self.storage.list_domains().await? {
                    if dom.verified_at.is_some() {
                        domains.push(dom.host);
                    }
                }

                let mut state = build_acme_state(&self.config, domains)?;
                let tls_cfg = state.default_rustls_config();
                let http01_service = state.http01_challenge_tower_service();

                // Drive ACME certificate renewals in the background.
                let acme_cancel = shutdown.child_token();
                tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            () = acme_cancel.cancelled() => return,
                            event = state.next() => {
                                match event {
                                    Some(Ok(ok)) => info!(event = ?ok, "acme event"),
                                    Some(Err(err)) => warn!(error = ?err, "acme error"),
                                    None => return,
                                }
                            }
                        }
                    }
                });

                // Optional HTTP-01 challenge listener on port 80.
                if let Some(http_addr) = self.config.http_bind {
                    match TcpListener::bind(http_addr).await {
                        Ok(http_listener) => {
                            let child = shutdown.child_token();
                            let challenge_router = Router::new().fallback_service(http01_service);
                            info!(addr = %http_addr, "listening for ACME HTTP-01 challenges");
                            tokio::spawn(async move {
                                let _ = axum::serve(http_listener, challenge_router)
                                    .with_graceful_shutdown(async move {
                                        child.cancelled().await;
                                    })
                                    .await;
                            });
                        }
                        Err(err) => {
                            warn!(addr = %http_addr, error = %err, "failed to bind HTTP-01 listener (falling back to TLS-ALPN-01 only)");
                        }
                    }
                }

                let listener = TcpListener::bind(self.config.bind).await?;
                info!(addr = %listener.local_addr()?, mode = "auto", "telpora-server listening (ACME TLS)");
                serve_tls(
                    listener,
                    TlsAcceptor::from(tls_cfg),
                    self.router(),
                    shutdown,
                )
                .await
            }
        }
    }
}

/// Serves an Axum [`Router`] over TLS (`tokio-rustls` + `hyper-util` HTTP/1.1 & HTTP/2).
async fn serve_tls(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    router: Router,
    shutdown: CancellationToken,
) -> Result<(), Error> {
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return Ok(()),
            accepted = listener.accept() => {
                let (tcp_stream, peer) = accepted?;
                let acceptor = acceptor.clone();
                let mut make_svc = router.clone().into_make_service_with_connect_info::<SocketAddr>();
                tokio::spawn(async move {
                    let tls_stream = match acceptor.accept(tcp_stream).await {
                        Ok(s) => s,
                        Err(err) => {
                            warn!(%peer, error = %err, "TLS handshake failed");
                            return;
                        }
                    };
                    let svc = make_svc.call(peer).await.unwrap_or_else(|e| match e {});
                    let hyper_svc = TowerToHyperService::new(svc);
                    let io = TokioIo::new(tls_stream);
                    if let Err(err) = HyperAutoBuilder::new(TokioExecutor::new())
                        .serve_connection_with_upgrades(io, hyper_svc)
                        .await
                    {
                        error!(%peer, error = %err, "TLS HTTP connection error");
                    }
                });
            }
        }
    }
}
