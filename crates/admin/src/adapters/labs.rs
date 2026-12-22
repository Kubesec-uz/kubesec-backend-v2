//! Lab administration (step 13; the AdminLabs and AdminLabTemplateNew boards): the overview,
//! sessions, settings, kill switch and test runs through `labs::app::LabsAdmin` (W1), templates
//! and validation through `labs::app::LabTemplates` (W2). Every change writes an audit row
//! (`lab.template_save`, `lab.template_status`, `lab.template_test_run`, `lab.session_stop`,
//! `lab.settings`; the audit log's actions are `<module>.<word>`).

use std::sync::Arc;

use ::labs::TemplateRefusal;
use ::labs::app::{
    AdminSessionItem, AdminTemplate, LabSettings, LabTemplates, LabsOverview, TemplateSource,
    TemplateStatus, TemplateSummary, TemplateValidation,
};
use ::labs::codes::LabProblemCode;
use ::labs::session::{LabSession, SessionState};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, InvalidField, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::i18n::RequestLocale;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::db::Outcome;
use super::http::{AdminState, PROBLEM};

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

/// The lab templates, or 503 when core-api did not wire them.
fn templates(state: &AdminState) -> ApiResult<&Arc<dyn LabTemplates>> {
    state
        .lab_templates
        .as_ref()
        .ok_or_else(|| ApiError::Unavailable(crate::texts::lab_templates_off()))
}

/// An invalid template as a 422: one field error per template error, with its position.
fn invalid(validation: TemplateValidation) -> ApiError {
    ApiError::Validation(
        validation
            .errors
            .into_iter()
            .map(|error| InvalidField {
                field: error.path.unwrap_or_default(),
                code: "template".to_owned(),
                message: match (error.line, error.column) {
                    (Some(line), Some(column)) => {
                        crate::texts::template_error_at(line, column, error.message)
                    }
                    _ => crate::texts::template_error(error.message),
                },
            })
            .collect(),
    )
}

/// The template module's refusals as answers.
fn refused(error: anyhow::Error) -> ApiError {
    match error.downcast_ref::<TemplateRefusal>() {
        Some(TemplateRefusal::NotFound) => ApiError::not_found(::labs::texts::template_not_found()),
        Some(TemplateRefusal::Exists) => LabProblemCode::LabTemplateExists
            .on(ApiError::Conflict(::labs::texts::template_exists())),
        Some(TemplateRefusal::Transition { from, to }) => {
            let detail = ::labs::texts::template_transition(
                ::labs::texts::template_status(from.as_str()),
                ::labs::texts::template_status(to.as_str()),
            );
            LabProblemCode::LabTemplateTransition.on(ApiError::Conflict(detail))
        }
        None => ApiError::Internal(error),
    }
}

/// Saves through the template module with a `lab.template_save` audit entry, written before the
/// change and settled after it (the module stores the version in its own transaction).
async fn save(
    state: &AdminState,
    admin: Uuid,
    id: Option<&str>,
    source: &str,
) -> ApiResult<AdminTemplate> {
    let templates = templates(state)?;
    let target = format!("lab-template:{}", id.unwrap_or("new"));
    let intent = state
        .db
        .intent(
            admin,
            "lab.template_save",
            target,
            json!({ "created": id.is_none() }),
        )
        .await?;
    let result = templates.save(id, source, admin).await;
    let outcome = match &result {
        Ok(Ok(_)) => Outcome::Done,
        _ => Outcome::Failed,
    };
    if let Ok(Ok(saved)) = &result {
        intent
            .retarget(format!("lab-template:{}@{}", saved.id, saved.version))
            .await?;
    }
    intent.settle(outcome).await?;
    match result {
        Ok(Ok(saved)) => Ok(saved),
        Ok(Err(validation)) => Err(invalid(validation)),
        Err(error) => Err(refused(error)),
    }
}

/// Which version to read.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct VersionQuery {
    /// Version; the newest when absent.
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
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<TemplateSummary>>> {
    Ok(Json(templates(&state)?.list().await?))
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
        (status = 409, description = "A template with this id exists (`lab-template-exists`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid template (POST …/validate lists every error)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn create_lab_template(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<TemplateSource>,
) -> ApiResult<(StatusCode, Json<AdminTemplate>)> {
    let saved = save(&state, admin.id, None, &body.source).await?;
    Ok((StatusCode::CREATED, Json(saved)))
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
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiJson(body): ApiJson<TemplateSource>,
) -> ApiResult<Json<TemplateValidation>> {
    Ok(Json(templates(&state)?.validate(&body.source).await?))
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
    Ok(Json(::labs::validate::schema().clone()))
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
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<String>,
    ApiQuery(query): ApiQuery<VersionQuery>,
) -> ApiResult<Json<AdminTemplate>> {
    let found = templates(&state)?.template(&id, query.version).await?;
    found
        .map(Json)
        .ok_or_else(|| ApiError::not_found(::labs::texts::template_not_found()))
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
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<String>,
    ApiJson(body): ApiJson<TemplateSource>,
) -> ApiResult<(StatusCode, Json<AdminTemplate>)> {
    let saved = save(&state, admin.id, Some(&id), &body.source).await?;
    Ok((StatusCode::CREATED, Json(saved)))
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
        (status = 409, description = "Not allowed from the current status (`lab-template-transition`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn set_lab_template_status(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((id, version)): ApiPath<(String, u32)>,
    ApiJson(body): ApiJson<StatusChange>,
) -> ApiResult<Json<AdminTemplate>> {
    let templates = templates(&state)?;
    let intent = state
        .db
        .intent(
            admin.id,
            "lab.template_status",
            format!("lab-template:{id}@{version}"),
            json!({ "status": body.status }),
        )
        .await?;
    let result = templates.set_status(&id, version, body.status).await;
    let outcome = match &result {
        Ok(Some(_)) => Outcome::Done,
        _ => Outcome::Failed,
    };
    intent.settle(outcome).await?;
    match result {
        Ok(Some(template)) => Ok(Json(template)),
        Ok(None) => Err(ApiError::not_found(
            ::labs::texts::template_version_not_found(),
        )),
        Err(error) => Err(refused(error)),
    }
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
        (status = 409, description = "The administrator already has a live session (`lab-active-exists`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "New sessions are paused (`lab-paused`), or the queue is full (`lab-queue-full`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn lab_test_run(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    RequestLocale(locale): RequestLocale,
    ApiPath((id, version)): ApiPath<(String, u32)>,
) -> ApiResult<(StatusCode, Json<LabSession>)> {
    let session = audited(
        &state,
        admin.id,
        "lab.template_test_run",
        format!("lab_template:{id}@{version}"),
        json!({ "version": version }),
        state.ports.labs.test_run(&id, version, admin.id, locale),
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
    RequestLocale(locale): RequestLocale,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LabSession>> {
    let stopped = audited(
        &state,
        admin.id,
        "lab.session_stop",
        format!("lab_session:{id}"),
        json!({}),
        async {
            state.ports.labs.stop(id, locale).await?.ok_or_else(|| {
                anyhow::Error::new(ApiError::not_found(::labs::texts::session_not_found()))
            })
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
