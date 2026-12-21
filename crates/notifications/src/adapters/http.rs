//! The learner's notifications and channel preferences.

use std::collections::HashSet;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiQuery};
use platform::i18n::RequestLocale;
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::PgNotifications;
use crate::domain::{Channels, NotificationKind, PrefKey};
use crate::texts;

/// State of the notifications routes.
#[derive(Debug, Clone)]
pub struct NotificationsState {
    pub(crate) db: PgNotifications,
}

impl NotificationsState {
    /// State over storage.
    pub fn new(db: PgNotifications) -> Self {
        Self { db }
    }
}

/// The notifications routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<NotificationsState> {
    OpenApiRouter::new()
        .routes(routes!(list))
        .routes(routes!(mark_read))
        .routes(routes!(get_preferences, put_preferences))
}

const PROBLEM: &str = "application/problem+json";
/// Most ids in one mark-read request.
const MARK_READ_MAX: usize = 100;

/// A notification.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotificationItem {
    /// Id.
    pub id: Uuid,
    /// What it is about; the frontend picks the tone from it.
    pub kind: NotificationKind,
    /// Title, in the request's language (`Accept-Language`, else Uzbek).
    pub title: String,
    /// Body, in the request's language. Course, class and thread titles and people's names in it
    /// are as their authors wrote them.
    pub body: String,
    /// Creation time (RFC 3339).
    pub created_at: String,
    /// Whether the user has read it.
    pub read: bool,
    /// Where it leads in the web app, a path such as `/classes/<id>`; `null` for nowhere.
    pub link: Option<String>,
}

/// A page of notifications, newest first.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPage {
    /// Items of this page.
    pub items: Vec<NotificationItem>,
    /// Cursor for the next page; `null` on the last page.
    pub next_cursor: Option<String>,
    /// Unread notifications in total (not only on this page).
    pub unread_count: i64,
}

/// The caller's notifications, newest first, in the request's language.
#[utoipa::path(
    get, path = "/api/v1/me/notifications", tag = "notifications",
    security(("bearer" = [])),
    params(PageQuery),
    responses(
        (status = 200, description = "Notifications", body = NotificationPage),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Bad cursor or limit", body = Problem, content_type = PROBLEM),
    )
)]
async fn list(
    State(state): State<NotificationsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> ApiResult<Json<NotificationPage>> {
    let limit = query.limit()?;
    let rows = state
        .db
        .page(user.id, query.after_id()?, query.fetch_limit()?, locale)
        .await?;
    let page = Page::from_rows(rows, limit, |r| vec![r.id.to_string()]);
    let unread_count = state.db.unread_count(user.id).await?;
    Ok(Json(NotificationPage {
        items: page
            .items
            .into_iter()
            .map(|r| NotificationItem {
                id: r.id,
                kind: r.kind,
                title: r.title,
                body: r.body,
                created_at: rfc3339(r.created_at),
                read: r.read_at.is_some(),
                link: r.link,
            })
            .collect(),
        next_cursor: page.next_cursor,
        unread_count,
    }))
}

/// Which notifications to mark read.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkRead {
    /// Ids to mark (at most 100); omit or `null` to mark all. Ids of other users' notifications
    /// are ignored.
    #[serde(default)]
    pub ids: Option<Vec<Uuid>>,
}

/// Marks the caller's notifications read. Send `{}` to mark all.
#[utoipa::path(
    post, path = "/api/v1/me/notifications/read", tag = "notifications",
    security(("bearer" = [])),
    request_body = MarkRead,
    responses(
        (status = 204, description = "Marked"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Too many ids", body = Problem, content_type = PROBLEM),
    )
)]
async fn mark_read(
    State(state): State<NotificationsState>,
    user: AuthUser,
    ApiJson(body): ApiJson<MarkRead>,
) -> ApiResult<StatusCode> {
    if let Some(ids) = &body.ids
        && ids.len() > MARK_READ_MAX
    {
        return Err(ApiError::field(
            "ids",
            "length",
            platform::texts::at_most_items(MARK_READ_MAX),
        ));
    }
    state.db.mark_read(user.id, body.ids.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Channel switches of one preference key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preference {
    /// Group of notifications.
    pub key: PrefKey,
    /// Send e-mail.
    pub email: bool,
    /// Send Telegram messages (stored; sending is not built yet).
    pub telegram: bool,
}

fn to_api(prefs: Vec<(PrefKey, Channels)>) -> Vec<Preference> {
    prefs
        .into_iter()
        .map(|(key, c)| Preference {
            key,
            email: c.email,
            telegram: c.telegram,
        })
        .collect()
}

/// The caller's notification switches, one entry per key (defaults included).
#[utoipa::path(
    get, path = "/api/v1/me/notification-preferences", tag = "notifications",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Preferences", body = Vec<Preference>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn get_preferences(
    State(state): State<NotificationsState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<Preference>>> {
    Ok(Json(to_api(state.db.preferences(user.id).await?)))
}

/// Sets the caller's switches. Keys left out keep their value; each key at most once. Account
/// and payment messages are always e-mailed and have no switch.
#[utoipa::path(
    put, path = "/api/v1/me/notification-preferences", tag = "notifications",
    security(("bearer" = [])),
    request_body = Vec<Preference>,
    responses(
        (status = 200, description = "All preferences after the change", body = Vec<Preference>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Unknown or repeated key", body = Problem, content_type = PROBLEM),
    )
)]
async fn put_preferences(
    State(state): State<NotificationsState>,
    user: AuthUser,
    ApiJson(body): ApiJson<Vec<Preference>>,
) -> ApiResult<Json<Vec<Preference>>> {
    let mut seen = HashSet::new();
    for pref in &body {
        if !seen.insert(pref.key) {
            return Err(ApiError::field(
                "key",
                "duplicate",
                texts::duplicate_key(pref.key.as_str()),
            ));
        }
    }
    let prefs: Vec<(PrefKey, Channels)> = body
        .iter()
        .map(|p| {
            (
                p.key,
                Channels {
                    email: p.email,
                    telegram: p.telegram,
                },
            )
        })
        .collect();
    state.db.set_preferences(user.id, &prefs).await?;
    Ok(Json(to_api(state.db.preferences(user.id).await?)))
}
