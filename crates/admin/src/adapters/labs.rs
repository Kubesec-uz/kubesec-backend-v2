//! Lab administration (step 13 contract; the AdminLabs and AdminLabTemplateNew boards). Stubs
//! that answer 501 until W1 (overview, sessions, settings, kill switch) and W2 (templates,
//! validation, test runs) build them through `labs::app::LabsAdmin`; every change writes an audit
//! row (`lab.template.save`, `lab.template.status`, `lab.template.test_run`, `lab.session.stop`,
//! `lab.settings.update`).

use ::labs::app::{
    AdminSessionItem, AdminTemplate, LabSettings, LabsOverview, TemplateSource, TemplateStatus,
    TemplateSummary, TemplateValidation,
};
use ::labs::session::{LabSession, SessionState};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::db::Outcome;
use super::http::{AdminState, PROBLEM};

fn not_built(what: &str) -> ApiError {
    ApiError::NotImplemented(format!("{what}: step 13 (labs) is being built"))
}

/// A refusal of the labs module (`ApiError` inside the `anyhow::Error`), else a 500.
fn refusal(error: anyhow::Error) -> ApiError {
    error
        .downcast::<ApiError>()
        .unwrap_or_else(ApiError::Internal)
}

/// The users' display names in the items (from the accounts module).
async fn with_names(
    state: &AdminState,
    mut items: Vec<AdminSessionItem>,
) -> ApiResult<Vec<AdminSessionItem>> {
    let mut ids: Vec<Uuid> = items.iter().map(|i| i.user_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let profiles = state.ports.profiles.profiles(&ids).await?;
    for item in &mut items {
        if let Some(profile) = profiles.iter().find(|p| p.id == item.user_id) {
            item.user_name.clone_from(&profile.display_name);
        }
    }
    Ok(items)
}

/// Runs a change of the labs module between a `pending` audit entry and its outcome.
async fn audited<T>(
    state: &AdminState,
    admin: Uuid,
    action: &str,
    target: String,
    details: serde_json::Value,
    change: impl std::future::Future<Output = anyhow::Result<T>>,
) -> ApiResult<T> {
    let intent = state.db.intent(admin, action, target, details).await?;
    match change.await {
        Ok(value) => {
            intent.settle(Outcome::Done).await?;
            Ok(value)
        }
        Err(error) => {
            intent.settle(Outcome::Failed).await?;
            Err(refusal(error))
        }
    }
}

/// Which version to read.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct VersionQuery {
    /// Version; the newest when absent.
    #[expect(dead_code, reason = "read once the handler is built (step 13, W2)")]
    pub version: Option<u32>,
}

/// Filter of the session list.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct SessionsQuery {
    /// Only sessions in this state.
    pub state: Option<SessionState>,
}

/// A new status for a template version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StatusChange {
    /// `testing`, `published` or `disabled` (`draft` only for a version never published).
    pub status: TemplateStatus,
}

/// Pools, capacity, live sessions, templates and the limits in effect.
#[utoipa::path(
    get, path = "/api/v1/admin/labs", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Overview", body = LabsOverview),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn lab_overview(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<LabsOverview>> {
    let mut overview = state.ports.labs.overview().await.map_err(refusal)?;
    overview.active_sessions =
        with_names(&state, std::mem::take(&mut overview.active_sessions)).await?;
    Ok(Json(overview))
}

