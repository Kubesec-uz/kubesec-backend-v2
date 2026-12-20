//! `terminal-gateway` — the lab terminal socket (step 13, D-124). Listens on
//! `KUBESEC_TERMINAL_ADDR` (default `127.0.0.1:8090`): the socket at
//! `/terminal/v1/sessions/{id}?ticket=…`, `/healthz`, `/readyz` and `/metrics`.
//!
//! Commands: `serve` (default), `healthcheck` (exit 0 when this gateway is ready).
#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;

use lab_drivers::Role;
use platform::config::{Config, parse_or};
use platform::http::{PostgresCheck, ReadinessCheck, RedisCheck, health_router};
use terminal_gateway::{Gateway, Settings, router};
use tokio::sync::watch;

const USAGE: &str = "usage: terminal-gateway [serve | healthcheck]";

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %format!("{e:#}"), "terminal-gateway failed");
            eprintln!("terminal-gateway: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let addr: SocketAddr = parse_or(
        "KUBESEC_TERMINAL_ADDR",
        SocketAddr::from(([127, 0, 0, 1], 8090)),
    )?;
    match std::env::args().nth(1).as_deref() {
        None | Some("serve") => serve(addr).await,
        Some("healthcheck") => platform::http::probe_readiness(addr).await,
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => anyhow::bail!("unknown command {other:?}; {USAGE}"),
    }
}

async fn serve(addr: SocketAddr) -> anyhow::Result<()> {
    let config = Config::from_env("terminal-gateway")?;
    let labs = labs::app::LabsConfig::from_env()?;
    let _telemetry = platform::telemetry::init(&config)?;
    let pool = platform::db::connect(&config.database_url, config.database_max_connections).await?;
    let redis = platform::cache::connect(&config.redis_url).await?;
    let client = {
        use secrecy::ExposeSecret as _;
        redis::Client::open(config.redis_url.expose_secret())?
    };
    let drivers = lab_drivers::build(&labs.driver, Role::Gateway)?;
    let settings = Settings::new(
        &config.cors_allowed_origins,
        &config.public_web_url,
        &config.redis_prefix,
        labs.defaults.clone(),
    );
    let gateway = Gateway::new(pool.clone(), redis.clone(), client, drivers, settings);

    let (stop_tx, stop_rx) = watch::channel(false);
    let stopped = move || {
        let mut rx = stop_rx.clone();
        async move {
            let _ = rx.wait_for(|stop| *stop).await;
        }
    };
    gateway.start(stopped()).await?;

    let checks: Vec<Arc<dyn ReadinessCheck>> =
        vec![Arc::new(PostgresCheck(pool)), Arc::new(RedisCheck(redis))];
    let app = router(gateway.clone(), health_router(checks));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, driver = %labs.driver, "terminal-gateway listening");
    let server_stop = stopped();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(server_stop)
            .await
    });

    platform::telemetry::shutdown_signal().await;
    gateway.close_all();
    let _ = stop_tx.send(true);
    if let Err(e) = server.await? {
        tracing::error!(error = %e, "terminal-gateway server failed");
    }
    tracing::info!("terminal-gateway stopped");
    Ok(())
}
