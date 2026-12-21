//! The content translation counters of the admin's "Tarjimalar" view (step 19, D-214).

use axum::Json;
use axum::extract::State;
use catalog::app::TranslationKindCounts;
use platform::auth::AdminUser;
use platform::error::{ApiResult, Problem};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::http::{AdminState, PROBLEM};

/// How far the content is translated into Russian and English.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TranslationSummary {
    /// Courses, modules, lessons and lab templates, in that order.
    pub items: Vec<TranslationKindCounts>,
}

/// Content translation counters.
///
/// Per kind of content: how many exist (every status), and per language how many have no
/// translation (`missing`), an unreviewed one (`draft`) or a `reviewed` one, which learners get.
/// Uzbek is the source and always complete. A lab template's translation counts as reviewed only
/// for the version learners start now.
#[utoipa::path(
    get, path = "/api/v1/admin/translations/summary", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Counters", body = TranslationSummary),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn translation_summary(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<TranslationSummary>> {
    let mut items = state.ports.catalog.translation_counts().await?;
    // Without the lab templates (not wired), the counters cover the catalog only.
    if let Some(templates) = &state.lab_templates {
        items.push(templates.translation_counts().await?);
    }
    Ok(Json(TranslationSummary { items }))
}
