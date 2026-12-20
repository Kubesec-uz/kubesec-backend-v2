//! lab-checker (step 13, D-119, D-122): runs the checks of queued check runs from outside the
//! learner's reach, with its own credentials on the lab cluster, and stores the results. A pass of
//! a lesson session verifies the lesson (D-47).
#![forbid(unsafe_code)]

pub mod grade;
pub mod metrics;
pub mod rego;
pub mod run;

pub use metrics::Metrics;
pub use run::{Checker, Ended};

/// Health (`/healthz`, `/readyz`) and `/metrics`.
pub fn health_router(
    checks: Vec<std::sync::Arc<dyn platform::http::ReadinessCheck>>,
    metrics: std::sync::Arc<Metrics>,
) -> axum::Router {
    platform::http::health_router(checks).route(
        "/metrics",
        axum::routing::get(move || {
            let metrics = std::sync::Arc::clone(&metrics);
            async move {
                (
                    [(
                        axum::http::header::CONTENT_TYPE,
                        "text/plain; version=0.0.4; charset=utf-8",
                    )],
                    metrics.render(),
                )
            }
        }),
    )
}
