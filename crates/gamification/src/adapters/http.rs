//! Leaderboard, profile statistics and achievements.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use platform::auth::{AuthUser, MaybeUser};
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::ApiQuery;
use platform::pagination::{PageQuery, encode_cursor};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use accounts::app::AccountsQueries;
use learning::app::LearningQueries;

use super::db::PgGamification;
use super::leaderboard::Leaderboard;
use crate::app::GamificationQueries;
use crate::domain::Period;

/// State of the gamification routes.
#[derive(Clone)]
pub struct GamificationState {
    pub(crate) db: PgGamification,
    pub(crate) leaderboard: Leaderboard,
    pub(crate) accounts: Arc<dyn AccountsQueries>,
    pub(crate) learning: Arc<dyn LearningQueries>,
}

impl std::fmt::Debug for GamificationState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GamificationState").finish_non_exhaustive()
    }
}

impl GamificationState {
    /// State over storage, the leaderboard and the modules it reads.
    pub fn new(
        db: PgGamification,
        leaderboard: Leaderboard,
        accounts: Arc<dyn AccountsQueries>,
        learning: Arc<dyn LearningQueries>,
    ) -> Self {
        Self {
            db,
            leaderboard,
            accounts,
            learning,
        }
    }
}

/// The gamification routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<GamificationState> {
    OpenApiRouter::new()
        .routes(routes!(leaderboard))
        .routes(routes!(my_stats))
        .routes(routes!(my_achievements))
}

const PROBLEM: &str = "application/problem+json";

/// Query of `GET /leaderboard`.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LeaderboardQuery {
    /// Period (default `all`).
    #[param(inline, value_type = Option<Period>)]
    pub period: Option<Period>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// A row of the board.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeaderboardRow {
    /// Rank, from 1.
    pub rank: u64,
    /// User id.
    pub user_id: Uuid,
    /// Display name; `null` when the profile is private (the caller always sees their own).
    pub display_name: Option<String>,
    /// KUBE points in the period.
    pub kube: i64,
    /// The row is the caller.
    pub is_me: bool,
}

/// The caller's place.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LeaderboardMe {
    /// Rank, `null` without points in the period.
    pub rank: Option<u64>,
    /// KUBE points in the period.
    pub kube: i64,
}

/// A page of the leaderboard.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeaderboardPage {
    /// Rows.
    pub items: Vec<LeaderboardRow>,
    /// Cursor of the next page.
    pub next_cursor: Option<String>,
    /// The caller's place; `null` for anonymous callers.
    pub me: Option<LeaderboardMe>,
}

fn bad_cursor() -> ApiError {
    ApiError::field("cursor", "invalid", "cursor is not valid for this list")
}

/// KUBE leaderboard for the current week, month or all time (public; signed-in callers also get
/// their own place).
#[utoipa::path(
    get, path = "/api/v1/leaderboard", tag = "gamification",
    params(LeaderboardQuery),
    responses(
        (status = 200, description = "A page of the board", body = LeaderboardPage),
        (status = 400, description = "Unknown period", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid cursor or limit", body = Problem, content_type = PROBLEM),
    )
)]
async fn leaderboard(
    State(state): State<GamificationState>,
    MaybeUser(user): MaybeUser,
    ApiQuery(query): ApiQuery<LeaderboardQuery>,
) -> ApiResult<Json<LeaderboardPage>> {
    let period = query.period.unwrap_or(Period::All);
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit()?;
    let offset = match page.cursor_parts()? {
        None => 0,
        Some(parts) => match parts.as_slice() {
            [offset] => offset.parse::<u64>().map_err(|_| bad_cursor())?,
            _ => return Err(bad_cursor()),
        },
    };
    let (rows, count) = state.leaderboard.page(period, offset, limit).await?;
    let ids: Vec<Uuid> = rows.iter().map(|(id, _)| *id).collect();
    let names: HashMap<Uuid, (String, bool)> = state
        .accounts
        .profiles(&ids)
        .await?
        .into_iter()
        .map(|p| (p.id, (p.display_name, p.profile_public)))
        .collect();
    let me_id = user.as_ref().map(|u| u.id);
    let items: Vec<LeaderboardRow> = rows
        .into_iter()
        .zip(offset + 1..)
        .map(|((id, kube), rank)| {
            let is_me = me_id == Some(id);
            LeaderboardRow {
                rank,
                user_id: id,
                display_name: names
                    .get(&id)
                    .filter(|(_, public)| *public || is_me)
                    .map(|(name, _)| name.clone()),
                kube,
                is_me,
            }
        })
        .collect();
    let next = offset + items.len() as u64;
    let next_cursor =
        (!items.is_empty() && next < count).then(|| encode_cursor(&[&next.to_string()]));
    let me = match me_id {
        Some(id) => {
            let (rank, kube) = state.leaderboard.standing(period, id).await?;
            Some(LeaderboardMe { rank, kube })
        }
        None => None,
    };
    Ok(Json(LeaderboardPage {
        items,
        next_cursor,
        me,
    }))
}

/// Profile statistics.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyStats {
    /// Courses finished.
    pub courses: i64,
    /// Labs finished: lab lessons verified, plus catalogue labs passed (each lab once; D-193).
    pub labs: i64,
    /// KUBE points.
    pub kube: i64,
    /// CTF rank (Phase 3); always `null` now.
    pub ctf_rank: Option<i64>,
}

/// The caller's profile statistics.
#[utoipa::path(
    get, path = "/api/v1/me/stats", tag = "gamification",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Statistics", body = MyStats),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn my_stats(
    State(state): State<GamificationState>,
    user: AuthUser,
) -> ApiResult<Json<MyStats>> {
    let totals = state.learning.totals(user.id).await?;
    Ok(Json(MyStats {
        courses: totals.courses_completed,
        labs: totals.labs_completed + state.db.catalogue_lab_passes(user.id).await?,
        kube: state.db.total_points(user.id).await?,
        ctf_rank: None,
    }))
}

/// An achievement.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Achievement {
    /// Stable code (the frontend picks glyph and colour from it).
    pub code: String,
    /// Title.
    pub title: String,
    /// What earns it.
    pub description: String,
    /// When the caller earned it; `null` if not yet.
    pub earned_at: Option<String>,
}

/// Every achievement, with the caller's earn time.
#[utoipa::path(
    get, path = "/api/v1/me/achievements", tag = "gamification",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Achievements in display order", body = Vec<Achievement>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn my_achievements(
    State(state): State<GamificationState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<Achievement>>> {
    Ok(Json(
        state
            .db
            .achievements(user.id)
            .await?
            .into_iter()
            .map(|a| Achievement {
                code: a.code,
                title: a.title,
                description: a.description,
                earned_at: a.earned_at.map(rfc3339),
            })
            .collect(),
    ))
}
