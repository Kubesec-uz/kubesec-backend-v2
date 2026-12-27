//! CTF administration (step 20, contract 3.9) through `ctf::app::CtfAdmin`: challenges with
//! their texts, hints, files and YAML, events with their monitor and the actions of a running
//! event. Every change is made in the transaction that writes its audit row (`ctf.<word>`);
//! the stream's nudge goes out after the commit. No route and no audit row carries a flag, its
//! hash or a pattern.

use std::sync::Arc;

use ::ctf::app::{
    AdminAttachment, AdminChallenge, AdminChallengeSummary, AdminEvent, AdminHint, AdminScoreboard,
    ChallengeDetail, ChallengeDraft, ChallengeExport, ChallengePatch, ChallengeSource,
    ChallengeStatusChange, ChallengeTranslation, CtfAdmin, Disqualify, EventChallengeList,
    EventDraft, EventPatch, ExtendEvent, HideChallenge, HintDraft, HintList, InviteCode, Monitor,
    Reinstate, StreamEventKind, SubmissionView, Writeups,
};
use ::labs::app::TemplateValidation;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, InvalidField, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery, BodyLimit};
use platform::i18n::{Locale, RequestLocale};
use platform::pagination::Page;
use serde::Deserialize;
use serde_json::json;
use utoipa::IntoParams;
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt as _};
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};
use super::uploads::UploadSlot;

const SUBMISSIONS_PAGE: u32 = 50;

/// The attachment upload takes bodies up to 20 MiB; every other route keeps the server's limit
/// (`platform::http::HttpSettings::body_limits`).
pub const CTF_ATTACHMENT_BODY_LIMIT: BodyLimit = BodyLimit::post(
    "/api/v1/admin/ctf/challenges/{id}/attachments",
    ::ctf::MAX_ATTACHMENT_BYTES,
);

/// The CTF module, or 503 when core-api did not wire it.
fn ctf(state: &AdminState) -> ApiResult<&Arc<dyn CtfAdmin>> {
    state
        .ctf
        .as_ref()
        .ok_or_else(|| ApiError::Unavailable(::ctf::texts::ctf_off()).with_code("ctf-off"))
}

fn challenge_target(id: Uuid) -> String {
    format!("ctf-challenge:{id}")
}

fn event_target(id: Uuid) -> String {
    format!("ctf-event:{id}")
}

/// An invalid challenge file as a 422: one field error per error, with its position.
fn invalid(validation: TemplateValidation) -> ApiError {
    ApiError::Validation(
        validation
            .errors
            .into_iter()
            .map(|error| InvalidField {
                field: error.path.unwrap_or_default(),
                code: "challenge".to_owned(),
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

/// The name of an uploaded file.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct AttachmentName {
    /// File name as learners see it (1–120 characters, no path).
    pub name: String,
}

/// The language of a preview.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct PreviewQuery {
    /// `uz`, `ru` or `en`; the request's language when absent.
    pub locale: Option<Locale>,
}

/// A page of the submission log.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct SubmissionsQuery {
    /// `nextCursor` of the page before.
    pub cursor: Option<String>,
    /// Page size, 1–200 (50 when absent).
    pub limit: Option<u32>,
}

/// Every challenge, newest change first. No flag, hash or pattern is ever returned.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/challenges", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Challenges", body = Vec<AdminChallengeSummary>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn list_ctf_challenges(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<AdminChallengeSummary>>> {
    Ok(Json(ctf(&state)?.challenges().await?))
}

/// Creates a challenge (draft). The flag is stored as a keyed hash (a pattern: sealed).
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/challenges", tag = "admin",
    security(("bearer" = [])),
    request_body = ChallengeDraft,
    responses(
        (status = 201, description = "Created", body = AdminChallenge),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn create_ctf_challenge(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<ChallengeDraft>,
) -> ApiResult<(StatusCode, Json<AdminChallenge>)> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let flag = body.flag.is_some();
    let made = port.create_challenge(change.conn(), admin.id, body).await?;
    change
        .commit(
            "ctf.challenge_create",
            challenge_target(made.id),
            json!({ "slug": made.slug, "flagSet": flag }),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// One challenge with its translations, hints and attachments.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/challenges/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Challenge id")),
    responses(
        (status = 200, description = "Challenge", body = AdminChallenge),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such challenge", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn ctf_challenge_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminChallenge>> {
    Ok(Json(ctf(&state)?.challenge(id).await?))
}

/// Changes a challenge. A new flag replaces the stored hash; the old one is gone.
#[utoipa::path(
    patch, path = "/api/v1/admin/ctf/challenges/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Challenge id")),
    request_body = ChallengePatch,
    responses(
        (status = 200, description = "Changed", body = AdminChallenge),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such challenge", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn update_ctf_challenge(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ChallengePatch>,
) -> ApiResult<Json<AdminChallenge>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let flag = body.flag.is_some();
    let changed = port.update_challenge(change.conn(), id, body).await?;
    change
        .commit(
            "ctf.challenge_update",
            challenge_target(id),
            json!({ "part": "fields", "flagChanged": flag }),
        )
        .await?;
    Ok(Json(changed))
}

