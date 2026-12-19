//! `worker` — delivers outbox events to consumers and runs periodic jobs. Serves `/healthz` and
//! `/readyz` on `KUBESEC_WORKER_HEALTH_ADDR` (default `0.0.0.0:8081`) for Kubernetes probes.
//!
//! Commands: `serve` (default), `healthcheck` (exit 0 when the worker of this container is ready).
#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;

use platform::config::{Config, parse_or};
use platform::http::{PostgresCheck, ReadinessCheck, RedisCheck, health_router};
use platform::outbox::{Relay, RelayConfig};
use tokio::sync::watch;

const USAGE: &str = "usage: worker [serve | healthcheck]";

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %format!("{e:#}"), "worker failed");
            eprintln!("worker: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let health_addr: SocketAddr = parse_or(
        "KUBESEC_WORKER_HEALTH_ADDR",
        SocketAddr::from(([0, 0, 0, 0], 8081)),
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
    let config = Config::from_env("worker")?;
    let _telemetry = platform::telemetry::init(&config)?;
    let pool = platform::db::connect(&config.database_url, config.database_max_connections).await?;
    let redis = platform::cache::connect(&config.redis_url).await?;
    let deps = worker::Deps {
        pool: pool.clone(),
        redis: redis.clone(),
        public_web_url: config.public_web_url.clone(),
        redis_prefix: config.redis_prefix.clone(),
        pdf_store: match &config.s3 {
            Some(s3) => Some(Arc::new(certificates::S3PdfStore::new(s3)?)),
            None => None,
        },
        identity: match accounts::identity::KeycloakConfig::from_env()? {
            Some(config) => Some(Arc::new(accounts::identity::KeycloakAdmin::new(config)?)),
            None => None,
        },
        mailer: match notifications::config::EmailConfig::from_env()? {
            Some(email) => Some(Arc::new(notifications::SmtpMailer::new(&email)?)),
            None => None,
        },
        live: live::provider::LiveProviders::from_env(&config, &pool, &redis)?,
    };

    let (stop_tx, stop_rx) = watch::channel(false);
    let stopped = move || {
        let mut rx = stop_rx.clone();
        async move {
            let _ = rx.wait_for(|stop| *stop).await;
        }
    };

    let relay = Relay::new(
        pool.clone(),
        worker::producer_schemas(),
        worker::handlers(&deps)?,
        RelayConfig::default(),
    );
    tracing::info!(?relay, "starting outbox relay");
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(relay.run(stopped()));

    for job in worker::jobs(&deps)? {
        let stop = stopped();
        tasks.spawn(async move {
            tokio::pin!(stop);
            let mut ticker = tokio::time::interval(job.every);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    () = &mut stop => break,
                    _ = ticker.tick() => {
                        if let Err(e) = (job.run)().await {
                            tracing::warn!(job = job.name, error = %format!("{e:#}"), "job failed");
                        }
                    }
                }
            }
        });
    }

    let checks: Vec<Arc<dyn ReadinessCheck>> =
        vec![Arc::new(PostgresCheck(pool)), Arc::new(RedisCheck(redis))];
    let listener = tokio::net::TcpListener::bind(health_addr).await?;
    tracing::info!(addr = %health_addr, "worker health endpoint listening");
    let health_stop = stopped();
    tasks.spawn(async move {
        if let Err(e) = axum::serve(listener, health_router(checks))
            .with_graceful_shutdown(health_stop)
            .await
        {
            tracing::error!(error = %e, "health server failed");
        }
    });

    platform::telemetry::shutdown_signal().await;
    let _ = stop_tx.send(true);
    while tasks.join_next().await.is_some() {}
    tracing::info!("worker stopped");
    Ok(())
}