/// Every template (its newest version).
#[utoipa::path(
    get, path = "/api/v1/admin/labs/templates", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Templates", body = Vec<TemplateSummary>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn list_lab_templates(
    State(_state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<TemplateSummary>>> {
    Err(not_built("templates"))
}

/// Creates a template (version 1, draft) from YAML whose `id` is new.
#[utoipa::path(
    post, path = "/api/v1/admin/labs/templates", tag = "admin",
    security(("bearer" = [])),
    request_body = TemplateSource,
    responses(
        (status = 201, description = "Created", body = AdminTemplate),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 409, description = "A template with this id exists", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid template (POST …/validate lists every error)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn create_lab_template(
    State(_state): State<AdminState>,
    _admin: AdminUser,
    ApiJson(_body): ApiJson<TemplateSource>,
) -> ApiResult<(StatusCode, Json<AdminTemplate>)> {
    Err(not_built("create a template"))
}

/// Validates YAML without saving: every error with its line and column.
#[utoipa::path(
    post, path = "/api/v1/admin/labs/templates/validate", tag = "admin",
    security(("bearer" = [])),
    request_body = TemplateSource,
    responses(
        (status = 200, description = "Validation result", body = TemplateValidation),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn validate_lab_template(
    State(_state): State<AdminState>,
    _admin: AdminUser,
    ApiJson(_body): ApiJson<TemplateSource>,
) -> ApiResult<Json<TemplateValidation>> {
    Err(not_built("validate a template"))
}

/// The template format as JSON Schema (`api/lab-template.schema.json`), for the editor.
#[utoipa::path(
    get, path = "/api/v1/admin/labs/template-schema", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "JSON Schema (draft-07)", body = Object),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn lab_template_schema(
    State(_state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<serde_json::Value>> {
    Err(not_built("template schema"))
}

/// A template version with its history.
#[utoipa::path(
    get, path = "/api/v1/admin/labs/templates/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Template id"), VersionQuery),
    responses(
        (status = 200, description = "Template", body = AdminTemplate),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such template or version", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn lab_template(
    State(_state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(_id): ApiPath<String>,
    ApiQuery(_query): ApiQuery<VersionQuery>,
) -> ApiResult<Json<AdminTemplate>> {
    Err(not_built("a template"))
}

/// Saves YAML as the template's next version (draft).
#[utoipa::path(
    put, path = "/api/v1/admin/labs/templates/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Template id")),
    request_body = TemplateSource,
    responses(
        (status = 201, description = "New version", body = AdminTemplate),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such template", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid template, or its id is not the path's", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn save_lab_template(
    State(_state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(_id): ApiPath<String>,
    ApiJson(_body): ApiJson<TemplateSource>,
) -> ApiResult<(StatusCode, Json<AdminTemplate>)> {
    Err(not_built("save a template"))
}

/// Changes a version's status. Publishing a version unpublishes the template's previous one.
#[utoipa::path(
    put, path = "/api/v1/admin/labs/templates/{id}/versions/{version}/status", tag = "admin",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Template id"),
        ("version" = u32, Path, description = "Version"),
    ),
    request_body = StatusChange,
    responses(
        (status = 200, description = "Template version", body = AdminTemplate),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such template version", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Not allowed from the current status", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn set_lab_template_status(
    State(_state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(_path): ApiPath<(String, u32)>,
    ApiJson(_body): ApiJson<StatusChange>,
) -> ApiResult<Json<AdminTemplate>> {
    Err(not_built("template status"))
}

/// Starts a test run of a version for the calling administrator (purpose `test_run`: it never
/// counts). The board's "Sinov sessiyasini boshlash".
#[utoipa::path(
    post, path = "/api/v1/admin/labs/templates/{id}/versions/{version}/test-runs", tag = "admin",
    security(("bearer" = [])),
    params(
        ("id" = String, Path, description = "Template id"),
        ("version" = u32, Path, description = "Version"),
    ),
    responses(
        (status = 201, description = "Test session", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such template version", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The administrator already has a live session", body = Problem, content_type = PROBLEM),
        (status = 503, description = "New sessions are paused, or the queue is full", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn lab_test_run(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((id, version)): ApiPath<(String, u32)>,
) -> ApiResult<(StatusCode, Json<LabSession>)> {
    let session = audited(
        &state,
        admin.id,
        "lab.template_test_run",
        format!("lab_template:{id}@{version}"),
        json!({ "version": version }),
        state.ports.labs.test_run(&id, version, admin.id),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(session)))
}

/// Sessions, newest first (at most 200).
#[utoipa::path(
    get, path = "/api/v1/admin/labs/sessions", tag = "admin",
    security(("bearer" = [])),
    params(SessionsQuery),
    responses(
        (status = 200, description = "Sessions", body = Vec<AdminSessionItem>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn lab_sessions(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(query): ApiQuery<SessionsQuery>,
) -> ApiResult<Json<Vec<AdminSessionItem>>> {
    let items = state
        .ports
        .labs
        .sessions(query.state)
        .await
        .map_err(refusal)?;
    Ok(Json(with_names(&state, items).await?))
}

/// Stops a live session (reason `admin`).
#[utoipa::path(
    post, path = "/api/v1/admin/labs/sessions/{id}/stop", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Session", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such live session", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn admin_stop_lab_session(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LabSession>> {
    let stopped = audited(
        &state,
        admin.id,
        "lab.session_stop",
        format!("lab_session:{id}"),
        json!({}),
        async {
            state
                .ports
                .labs
                .stop(id)
                .await?
                .ok_or_else(|| anyhow::Error::new(ApiError::not_found("live session")))
        },
    )
    .await?;
    Ok(Json(stopped))
}

/// The limits and the kill switch in effect.
#[utoipa::path(
    get, path = "/api/v1/admin/labs/settings", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Settings", body = LabSettings),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn lab_settings(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<LabSettings>> {
    Ok(Json(state.ports.labs.settings().await.map_err(refusal)?))
}

/// Replaces the limits and the kill switch. Pausing stops the queued sessions; running ones go on.
#[utoipa::path(
    put, path = "/api/v1/admin/labs/settings", tag = "admin",
    security(("bearer" = [])),
    request_body = LabSettings,
    responses(
        (status = 200, description = "Settings", body = LabSettings),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "A limit out of range", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn update_lab_settings(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<LabSettings>,
) -> ApiResult<Json<LabSettings>> {
    let details = serde_json::to_value(&body).map_err(anyhow::Error::from)?;
    let settings = audited(
        &state,
        admin.id,
        "lab.settings",
        "lab_settings".to_owned(),
        details,
        state.ports.labs.update_settings(body),
    )
    .await?;
    Ok(Json(settings))
}