/// Saves the Russian or English text of a challenge (Uzbek is the challenge itself).
#[utoipa::path(
    put, path = "/api/v1/admin/ctf/challenges/{id}/translations/{locale}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Challenge id"), ("locale" = Locale, Path, description = "`ru` or `en`")),
    request_body = ChallengeTranslation,
    responses(
        (status = 200, description = "Saved", body = AdminChallenge),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such challenge", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn set_ctf_challenge_translation(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((id, locale)): ApiPath<(Uuid, Locale)>,
    ApiJson(body): ApiJson<ChallengeTranslation>,
) -> ApiResult<Json<AdminChallenge>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let changed = port
        .set_translation(change.conn(), id, locale, body)
        .await?;
    change
        .commit(
            "ctf.challenge_update",
            challenge_target(id),
            json!({ "part": "translation", "locale": locale }),
        )
        .await?;
    Ok(Json(changed))
}

/// Replaces the whole hint list of a challenge (a hint with an `id` keeps it).
#[utoipa::path(
    put, path = "/api/v1/admin/ctf/challenges/{id}/hints", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Challenge id")),
    request_body = HintList,
    responses(
        (status = 200, description = "Saved", body = AdminChallenge),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such challenge", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn set_ctf_challenge_hints(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<HintList>,
) -> ApiResult<Json<AdminChallenge>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let count = body.hints.len();
    let changed = port.set_hints(change.conn(), id, body.hints).await?;
    change
        .commit(
            "ctf.challenge_update",
            challenge_target(id),
            json!({ "part": "hints", "count": count }),
        )
        .await?;
    Ok(Json(changed))
}

/// Adds a file to a challenge: the raw body, at most 20 MiB, its name in `?name=`.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/challenges/{id}/attachments", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Challenge id"), AttachmentName),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "The file"),
    responses(
        (status = 201, description = "Stored", body = AdminAttachment),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 429, description = "More than 30 uploads a minute or 300 an hour by this account, over all upload routes (`rate-limited`, with `Retry-After`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such challenge", body = Problem, content_type = PROBLEM),
        (status = 413, description = "Larger than 20 MiB", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn add_ctf_attachment(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    _slot: UploadSlot,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<AttachmentName>,
    bytes: Bytes,
) -> ApiResult<(StatusCode, Json<AdminAttachment>)> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let added = port
        .add_attachment(change.conn(), id, &query.name, bytes)
        .await?;
    change
        .commit(
            "ctf.attachment_add",
            challenge_target(id),
            json!({ "attachment": added.id, "name": added.name, "sizeBytes": added.size_bytes }),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(added)))
}

/// Removes a file of a challenge.
#[utoipa::path(
    delete, path = "/api/v1/admin/ctf/challenges/{id}/attachments/{attId}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Challenge id"), ("attId" = Uuid, Path, description = "Attachment id")),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such challenge or attachment", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn remove_ctf_attachment(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((id, attachment)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let removed = port
        .remove_attachment(change.conn(), id, attachment)
        .await?;
    change
        .commit(
            "ctf.attachment_remove",
            challenge_target(id),
            json!({ "attachment": removed.id, "name": removed.name }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes the status of a challenge (`draft`, `ready`, `archived`).
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/challenges/{id}/status", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Challenge id")),
    request_body = ChallengeStatusChange,
    responses(
        (status = 200, description = "Changed", body = AdminChallenge),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such challenge", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn set_ctf_challenge_status(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ChallengeStatusChange>,
) -> ApiResult<Json<AdminChallenge>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let changed = port
        .set_challenge_status(change.conn(), id, body.status)
        .await?;
    change
        .commit(
            "ctf.challenge_status",
            challenge_target(id),
            json!({ "status": body.status }),
        )
        .await?;
    Ok(Json(changed))
}

