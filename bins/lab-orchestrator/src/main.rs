//! `lab-orchestrator` — provisions lab environments and keeps them to their limits (step 13,
//! D-119). Woken on Redis (`<prefix>:labs:wake:orchestrator`) and polling every
//! `KUBESEC_LABS_POLL_SECONDS` (default 5), so a lost wake-up only delays. Serves `/healthz`,
//! `/readyz` and `/metrics` (Prometheus text) on `KUBESEC_LAB_ORCHESTRATOR_HEALTH_ADDR` (default
//! `127.0.0.1:8091`).
//!
//! Configuration besides the shared database and Redis settings: `KUBESEC_LABS_DRIVER` (`fake` or
//! `real`), `KUBESEC_LABS_REGISTRY` (the registry mirror, for `{registry}`; required with `real`),
//! `KUBESEC_LABS_SHELL_IMAGE` (the track image, for `{shell_image}` as for the shell itself),
//! `KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG` (this service's own lab-cluster credentials, with
//! `real`; the vcluster driver's other settings are in `lab_drivers::vcluster::VclusterConfig`,
//! D-136), `KUBESEC_LABS_REAP_SECONDS` (default 60).
//!
//! Commands: `serve` (default), `healthcheck` (exit 0 when the orchestrator is ready).
#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum::http::header;
use axum::response::IntoResponse;
use futures::StreamExt as _;
use lab_orchestrator::{Orchestrator, Settings, metrics};
use labs::app::LabsConfig;
use labs::keys::RedisKeys;
use platform::config::{Config, parse_or, var};
use platform::http::{PostgresCheck, ReadinessCheck, RedisCheck, health_router};
use secrecy::ExposeSecret as _;
use tokio::sync::Notify;

const USAGE: &str = "usage: lab-orchestrator [serve | healthcheck]";

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %format!("{e:#}"), "lab-orchestrator failed");
            eprintln!("lab-orchestrator: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let health_addr: SocketAddr = parse_or(
        "KUBESEC_LAB_ORCHESTRATOR_HEALTH_ADDR",
        SocketAddr::from(([127, 0, 0, 1], 8091)),
    )?;
    match std::env::args().nth(1).as_deref() {
        None | Some("serve") => serve(health_addr).await,
        Some("healthcheck") => platform::http::probe_readiness(health_addr).await,
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => anyhow::bail!("unknown command {other:?}; {USAGE}"),
    }
}

async fn serve(health_addr: SocketAddr) -> anyhow::Result<()> {
    let config = Config::from_env("lab-orchestrator")?;
    let _telemetry = platform::telemetry::init(&config)?;
    let labs = LabsConfig::from_env()?;
    let pool = platform::db::connect(&config.database_url, config.database_max_connections).await?;
    let redis = platform::cache::connect(&config.redis_url).await?;
    let registry = var("KUBESEC_LABS_REGISTRY")?;
    if labs.driver == "real" && registry.is_none() {
        anyhow::bail!("KUBESEC_LABS_REGISTRY is required with KUBESEC_LABS_DRIVER=real");
    }
    let drivers = lab_drivers::build(&labs.driver, lab_drivers::Role::Orchestrator)?;
    let settings = Settings {
        registry: registry.unwrap_or_else(|| Settings::default().registry),
        shell_image: var("KUBESEC_LABS_SHELL_IMAGE")?,
        ..Settings::default()
    };
    let keys = RedisKeys::new(config.redis_prefix.clone());
    let orchestrator = Orchestrator::new(
        pool.clone(),
        redis.clone(),
        keys.clone(),
        drivers,
        labs.defaults.clone(),
        settings,
    );
    let poll = Duration::from_secs(parse_or("KUBESEC_LABS_POLL_SECONDS", 5_u64)?.max(1));
    let reap_every = Duration::from_secs(parse_or("KUBESEC_LABS_REAP_SECONDS", 60_u64)?.max(10));

    let removed = orchestrator.reap().await?;
    tracing::info!(removed, driver = %labs.driver, "lab-orchestrator started; reaper ran");

    let wake = Arc::new(Notify::new());
    tokio::spawn(listen_for_wakeups(
        redis::Client::open(config.redis_url.expose_secret())?,
        keys.wake_orchestrator(),
        wake.clone(),
    ));

    let checks: Vec<Arc<dyn ReadinessCheck>> =
        vec![Arc::new(PostgresCheck(pool)), Arc::new(RedisCheck(redis))];
    let scrape = orchestrator.clone();
    let app = health_router(checks).route(
        "/metrics",
        axum::routing::get(move || {
            let orchestrator = scrape.clone();
            async move {
                match orchestrator.metrics().await {
                    Ok(text) => {
                        ([(header::CONTENT_TYPE, metrics::CONTENT_TYPE)], text).into_response()
                    }
                    Err(error) => {
                        tracing::warn!(error = %format!("{error:#}"), "metrics failed");
                        axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response()
                    }
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind(health_addr).await?;
    tracing::info!(addr = %health_addr, "lab-orchestrator health endpoint listening");
    let health = tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app)
            .with_graceful_shutdown(platform::telemetry::shutdown_signal())
            .await
        {
            tracing::error!(error = %e, "health server failed");
        }
    });

    let shutdown = platform::telemetry::shutdown_signal();
    tokio::pin!(shutdown);
    let mut last_reap = tokio::time::Instant::now();
    loop {
        if let Err(error) = orchestrator.tick().await {
            tracing::warn!(error = %format!("{error:#}"), "round failed");
        }
        if last_reap.elapsed() >= reap_every {
            last_reap = tokio::time::Instant::now();
            if let Err(error) = orchestrator.reap().await {
                tracing::warn!(error = %format!("{error:#}"), "reaper failed");
            }
        }
        tokio::select! {
            () = &mut shutdown => break,
            () = wake.notified() => {}
            () = tokio::time::sleep(poll) => {}
        }
    }
    tracing::info!("lab-orchestrator stopping; waiting for provisioning tasks");
    let _ = tokio::time::timeout(Duration::from_secs(20), orchestrator.idle()).await;
    let _ = health.await;
    Ok(())
}

/// Turns messages on the wake-up channel into notifications, resubscribing after a lost
/// connection (polling covers the gap).
async fn listen_for_wakeups(client: redis::Client, channel: String, wake: Arc<Notify>) {
    let mut backoff = Duration::from_millis(500);
    loop {
        let subscribed = async {
            let mut pubsub = client.get_async_pubsub().await?;
            pubsub.subscribe(&channel).await?;
            anyhow::Ok(pubsub)
        }
        .await;
        match subscribed {
            Ok(pubsub) => {
                backoff = Duration::from_millis(500);
                let mut messages = pubsub.into_on_message();
                while messages.next().await.is_some() {
                    wake.notify_one();
                }
                tracing::warn!("wake-up subscription lost; resubscribing");
            }
            Err(error) => {
                tracing::warn!(error = %format!("{error:#}"), "wake-up subscription failed");
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(30));
            }
        }
    }
}
