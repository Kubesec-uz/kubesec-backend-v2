//! The learners' CTF routes (step 20 contract, 3.4 to 3.8): events, joining, teams, challenges,
//! hints, instances, flags, the scoreboard and its stream.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::convert::Infallible;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse as _, Response};
use futures::Stream;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath};
use platform::i18n::{Locale, RequestLocale};
use platform::outbox::Actor;
use platform::time_fmt::rfc3339;
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::PgConnection;
use tokio::sync::broadcast;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::{self, ChallengeRow, EventRow, NewSubmission};
use super::state::{
    BoardData, CtfState, DetailContext, Scene, challenge_not_found, event_title, hint_available_at,
    hint_body, is_teams, nodes, parsed, rate_limited, state_of,
};
use super::stream::Nudge;
use crate::app::{
    ChallengeDetail, CreateTeam, CtfSolved, EventCard, EventDetail, HintBody, InstanceStarted,
    JoinEvent, JoinTeam, ScoreRow, Scoreboard, StreamEvent, StreamEventKind, SubmitFlag,
    SubmitResult,
};
use crate::domain::{EventAccess, EventState, FlagKind, IncidentKind, Scoring, value};
use crate::flags::{self, MAX_FLAG_CHARS};
use crate::texts;

const PROBLEM: &str = "application/problem+json";
/// Keep-alive comment interval of the event stream.
const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// Longest team name, in characters.
const TEAM_NAME_MAX: usize = 40;
/// Characters of a team's join code.
const TEAM_CODE_LEN: usize = 8;

/// The learners' routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<CtfState> {
    OpenApiRouter::new()
        .routes(routes!(ctf_events))
        .routes(routes!(ctf_event))
        .routes(routes!(join_ctf_event))
        .routes(routes!(create_ctf_team))
        .routes(routes!(join_ctf_team))
        .routes(routes!(ctf_challenge))
        .routes(routes!(unlock_ctf_hint))
        .routes(routes!(ctf_attachment))
        .routes(routes!(start_ctf_instance))
        .routes(routes!(submit_ctf_flag))
        .routes(routes!(ctf_scoreboard))
        .routes(routes!(ctf_event_stream))
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl CtfState {
    async fn event_detail(
        &self,
        conn: &mut PgConnection,
        scene: &Scene,
        locale: Locale,
    ) -> ApiResult<EventDetail> {
        let event = &scene.event;
        let participants = db::participants(conn, event.id).await?.len();
        // Before the start: the title, the times and the rules only.
        let challenges = if scene.me.is_some() && scene.state.has_started() {
            Some(self.challenge_cards(conn, scene, locale).await?)
        } else {
            None
        };
        Ok(EventDetail {
            slug: event.slug.clone(),
            title: event_title(event, locale),
            description: event.description.as_ref().map(nodes).transpose()?,
            state: scene.state,
            starts_at: rfc3339(event.starts_at),
            ends_at: rfc3339(event.ends_at),
            freeze_at: event.freeze_at.map(rfc3339),
            mode: parsed(&event.mode)?,
            max_team_size: event.max_team_size,
            access: parsed(&event.access)?,
            participants: count(participants),
            writeups_open: event.writeups_open,
            me: self.me_view(conn, scene).await?,
            challenges,
        })
    }

    /// The event again, after a change the caller made.
    async fn fresh_detail(&self, slug: &str, user: Uuid, locale: Locale) -> ApiResult<EventDetail> {
        let mut conn = self.pool.acquire().await?;
        let scene = Scene::load(&mut conn, slug, user).await?;
        self.event_detail(&mut conn, &scene, locale).await
    }

    /// A challenge a participant may read: the event has started and it is in it and not hidden.
    async fn visible_challenge(
        &self,
        conn: &mut PgConnection,
        scene: &Scene,
        challenge: Uuid,
    ) -> ApiResult<ChallengeRow> {
        scene.participant()?;
        if !scene.state.has_started() {
            return Err(challenge_not_found());
        }
        let listed = db::event_challenges(conn, scene.event.id)
            .await?
            .into_iter()
            .any(|c| c.id == challenge && !c.hidden);
        if !listed {
            return Err(challenge_not_found());
        }
        db::challenge(conn, challenge)
            .await?
            .ok_or_else(challenge_not_found)
    }

    /// Who may read an event's scoreboard and stream: its participants, and for an `everyone`
    /// event any signed-in user.
    fn may_watch(scene: &Scene) -> ApiResult<()> {
        if scene.event.access == EventAccess::Everyone.as_str() {
            return Ok(());
        }
        scene.participant().map(|_| ())
    }
}