/// What a learner would get for this challenge, in a language.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/challenges/{id}/preview", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Challenge id"), PreviewQuery),
    responses(
        (status = 200, description = "Preview", body = ChallengeDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such challenge", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn preview_ctf_challenge(
    State(state): State<AdminState>,
    _admin: AdminUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<PreviewQuery>,
) -> ApiResult<Json<ChallengeDetail>> {
    let locale = query.locale.unwrap_or(locale);
    Ok(Json(ctf(&state)?.preview(id, locale).await?))
}

/// Imports a challenge from YAML: replaces the one with its `id` (else its slug), else creates it.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/challenges/import", tag = "admin",
    security(("bearer" = [])),
    request_body = ChallengeSource,
    responses(
        (status = 200, description = "Replaced", body = AdminChallenge),
        (status = 201, description = "Created", body = AdminChallenge),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid file (POST …/import/validate lists every error)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn import_ctf_challenge(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<ChallengeSource>,
) -> ApiResult<(StatusCode, Json<AdminChallenge>)> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let (saved, created) = port
        .import(change.conn(), admin.id, &body.source)
        .await?
        .map_err(invalid)?;
    change
        .commit(
            "ctf.challenge_import",
            challenge_target(saved.id),
            json!({ "slug": saved.slug, "created": created }),
        )
        .await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(saved)))
}

/// Validates a challenge file without saving: every error with its line and column.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/challenges/import/validate", tag = "admin",
    security(("bearer" = [])),
    request_body = ChallengeSource,
    responses(
        (status = 200, description = "Validation result", body = TemplateValidation),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn validate_ctf_import(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiJson(body): ApiJson<ChallengeSource>,
) -> ApiResult<Json<TemplateValidation>> {
    Ok(Json(ctf(&state)?.validate_import(&body.source).await?))
}

/// The challenge as YAML. The flag leaves only as its keyed hash (a pattern: sealed), so the file
/// imports back only on a server with the same keys.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/challenges/{id}/export", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Challenge id")),
    responses(
        (status = 200, description = "The file", body = ChallengeExport),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such challenge", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn export_ctf_challenge(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<ChallengeExport>> {
    Ok(Json(ctf(&state)?.export(id).await?))
}

/// The challenge file format as JSON Schema (`api/ctf-challenge.schema.json`), for the editor.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/challenge-schema", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "JSON Schema (draft-07)", body = Object),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn ctf_challenge_schema(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(ctf(&state)?.challenge_schema().clone()))
}

/// Every event, newest first, with its derived state.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/events", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Events", body = Vec<AdminEvent>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn list_ctf_events(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<AdminEvent>>> {
    Ok(Json(ctf(&state)?.events().await?))
}

