//! `core-api` — serves the KubeSec API.
//!
//! Commands: `serve` (default), `migrate` (run all module migrations, for the pre-sync Job),
//! `openapi` (print the OpenAPI document), `healthcheck` (exit 0 when the server of this container
//! is ready).
#![forbid(unsafe_code)]

use std::process::ExitCode;
use std::sync::Arc;

use core_api::{app, openapi};
use platform::auth::{Authenticator, JwksVerifier};
use platform::config::{AuthConfig, Config};

const USAGE: &str = "usage: core-api [serve | migrate | openapi | healthcheck]";

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %format!("{e:#}"), "core-api failed");
            eprintln!("core-api: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let command = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "serve".to_owned());
    match command.as_str() {
        "openapi" => {
            print!("{}", openapi::document_json()?);
            Ok(())
        }
        "migrate" => {
            let config = Config::from_env("core-api")?;
            let _telemetry = platform::telemetry::init(&config)?;
            let pool = platform::db::connect(&config.database_url, 2).await?;
            app::migrate(&pool).await?;
            tracing::info!("migrations complete");
            Ok(())
        }
        "healthcheck" => platform::http::probe_readiness(platform::config::http_addr()?).await,
        "serve" => serve().await,
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => anyhow::bail!("unknown command {other:?}; {USAGE}"),
    }
}

async fn serve() -> anyhow::Result<()> {
    let config = Config::from_env("core-api")?;
    let _telemetry = platform::telemetry::init(&config)?;
    let auth_config = AuthConfig::from_env()?;
    let verifier = JwksVerifier::from_config(&auth_config)?;
    let auth = Authenticator::new(Arc::new(verifier), auth_config.admin_role.clone());
    let pool = platform::db::connect(&config.database_url, config.database_max_connections).await?;
    let redis = platform::cache::connect(&config.redis_url).await?;
    let live = live::provider::LiveProviders::from_env(&config, &pool, &redis)?;
    let deps = app::Deps {
        pool,
        redis,
        auth,
        config: config.clone(),
        keycloak: accounts::identity::KeycloakConfig::from_env()?,
        billing: billing::config::BillingConfig::from_env(&config.public_web_url)?,
        live,
        labs: labs::app::LabsConfig::from_env()?,
        support_email: platform::config::var("KUBESEC_SUPPORT_EMAIL")?,
        smtp_configured: platform::config::var("KUBESEC_SMTP_URL")?.is_some(),
    };
    // The first administrator, if KUBESEC_BOOTSTRAP_ADMIN_EMAIL asks for one (admin D-116). A
    // wrong address stops the start; Keycloak may still be starting, so it runs alongside.
    if let Some(wanted) = admin::BootstrapAdmin::from_env()? {
        tokio::spawn(app::bootstrap_admin(app::bootstrap(&deps)?, wanted));
    }
    app::import_seed_labs(&deps).await;
    let router = app::router(&deps)?;
    let listener = tokio::net::TcpListener::bind(config.http_addr).await?;
    tracing::info!(addr = %config.http_addr, "core-api listening");
    axum::serve(listener, router)
        .with_graceful_shutdown(platform::telemetry::shutdown_signal())
        .await?;
    Ok(())
}
