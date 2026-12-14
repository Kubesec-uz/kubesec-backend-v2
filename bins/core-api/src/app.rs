//! Wiring: module state, routers and middleware.

use std::sync::Arc;

use axum::Router;
use platform::auth::Authenticator;
use platform::config::Config;
use platform::http::{
    HttpSettings, PostgresCheck, ReadinessCheck, RedisCheck, health_router, with_common_layers,
};
use sqlx::PgPool;
use utoipa_axum::router::OpenApiRouter;

/// Connections and settings shared by the modules.
#[derive(Clone)]
pub struct Deps {
    /// PostgreSQL pool (each module uses only its own schema).
    pub pool: PgPool,
    /// Redis connection.
    pub redis: redis::aio::ConnectionManager,
    /// Token verification.
    pub auth: Authenticator,
    /// Shared settings.
    pub config: Config,
}

impl std::fmt::Debug for Deps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deps").finish_non_exhaustive()
    }
}

/// Every module's router without state, for the OpenAPI document.
pub fn module_routers() -> Vec<OpenApiRouter> {
    Vec::new()
}

/// Every module's router with its state.
fn module_routes(_deps: &Deps) -> anyhow::Result<OpenApiRouter> {
    Ok(OpenApiRouter::new())
}

/// The complete HTTP application.
pub fn router(deps: &Deps) -> anyhow::Result<Router> {
    let (api, _doc) = module_routes(deps)?.split_for_parts();
    let checks: Vec<Arc<dyn ReadinessCheck>> = vec![
        Arc::new(PostgresCheck(deps.pool.clone())),
        Arc::new(RedisCheck(deps.redis.clone())),
    ];
    let app = Router::new()
        .merge(health_router(checks))
        .merge(api)
        .layer(platform::auth::layer(deps.auth.clone()));
    let settings = HttpSettings {
        cors_allowed_origins: deps.config.cors_allowed_origins.clone(),
        ..HttpSettings::default()
    };
    Ok(with_common_layers(app, &settings))
}

/// Runs every module's migrations (each module has its own schema and migrations table).
pub async fn migrate(pool: &PgPool) -> anyhow::Result<()> {
    for (name, migrator) in migrators() {
        tracing::info!(module = name, "running migrations");
        migrator.run(pool).await?;
    }
    Ok(())
}

/// Module migrators in a stable order.
pub fn migrators() -> Vec<(&'static str, &'static sqlx::migrate::Migrator)> {
    Vec::new()
}