/// Creates an event (draft).
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events", tag = "admin",
    security(("bearer" = [])),
    request_body = EventDraft,
    responses(
        (status = 201, description = "Created", body = AdminEvent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn create_ctf_event(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<EventDraft>,
) -> ApiResult<(StatusCode, Json<AdminEvent>)> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let made = port.create_event(change.conn(), admin.id, body).await?;
    change
        .commit(
            "ctf.event_create",
            event_target(made.id),
            json!({ "slug": made.slug }),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// One event with its challenges.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/events/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    responses(
        (status = 200, description = "Event", body = AdminEvent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn ctf_event_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminEvent>> {
    Ok(Json(ctf(&state)?.event(id).await?))
}

/// Changes an event. What a running event no longer lets change answers 409.
#[utoipa::path(
    patch, path = "/api/v1/admin/ctf/events/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    request_body = EventPatch,
    responses(
        (status = 200, description = "Changed", body = AdminEvent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn update_ctf_event(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<EventPatch>,
) -> ApiResult<Json<AdminEvent>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let revealed = body.scoreboard_revealed;
    let changed = port.update_event(change.conn(), id, body).await?;
    change
        .commit(
            "ctf.event_update",
            event_target(id),
            json!({ "part": "fields", "scoreboardRevealed": revealed }),
        )
        .await?;
    port.nudge(id, StreamEventKind::Event).await;
    port.nudge(id, StreamEventKind::Scoreboard).await;
    Ok(Json(changed))
}

/// Sets the challenges of an event, in order.
#[utoipa::path(
    put, path = "/api/v1/admin/ctf/events/{id}/challenges", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    request_body = EventChallengeList,
    responses(
        (status = 200, description = "Saved", body = AdminEvent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn set_ctf_event_challenges(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<EventChallengeList>,
) -> ApiResult<Json<AdminEvent>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let count = body.challenge_ids.len();
    let changed = port
        .set_event_challenges(change.conn(), id, body.challenge_ids)
        .await?;
    change
        .commit(
            "ctf.event_update",
            event_target(id),
            json!({ "part": "challenges", "count": count }),
        )
        .await?;
    port.nudge(id, StreamEventKind::Event).await;
    Ok(Json(changed))
}

/// Publishes an event: learners see it from now on (its challenges only from its start).
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events/{id}/publish", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    responses(
        (status = 200, description = "Changed", body = AdminEvent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn publish_ctf_event(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminEvent>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let changed = port.set_published(change.conn(), id, true).await?;
    change
        .commit("ctf.event_publish", event_target(id), json!({}))
        .await?;
    port.nudge(id, StreamEventKind::Event).await;
    Ok(Json(changed))
}

/// Makes a published event a draft again; only before it starts.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events/{id}/unpublish", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    responses(
        (status = 200, description = "Changed", body = AdminEvent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn unpublish_ctf_event(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminEvent>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let changed = port.set_published(change.conn(), id, false).await?;
    change
        .commit("ctf.event_unpublish", event_target(id), json!({}))
        .await?;
    port.nudge(id, StreamEventKind::Event).await;
    Ok(Json(changed))
}

/// Makes a new invite code for an event. It is shown once; only its hash is kept.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events/{id}/invite-code", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    responses(
        (status = 200, description = "The code", body = InviteCode),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn new_ctf_invite_code(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<InviteCode>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let code = port.new_invite_code(change.conn(), id).await?;
    change
        .commit("ctf.event_invite", event_target(id), json!({}))
        .await?;
    Ok(Json(code))
}

/// The monitor of an event: counts, wrong rates, recent tries and incidents.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/events/{id}/monitor", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    responses(
        (status = 200, description = "Monitor", body = Monitor),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn ctf_event_monitor(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Monitor>> {
    Ok(Json(ctf(&state)?.monitor(id).await?))
}

/// The full scoreboard of an event: never frozen, with the disqualified.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/events/{id}/scoreboard", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    responses(
        (status = 200, description = "Scoreboard", body = AdminScoreboard),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn ctf_event_scoreboard(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminScoreboard>> {
    Ok(Json(ctf(&state)?.scoreboard(id).await?))
}

/// The submission log of an event, newest first. A try is its hash and length in storage; the
/// answer carries neither the flag nor the hash.
#[utoipa::path(
    get, path = "/api/v1/admin/ctf/events/{id}/submissions", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id"), SubmissionsQuery),
    responses(
        (status = 200, description = "A page of tries", body = Page<SubmissionView>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn ctf_event_submissions(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<SubmissionsQuery>,
) -> ApiResult<Json<Page<SubmissionView>>> {
    let before = match query.cursor.as_deref() {
        None => None,
        Some(cursor) => Some(Uuid::parse_str(cursor).map_err(|_| {
            ApiError::field("cursor", "invalid", platform::texts::cursor_invalid())
        })?),
    };
    let limit = query.limit.unwrap_or(SUBMISSIONS_PAGE).clamp(1, 200);
    Ok(Json(ctf(&state)?.submissions(id, before, limit).await?))
}

/// Hides a challenge of a running event (or shows it again). Hidden: no tries, no points.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events/{id}/challenges/{cid}/hide", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id"), ("cid" = Uuid, Path, description = "Challenge id")),
    request_body = HideChallenge,
    responses(
        (status = 200, description = "Changed", body = AdminEvent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event or challenge in it", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn hide_ctf_challenge(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((id, challenge)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<HideChallenge>,
) -> ApiResult<Json<AdminEvent>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let changed = port
        .hide_challenge(change.conn(), id, challenge, body.hidden)
        .await?;
    change
        .commit(
            "ctf.challenge_hide",
            event_target(id),
            json!({ "challenge": challenge, "hidden": body.hidden }),
        )
        .await?;
    port.nudge(id, StreamEventKind::Event).await;
    port.nudge(id, StreamEventKind::Scoreboard).await;
    Ok(Json(changed))
}

/// Adds a hint to a challenge for this event only.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events/{id}/challenges/{cid}/hints", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id"), ("cid" = Uuid, Path, description = "Challenge id")),
    request_body = HintDraft,
    responses(
        (status = 201, description = "Added", body = AdminHint),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event or challenge in it", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn add_ctf_event_hint(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((id, challenge)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<HintDraft>,
) -> ApiResult<(StatusCode, Json<AdminHint>)> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let added = port
        .add_event_hint(change.conn(), id, challenge, body)
        .await?;
    change
        .commit(
            "ctf.hint_add",
            event_target(id),
            json!({ "challenge": challenge, "hint": added.id, "cost": added.cost }),
        )
        .await?;
    port.nudge(id, StreamEventKind::Event).await;
    Ok((StatusCode::CREATED, Json(added)))
}

/// Moves the end of an event later.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events/{id}/extend", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    request_body = ExtendEvent,
    responses(
        (status = 200, description = "Extended", body = AdminEvent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn extend_ctf_event(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ExtendEvent>,
) -> ApiResult<Json<AdminEvent>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let changed = port.extend(change.conn(), id, &body.ends_at).await?;
    change
        .commit(
            "ctf.event_extend",
            event_target(id),
            json!({ "endsAt": changed.ends_at }),
        )
        .await?;
    port.nudge(id, StreamEventKind::Event).await;
    Ok(Json(changed))
}

/// Disqualifies a participant or a team: off the board of the learners, no further tries.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events/{id}/disqualify", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    request_body = Disqualify,
    responses(
        (status = 204, description = "Disqualified"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event, participant or team", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn ctf_disqualify(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<Disqualify>,
) -> ApiResult<StatusCode> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let details =
        json!({ "userId": body.user_id, "teamId": body.team_id, "reason": body.reason.trim() });
    port.disqualify(change.conn(), id, body).await?;
    change
        .commit("ctf.disqualify", event_target(id), details)
        .await?;
    port.nudge(id, StreamEventKind::Scoreboard).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a disqualification back.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events/{id}/reinstate", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    request_body = Reinstate,
    responses(
        (status = 204, description = "Reinstated"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event, participant or team", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn ctf_reinstate(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<Reinstate>,
) -> ApiResult<StatusCode> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let details = json!({ "userId": body.user_id, "teamId": body.team_id });
    port.reinstate(change.conn(), id, body).await?;
    change
        .commit("ctf.reinstate", event_target(id), details)
        .await?;
    port.nudge(id, StreamEventKind::Scoreboard).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Opens or closes write-ups for a finished event.
#[utoipa::path(
    post, path = "/api/v1/admin/ctf/events/{id}/writeups", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Event id")),
    request_body = Writeups,
    responses(
        (status = 200, description = "Changed", body = AdminEvent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 503, description = "CTF is not set up on this server (`ctf-off`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Refused in this state (the problem's `code` says why)", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn set_ctf_writeups(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<Writeups>,
) -> ApiResult<Json<AdminEvent>> {
    let port = ctf(&state)?;
    let mut change = state.db.change(admin.id).await?;
    let changed = port.set_writeups(change.conn(), id, body.open).await?;
    change
        .commit(
            "ctf.writeups",
            event_target(id),
            json!({ "open": body.open }),
        )
        .await?;
    port.nudge(id, StreamEventKind::Event).await;
    Ok(Json(changed))
}

/// The CTF routes of the admin API.
pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(list_ctf_challenges, create_ctf_challenge))
        .routes(routes!(import_ctf_challenge))
        .routes(routes!(validate_ctf_import))
        .routes(routes!(ctf_challenge_schema))
        .routes(routes!(ctf_challenge_detail, update_ctf_challenge))
        .routes(routes!(set_ctf_challenge_translation))
        .routes(routes!(set_ctf_challenge_hints))
        // One byte more than the largest file, so that a larger one without a declared length
        // reaches the port's own check and gets its message.
        .routes(
            routes!(add_ctf_attachment)
                .layer(DefaultBodyLimit::max(::ctf::MAX_ATTACHMENT_BYTES + 1)),
        )
        .routes(routes!(remove_ctf_attachment))
        .routes(routes!(set_ctf_challenge_status))
        .routes(routes!(preview_ctf_challenge))
        .routes(routes!(export_ctf_challenge))
        .routes(routes!(list_ctf_events, create_ctf_event))
        .routes(routes!(ctf_event_detail, update_ctf_event))
        .routes(routes!(set_ctf_event_challenges))
        .routes(routes!(publish_ctf_event))
        .routes(routes!(unpublish_ctf_event))
        .routes(routes!(new_ctf_invite_code))
        .routes(routes!(ctf_event_monitor))
        .routes(routes!(ctf_event_scoreboard))
        .routes(routes!(ctf_event_submissions))
        .routes(routes!(hide_ctf_challenge))
        .routes(routes!(add_ctf_event_hint))
        .routes(routes!(extend_ctf_event))
        .routes(routes!(ctf_disqualify))
        .routes(routes!(ctf_reinstate))
        .routes(routes!(set_ctf_writeups))
}