/// The published events, newest first.
#[utoipa::path(
    get, path = "/api/v1/ctf/events", tag = "ctf",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Events", body = Vec<EventCard>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn ctf_events(
    State(state): State<CtfState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<Json<Vec<EventCard>>> {
    let mut conn = state.pool.acquire().await?;
    let events = db::events(&mut conn, true).await?;
    let counts: HashMap<Uuid, i64> = db::participant_counts(&mut conn)
        .await?
        .into_iter()
        .collect();
    let joined: HashSet<Uuid> = db::joined_events(&mut conn, user.id)
        .await?
        .into_iter()
        .collect();
    let cards = events
        .iter()
        .map(|event| {
            Ok(EventCard {
                slug: event.slug.clone(),
                title: event_title(event, locale),
                state: state_of(event),
                starts_at: rfc3339(event.starts_at),
                ends_at: rfc3339(event.ends_at),
                freeze_at: event.freeze_at.map(rfc3339),
                mode: parsed(&event.mode)?,
                access: parsed(&event.access)?,
                joined: joined.contains(&event.id),
                participants: u32::try_from(counts.get(&event.id).copied().unwrap_or(0))
                    .unwrap_or(0),
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    Ok(Json(cards))
}

/// One event. Its challenges are listed only for a participant once it has started.
#[utoipa::path(
    get, path = "/api/v1/ctf/events/{slug}", tag = "ctf",
    security(("bearer" = [])),
    params(("slug" = String, Path, description = "Event slug")),
    responses(
        (status = 200, description = "Event", body = EventDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published event", body = Problem, content_type = PROBLEM),
    )
)]
async fn ctf_event(
    State(state): State<CtfState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Json<EventDetail>> {
    Ok(Json(state.fresh_detail(&slug, user.id, locale).await?))
}

/// Joins an event: `everyone` needs a confirmed e-mail address, `class` membership of the
/// event's class, `invite` the code. Joining again changes nothing.
#[utoipa::path(
    post, path = "/api/v1/ctf/events/{slug}/join", tag = "ctf",
    security(("bearer" = [])),
    params(("slug" = String, Path, description = "Event slug")),
    request_body = JoinEvent,
    responses(
        (status = 200, description = "Joined", body = EventDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "The e-mail is not confirmed (`email-unverified`), the caller is not in the class (`ctf-not-in-class`), or the invite code is wrong (`ctf-invite-wrong`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published event", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The event has ended (`ctf-finished`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "An invite event without a code", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many wrong codes (`rate-limited`, with `Retry-After`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "An invite event while the flag key is not configured (`ctf-off`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn join_ctf_event(
    State(state): State<CtfState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<JoinEvent>,
) -> ApiResult<Response> {
    let mut conn = state.pool.acquire().await?;
    let scene = Scene::load(&mut conn, &slug, user.id).await?;
    if scene.me.is_none() {
        if scene.state == EventState::Finished {
            return Err(ApiError::Conflict(texts::event_finished()).with_code("ctf-finished"));
        }
        match parsed::<EventAccess>(&scene.event.access)? {
            EventAccess::Everyone => {
                if !state.ports.email.confirmed(&user).await? {
                    return Err(ApiError::EmailUnverified);
                }
            }
            EventAccess::Class => {
                let member = match scene.event.class_id {
                    Some(class) => state.ports.classroom.role(class, user.id).await?.is_some(),
                    None => false,
                };
                if !member {
                    return Err(ApiError::Forbidden.with_code("ctf-not-in-class"));
                }
            }
            EventAccess::Invite => {
                let key = state.key()?;
                if let Some(wait) = state.limits.wrong_codes_wait(user.id).await? {
                    return Ok(rate_limited(wait));
                }
                let code = body.invite_code.as_deref().unwrap_or_default();
                if code.trim().is_empty() || code.chars().count() > 64 {
                    return Err(ApiError::field(
                        "inviteCode",
                        "length",
                        platform::texts::length_between(1, 64),
                    ));
                }
                let typed = key.invite_hash(scene.event.id, code);
                let right = scene
                    .event
                    .invite_code_hash
                    .as_deref()
                    .is_some_and(|stored| flags::same_hash(stored, &typed));
                if !right {
                    state.limits.wrong_code(user.id).await?;
                    return Err(ApiError::Forbidden.with_code("ctf-invite-wrong"));
                }
            }
        }
        db::join(&mut conn, scene.event.id, user.id).await?;
        state
            .nudges
            .publish(scene.event.id, StreamEventKind::Scoreboard)
            .await;
    }
    drop(conn);
    let detail = state.fresh_detail(&slug, user.id, locale).await?;
    Ok(Json(detail).into_response())
}

/// 409 unless the caller, a participant without a team, may get one in this event now.
fn may_take_a_team(scene: &Scene) -> ApiResult<()> {
    let me = scene.participant()?;
    if !is_teams(&scene.event) {
        return Err(ApiError::Conflict(texts::solo_event()).with_code("ctf-solo-event"));
    }
    if scene.state == EventState::Finished {
        return Err(ApiError::Conflict(texts::event_finished()).with_code("ctf-finished"));
    }
    if me.team_id.is_some() {
        return Err(ApiError::Conflict(texts::already_in_team()).with_code("ctf-in-team"));
    }
    Ok(())
}

/// Creates a team in a team event; the caller is its first member. The answer has the team's
/// join code.
#[utoipa::path(
    post, path = "/api/v1/ctf/events/{slug}/teams", tag = "ctf",
    security(("bearer" = [])),
    params(("slug" = String, Path, description = "Event slug")),
    request_body = CreateTeam,
    responses(
        (status = 200, description = "Created", body = EventDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a participant (`ctf-not-joined`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published event", body = Problem, content_type = PROBLEM),
        (status = 409, description = "`ctf-solo-event`, `ctf-finished`, `ctf-in-team` or `ctf-team-name-taken`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid name", body = Problem, content_type = PROBLEM),
    )
)]
async fn create_ctf_team(
    State(state): State<CtfState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<CreateTeam>,
) -> ApiResult<Json<EventDetail>> {
    let name = platform::input::text("name", &body.name, TEAM_NAME_MAX)?;
    let mut tx = state.pool.begin().await?;
    let scene = Scene::load(&mut tx, &slug, user.id).await?;
    may_take_a_team(&scene)?;
    let team = Uuid::now_v7();
    let code = flags::random_code(TEAM_CODE_LEN);
    match db::insert_team(&mut tx, scene.event.id, team, &name, &code, user.id).await {
        Ok(()) => {}
        Err(error) if platform::input::violated_unique(&error).is_some() => {
            return Err(
                ApiError::Conflict(texts::team_name_taken()).with_code("ctf-team-name-taken")
            );
        }
        Err(error) => return Err(error.into()),
    }
    if !db::set_team(&mut tx, scene.event.id, user.id, team).await? {
        return Err(ApiError::Conflict(texts::already_in_team()).with_code("ctf-in-team"));
    }
    tx.commit().await?;
    state
        .nudges
        .publish(scene.event.id, StreamEventKind::Scoreboard)
        .await;
    Ok(Json(state.fresh_detail(&slug, user.id, locale).await?))
}

/// Joins a team by its code, while it has room and has not solved anything.
#[utoipa::path(
    post, path = "/api/v1/ctf/events/{slug}/teams/join", tag = "ctf",
    security(("bearer" = [])),
    params(("slug" = String, Path, description = "Event slug")),
    request_body = JoinTeam,
    responses(
        (status = 200, description = "Joined", body = EventDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a participant (`ctf-not-joined`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published event, or no team with this code", body = Problem, content_type = PROBLEM),
        (status = 409, description = "`ctf-solo-event`, `ctf-finished`, `ctf-in-team`, `ctf-team-full` or `ctf-team-locked`", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many wrong codes (`rate-limited`, with `Retry-After`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn join_ctf_team(
    State(state): State<CtfState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<JoinTeam>,
) -> ApiResult<Response> {
    let mut tx = state.pool.begin().await?;
    let scene = Scene::load(&mut tx, &slug, user.id).await?;
    may_take_a_team(&scene)?;
    if let Some(wait) = state.limits.wrong_codes_wait(user.id).await? {
        return Ok(rate_limited(wait));
    }
    let code = flags::normalise_code(&body.code);
    let Some(team) = db::team_by_code(&mut tx, scene.event.id, &code).await? else {
        state.limits.wrong_code(user.id).await?;
        return Err(ApiError::not_found(texts::team_not_found()));
    };
    let members = db::team_members(&mut tx, team.id).await?.len();
    let max = usize::try_from(scene.event.max_team_size.unwrap_or(0)).unwrap_or(0);
    if members >= max {
        return Err(ApiError::Conflict(texts::team_full()).with_code("ctf-team-full"));
    }
    if db::has_solves(&mut tx, scene.event.id, team.id).await? {
        return Err(ApiError::Conflict(texts::team_locked()).with_code("ctf-team-locked"));
    }
    if !db::set_team(&mut tx, scene.event.id, user.id, team.id).await? {
        return Err(ApiError::Conflict(texts::already_in_team()).with_code("ctf-in-team"));
    }
    tx.commit().await?;
    let detail = state.fresh_detail(&slug, user.id, locale).await?;
    Ok(Json(detail).into_response())
}

/// A challenge of an event, for a participant once the event has started.
#[utoipa::path(
    get, path = "/api/v1/ctf/events/{slug}/challenges/{id}", tag = "ctf",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Event slug"),
        ("id" = Uuid, Path, description = "Challenge id"),
    ),
    responses(
        (status = 200, description = "Challenge", body = ChallengeDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a participant (`ctf-not-joined`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event, or no such visible challenge (also before the start)", body = Problem, content_type = PROBLEM),
    )
)]
async fn ctf_challenge(
    State(state): State<CtfState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath((slug, id)): ApiPath<(String, Uuid)>,
) -> ApiResult<Json<ChallengeDetail>> {
    let mut conn = state.pool.acquire().await?;
    let scene = Scene::load(&mut conn, &slug, user.id).await?;
    let challenge = state.visible_challenge(&mut conn, &scene, id).await?;
    let context = DetailContext {
        scene: Some(&scene),
        user: Some(user.id),
    };
    Ok(Json(
        state
            .challenge_detail(&mut conn, &challenge, context, locale)
            .await?,
    ))
}

/// Unlocks a hint for the caller (their team): its cost comes off the event score. Unlocking it
/// again returns the text and costs nothing.
#[utoipa::path(
    post, path = "/api/v1/ctf/events/{slug}/challenges/{id}/hints/{hintId}/unlock", tag = "ctf",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Event slug"),
        ("id" = Uuid, Path, description = "Challenge id"),
        ("hintId" = Uuid, Path, description = "Hint id"),
    ),
    responses(
        (status = 200, description = "The hint", body = HintBody),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a participant (`ctf-not-joined`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event, visible challenge or hint", body = Problem, content_type = PROBLEM),
        (status = 409, description = "`ctf-not-running`, `ctf-disqualified`, `ctf-team-required` or `ctf-hint-not-yet`", body = Problem, content_type = PROBLEM),
    )
)]
async fn unlock_ctf_hint(
    State(state): State<CtfState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath((slug, id, hint_id)): ApiPath<(String, Uuid, Uuid)>,
) -> ApiResult<Json<HintBody>> {
    let mut conn = state.pool.acquire().await?;
    let scene = Scene::load(&mut conn, &slug, user.id).await?;
    let challenge = state.visible_challenge(&mut conn, &scene, id).await?;
    let mut hints = db::hints(&mut conn, challenge.id).await?;
    hints.extend(db::event_hints(&mut conn, scene.event.id, challenge.id).await?);
    let hint = hints
        .into_iter()
        .find(|hint| hint.id == hint_id)
        .ok_or_else(|| ApiError::not_found(texts::hint_not_found()))?;
    let body = HintBody {
        id: hint.id,
        cost: hint.cost,
        body: hint_body(&hint, locale),
    };
    let scorer = scene.required_scorer()?;
    let had = db::unlocks(&mut conn, scene.event.id)
        .await?
        .iter()
        .any(|unlock| unlock.hint_id == hint.id && unlock.scorer_id == scorer);
    if had {
        return Ok(Json(body));
    }
    scene.must_be_open()?;
    if hint_available_at(&hint, &scene.event).is_some_and(|at| at > time::OffsetDateTime::now_utc())
    {
        return Err(ApiError::Conflict(texts::hint_not_available()).with_code("ctf-hint-not-yet"));
    }
    let new = db::insert_unlock(
        &mut conn,
        scene.event.id,
        hint.id,
        scorer,
        user.id,
        hint.cost,
    )
    .await?;
    if new && hint.cost > 0 {
        state
            .nudges
            .publish(scene.event.id, StreamEventKind::Scoreboard)
            .await;
    }
    Ok(Json(body))
}

/// A file of a challenge, for a participant once the event has started.
#[utoipa::path(
    get, path = "/api/v1/ctf/events/{slug}/challenges/{id}/attachments/{attId}", tag = "ctf",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Event slug"),
        ("id" = Uuid, Path, description = "Challenge id"),
        ("attId" = Uuid, Path, description = "Attachment id"),
    ),
    responses(
        (status = 200, description = "The file, as a download", body = Vec<u8>, content_type = "application/octet-stream"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a participant (`ctf-not-joined`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event, visible challenge or file", body = Problem, content_type = PROBLEM),
        (status = 503, description = "Object storage is not configured (`storage-off`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn ctf_attachment(
    State(state): State<CtfState>,
    user: AuthUser,
    ApiPath((slug, id, attachment)): ApiPath<(String, Uuid, Uuid)>,
) -> ApiResult<Response> {
    let mut conn = state.pool.acquire().await?;
    let scene = Scene::load(&mut conn, &slug, user.id).await?;
    let challenge = state.visible_challenge(&mut conn, &scene, id).await?;
    let row = db::attachments(&mut conn, challenge.id)
        .await?
        .into_iter()
        .find(|row| row.id == attachment)
        .ok_or_else(|| ApiError::not_found(texts::attachment_not_found()))?;
    drop(conn);
    let object = state
        .objects()?
        .get(&row.object_key)
        .await
        .map_err(anyhow::Error::from)?
        .ok_or_else(|| ApiError::not_found(texts::attachment_not_found()))?;
    Ok(download(&row.name, object.bytes))
}

/// A file as a download: never rendered by the browser, whatever it is.
pub(crate) fn download(name: &str, bytes: axum::body::Bytes) -> Response {
    // The stored name has no quotes, control characters or path separators (`attachment_name`);
    // the ASCII fallback replaces what a quoted-string cannot carry.
    let ascii: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && c != '"' && c != '\\' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{ascii}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

/// Starts the caller's lab session of an instance challenge. It is a lab session like any other
/// (purpose `ctf`): the same queue, isolation and limits; follow it with the lab session routes.
#[utoipa::path(
    post, path = "/api/v1/ctf/events/{slug}/challenges/{id}/instance", tag = "ctf",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Event slug"),
        ("id" = Uuid, Path, description = "Challenge id"),
    ),
    responses(
        (status = 201, description = "Session queued", body = InstanceStarted),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the lab template", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a participant (`ctf-not-joined`), or the e-mail is not confirmed (`email-unverified`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event or visible challenge, or its lab template is not published (`lab-template-unpublished`)", body = Problem, content_type = PROBLEM),
        (status = 409, description = "`ctf-not-running`, `ctf-disqualified`, or the caller already has a live lab session (`lab-active-exists`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The challenge has no lab environment", body = Problem, content_type = PROBLEM),
        (status = 429, description = "The caller's lab minutes for today are used up (`lab-daily-limit`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "`ctf-off`, `ctf-instances-off`, new lab sessions are paused (`lab-paused`) or the queue is full (`lab-queue-full`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn start_ctf_instance(
    State(state): State<CtfState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath((slug, id)): ApiPath<(String, Uuid)>,
) -> ApiResult<(axum::http::StatusCode, Json<InstanceStarted>)> {
    let mut conn = state.pool.acquire().await?;
    let scene = Scene::load(&mut conn, &slug, user.id).await?;
    let challenge = state.visible_challenge(&mut conn, &scene, id).await?;
    scene.must_be_open()?;
    let Some(template) = challenge.template_id.as_deref() else {
        return Err(ApiError::Unprocessable(texts::not_an_instance()));
    };
    let labs = state.ports.labs.as_ref().ok_or_else(|| {
        ApiError::Unavailable(texts::instances_off()).with_code("ctf-instances-off")
    })?;
    let mut seeds = BTreeMap::new();
    if challenge.flag_kind == FlagKind::Dynamic.as_str() {
        let key = state.key()?;
        let flag = key.dynamic_flag(challenge.id, user.id);
        let stored = flags::normalise(
            flag.expose_secret(),
            challenge.flag_case_sensitive,
            challenge.flag_trim,
        );
        // Recorded before the session exists: a flag is never in an environment unrecorded.
        db::record_dynamic_flag(
            &mut conn,
            challenge.id,
            user.id,
            &key.value_hash(challenge.id, &stored),
        )
        .await?;
        seeds.insert("flag".to_owned(), flag.expose_secret().to_owned());
    }
    let session = labs.start(&user, template, seeds, locale).await?;
    db::insert_instance(&mut conn, session.id, scene.event.id, challenge.id, user.id).await?;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(InstanceStarted {
            session_id: session.id,
        }),
    ))
}

/// Whether the typed flag is the challenge's, for this user (their team mates' dynamic flags
/// count in a team event).
async fn is_right(
    state: &CtfState,
    conn: &mut PgConnection,
    scene: &Scene,
    challenge: &ChallengeRow,
    user: Uuid,
    typed: &str,
    typed_hash: &str,
) -> ApiResult<bool> {
    let key = state.key()?;
    let (case, trim) = (challenge.flag_case_sensitive, challenge.flag_trim);
    Ok(match parsed::<FlagKind>(&challenge.flag_kind)? {
        FlagKind::Static => challenge
            .flag_hash
            .as_deref()
            .is_some_and(|stored| flags::same_hash(stored, typed_hash)),
        FlagKind::Dynamic => {
            let mut owners = vec![user];
            if let Some(team) = &scene.team {
                owners = db::team_members(conn, team.id).await?;
            }
            let mut right = false;
            for owner in owners {
                let flag = key.dynamic_flag(challenge.id, owner);
                let expected = key.value_hash(
                    challenge.id,
                    &flags::normalise(flag.expose_secret(), case, trim),
                );
                // No early exit: every candidate is compared.
                right |= flags::same_hash(&expected, typed_hash);
            }
            right
        }
        FlagKind::Regex => {
            let (Some(sealed), Some(sealer)) = (&challenge.flag_regex_sealed, &state.ports.sealer)
            else {
                return Err(ApiError::Unavailable(texts::ctf_off()).with_code("ctf-off"));
            };
            let sealed = platform::sealer::Sealed(
                String::from_utf8(sealed.clone()).map_err(anyhow::Error::from)?,
            );
            let pattern = sealer.open(&sealed, &regex_context(challenge.id)).await?;
            let regex = flags::compile_regex(pattern.expose_secret(), case)
                .map_err(|reason| anyhow::anyhow!("stored flag pattern: {reason}"))?;
            regex.is_match(if trim { typed.trim() } else { typed })
        }
    })
}

/// The sealing context of a challenge's flag pattern.
pub(crate) fn regex_context(challenge: Uuid) -> String {
    format!("ctf-flag-regex:{challenge}")
}

/// Checks a flag. A wrong one is answered `{"correct": false}` whatever it was; a right one
/// scores once per participant (per team in a team event).
#[utoipa::path(
    post, path = "/api/v1/ctf/events/{slug}/challenges/{id}/submit", tag = "ctf",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Event slug"),
        ("id" = Uuid, Path, description = "Challenge id"),
    ),
    request_body = SubmitFlag,
    responses(
        (status = 200, description = "Checked", body = SubmitResult),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a participant (`ctf-not-joined`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such event or challenge in it", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Before the start or after the end (`ctf-not-running`), `ctf-challenge-hidden`, `ctf-disqualified`, `ctf-team-required` or `ctf-already-solved`", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The flag is empty or longer than 512 characters", body = Problem, content_type = PROBLEM),
        (status = 429, description = "More than 10 tries a minute, or 5 a minute for one challenge (`rate-limited`, with `Retry-After`); the try was not checked", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The flag key is not configured (`ctf-off`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn submit_ctf_flag(
    State(state): State<CtfState>,
    user: AuthUser,
    ApiPath((slug, id)): ApiPath<(String, Uuid)>,
    ApiJson(body): ApiJson<SubmitFlag>,
) -> ApiResult<Response> {
    let key = state.key()?;
    let typed = SecretString::from(body.flag);
    let mut conn = state.pool.acquire().await?;
    let scene = Scene::load(&mut conn, &slug, user.id).await?;
    scene.participant()?;
    if !scene.state.is_open() {
        return Err(ApiError::Conflict(texts::event_not_running()).with_code("ctf-not-running"));
    }
    let listed = db::event_challenges(&mut conn, scene.event.id)
        .await?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(challenge_not_found)?;
    if listed.hidden {
        return Err(ApiError::Conflict(texts::challenge_hidden()).with_code("ctf-challenge-hidden"));
    }
    scene.must_be_open()?;
    let scorer = scene.required_scorer()?;
    let solved = || ApiError::Conflict(texts::already_solved()).with_code("ctf-already-solved");
    if db::is_solved(&mut conn, scene.event.id, id, scorer).await? {
        return Err(solved());
    }
    let length = typed.expose_secret().chars().count();
    if length == 0 || length > MAX_FLAG_CHARS {
        return Err(ApiError::field(
            "flag",
            "length",
            platform::texts::length_between(1, MAX_FLAG_CHARS),
        ));
    }
    // Over the limit the try is not evaluated and counts nowhere.
    if let Some(wait_ms) = state.limits.submission(user.id, id).await? {
        return Ok(rate_limited(wait_ms.div_ceil(1000)));
    }
    let challenge = db::challenge(&mut conn, id)
        .await?
        .ok_or_else(challenge_not_found)?;
    let normalised = flags::normalise(
        typed.expose_secret(),
        challenge.flag_case_sensitive,
        challenge.flag_trim,
    );
    let typed_hash = key.value_hash(challenge.id, &normalised);
    let correct = is_right(
        &state,
        &mut conn,
        &scene,
        &challenge,
        user.id,
        typed.expose_secret(),
        &typed_hash,
    )
    .await?;
    drop(conn);

    let event = scene.event.id;
    let submission = NewSubmission {
        event,
        challenge: id,
        user: user.id,
        team: scene.team.as_ref().map(|team| team.id),
        correct,
        hash: &typed_hash,
        length: i32::try_from(length).unwrap_or(i32::MAX),
    };
    let mut tx = state.pool.begin().await?;
    if !correct {
        db::insert_submission(&mut tx, &submission).await?;
        // Another participant's dynamic flag: answered like any wrong flag, and recorded.
        if challenge.flag_kind == FlagKind::Dynamic.as_str() {
            for owner in db::dynamic_flag_owners(&mut tx, id, &typed_hash).await? {
                if owner != user.id {
                    db::insert_incident(
                        &mut tx,
                        event,
                        IncidentKind::SharedFlag.as_str(),
                        user.id,
                        Some(owner),
                        Some(id),
                        &serde_json::json!({}),
                    )
                    .await?;
                }
            }
        }
        tx.commit().await?;
        if state.limits.wrong_flag(event, user.id).await? {
            let mut conn = state.pool.acquire().await?;
            db::insert_incident(
                &mut conn,
                event,
                IncidentKind::WrongBurst.as_str(),
                user.id,
                None,
                None,
                &serde_json::json!({
                    "wrong": super::limits::WRONG_BURST,
                    "windowSeconds": super::limits::WRONG_BURST_WINDOW_SECS,
                }),
            )
            .await?;
        }
        return Ok(Json(SubmitResult {
            correct: false,
            points_awarded: None,
            first_blood: None,
        })
        .into_response());
    }

    // One solve of a challenge at a time: the count of earlier solves decides the value and the
    // first blood.
    db::lock_challenge(&mut tx, event, id).await?;
    let (all, counted) = db::solve_counts(&mut tx, event, id).await?;
    let points = value(
        parsed::<Scoring>(&challenge.scoring)?,
        challenge.points,
        challenge.min_points,
        challenge.decay,
        counted,
    );
    let first_blood = all == 0;
    if !db::insert_solve(&mut tx, event, id, scorer, user.id, first_blood, points).await? {
        return Err(solved());
    }
    db::insert_submission(&mut tx, &submission).await?;
    platform::outbox::enqueue(
        &mut tx,
        crate::SCHEMA,
        Actor::User { id: user.id },
        &CtfSolved {
            event_id: event,
            challenge_id: id,
            user_id: user.id,
            points: u32::try_from(points).unwrap_or(0),
        },
    )
    .await?;
    tx.commit().await?;
    state
        .nudges
        .publish(event, StreamEventKind::Scoreboard)
        .await;
    Ok(Json(SubmitResult {
        correct: true,
        points_awarded: Some(points),
        first_blood: Some(first_blood),
    })
    .into_response())
}

/// The scoreboard. From the freeze, and after the end until the final board is revealed,
/// learners get it as it was at the freeze.
#[utoipa::path(
    get, path = "/api/v1/ctf/events/{slug}/scoreboard", tag = "ctf",
    security(("bearer" = [])),
    params(("slug" = String, Path, description = "Event slug")),
    responses(
        (status = 200, description = "Scoreboard", body = Scoreboard),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "A `class` or `invite` event, and the caller is not a participant (`ctf-not-joined`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published event", body = Problem, content_type = PROBLEM),
    )
)]
async fn ctf_scoreboard(
    State(state): State<CtfState>,
    user: AuthUser,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Json<Scoreboard>> {
    let mut conn = state.pool.acquire().await?;
    let scene = Scene::load(&mut conn, &slug, user.id).await?;
    CtfState::may_watch(&scene)?;
    let cutoff = scene.board_cutoff();
    let data = BoardData::load(&mut conn, &scene.event).await?;
    drop(conn);
    // Before the start there is nothing to rank.
    let rows: Vec<_> = if scene.state.has_started() {
        data.input(cutoff)
            .rows()
            .into_iter()
            .filter(|row| !row.disqualified)
            .collect()
    } else {
        Vec::new()
    };
    let users: Vec<Uuid> = rows
        .iter()
        .filter(|row| row.team_name.is_none())
        .map(|row| row.id)
        .collect();
    let names = state.names(&users).await?;
    let mine = scene.scorer();
    let rows = rows
        .into_iter()
        .zip(1..)
        .map(|(row, rank)| {
            let is_me = Some(row.id) == mine;
            let name = match row.team_name {
                Some(team) => Some(team),
                // A private profile is not named to others (as on the KUBE leaderboard).
                None => names
                    .get(&row.id)
                    .filter(|(_, public)| *public || is_me)
                    .map(|(name, _)| name.clone()),
            };
            ScoreRow {
                rank,
                name,
                kind: row.kind,
                points: row.points,
                solves: row.solves,
                last_solve_at: row.last_solve.map(rfc3339),
                first_bloods: row.first_bloods,
                is_me,
            }
        })
        .collect();
    Ok(Json(Scoreboard {
        frozen: cutoff.is_some(),
        frozen_at: cutoff.map(rfc3339),
        rows,
    }))
}

/// The event's nudges (Server-Sent Events): `event: scoreboard` or `event: event` with
/// `data: {"kind": …}`, never the data itself; the client reads the scoreboard or the event
/// again. The first message is `event` (read everything). A comment line every 15 s keeps the
/// connection open. Browsers reach it through the web app's server, which holds the token.
#[utoipa::path(
    get, path = "/api/v1/ctf/events/{slug}/stream", tag = "ctf",
    security(("bearer" = [])),
    params(("slug" = String, Path, description = "Event slug")),
    responses(
        (status = 200, description = "Event stream: `event: <kind>`, `data: <StreamEvent>`", body = StreamEvent, content_type = "text/event-stream"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "A `class` or `invite` event, and the caller is not a participant (`ctf-not-joined`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published event", body = Problem, content_type = PROBLEM),
    )
)]
async fn ctf_event_stream(
    State(state): State<CtfState>,
    user: AuthUser,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    let mut conn = state.pool.acquire().await?;
    let scene = Scene::load(&mut conn, &slug, user.id).await?;
    CtfState::may_watch(&scene)?;
    drop(conn);
    let nudges = state.nudges.subscribe().await?;
    let stream = futures::stream::unfold(
        EventStream {
            event: scene.event,
            nudges,
            first: true,
        },
        EventStream::next,
    );
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(KEEP_ALIVE).text("keep-alive")))
}

/// One client's stream: a first `event` message, then one message per nudge of its event.
struct EventStream {
    event: EventRow,
    nudges: broadcast::Receiver<Nudge>,
    first: bool,
}

impl EventStream {
    async fn next(mut self) -> Option<(Result<Event, Infallible>, Self)> {
        let kind = if self.first {
            self.first = false;
            StreamEventKind::Event
        } else {
            loop {
                match self.nudges.recv().await {
                    Ok(nudge) if nudge.event_id == self.event.id => break nudge.kind,
                    Ok(_) => {}
                    // Missed nudges: reading everything again says it all.
                    Err(broadcast::error::RecvError::Lagged(_)) => break StreamEventKind::Event,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        };
        let message = Event::default()
            .event(kind.as_str())
            .json_data(StreamEvent { kind })
            .unwrap_or_else(|_| Event::default().comment("unencodable event"));
        Some((Ok(message), self))
    }
}
