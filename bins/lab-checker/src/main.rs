//! `lab-checker` — runs lab check runs (step 13). Woken on Redis
//! (`<prefix>:labs:wake:checker`), and polls every few seconds so that a lost wake-up only
//! delays a run. Serves `/healthz`, `/readyz` and `/metrics` on `KUBESEC_LAB_CHECKER_HEALTH_ADDR`
//! (default `127.0.0.1:8092`).
//!
//! Commands: `serve` (default), `healthcheck` (exit 0 when this checker is ready).
#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use platform::config::{Config, parse_or, var};
use platform::http::{PostgresCheck, ReadinessCheck, RedisCheck};
use secrecy::ExposeSecret as _;

const USAGE: &str = "usage: lab-checker [serve | healthcheck]";
/// How often the checker looks for queued runs without a wake-up.
const POLL: Duration = Duration::from_secs(5);

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %format!("{e:#}"), "lab-checker failed");
            eprintln!("lab-checker: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let health_addr: SocketAddr = parse_or(
        "KUBESEC_LAB_CHECKER_HEALTH_ADDR",
        SocketAddr::from(([127, 0, 0, 1], 8092)),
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
    let config = Config::from_env("lab-checker")?;
    let _telemetry = platform::telemetry::init(&config)?;
    let labs = labs::app::LabsConfig::from_env()?;
    let pool = platform::db::connect(&config.database_url, config.database_max_connections).await?;
    let redis = platform::cache::connect(&config.redis_url).await?;
    let drivers = lab_drivers::build(&labs.driver, lab_drivers::Role::Checker)?;
    let metrics = Arc::new(lab_checker::Metrics::default());
    let checker = lab_checker::Checker::new(
        pool.clone(),
        Some(redis.clone()),
        &config.redis_prefix,
        drivers,
        var("KUBESEC_LABS_REGISTRY")?.unwrap_or_default(),
        Arc::new(learning::PgLearning::new(pool.clone())),
        Arc::new(catalog::PgCatalog::new(pool.clone())),
        Arc::clone(&metrics),
    )
    .with_shell_image(var("KUBESEC_LABS_SHELL_IMAGE")?);

    let checks: Vec<Arc<dyn ReadinessCheck>> =
        vec![Arc::new(PostgresCheck(pool)), Arc::new(RedisCheck(redis))];
    let listener = tokio::net::TcpListener::bind(health_addr).await?;
    tracing::info!(addr = %health_addr, "lab-checker health endpoint listening");
    let health = tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, lab_checker::health_router(checks, metrics))
            .with_graceful_shutdown(platform::telemetry::shutdown_signal())
            .await
        {
            tracing::error!(error = %e, "health server failed");
        }
    });

    let client = redis::Client::open(config.redis_url.expose_secret())?;
    let wake = labs::keys::RedisKeys::new(config.redis_prefix.clone()).wake_checker();
    let shutdown = platform::telemetry::shutdown_signal();
    tokio::pin!(shutdown);
    loop {
        // (Re)subscribe; without Redis the poll still finds the runs.
        let mut wakeups = match client.get_async_pubsub().await {
            Ok(mut pubsub) => match pubsub.subscribe(&wake).await {
                Ok(()) => Some(pubsub),
                Err(error) => {
                    tracing::warn!(%error, "lab-checker: no wake-ups, polling only");
                    None
                }
            },
            Err(error) => {
                tracing::warn!(%error, "lab-checker: no wake-ups, polling only");
                None
            }
        };
        loop {
            if let Err(error) = checker.drain().await {
                tracing::error!(error = %format!("{error:#}"), "lab-checker: drain failed");
            }
            let woken = async {
                match wakeups.as_mut() {
                    Some(pubsub) => pubsub.on_message().next().await.is_some(),
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = &mut shutdown => {
                    health.abort();
                    tracing::info!("lab-checker stopped");
                    return Ok(());
                }
                alive = woken => if !alive { break },
                () = tokio::time::sleep(POLL) => {}
            }
        }
    }
}
