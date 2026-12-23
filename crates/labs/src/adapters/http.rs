//! The learner's lab routes (step 13 contract). W1 built the sessions, limits and events; the
//! check routes (W2) and the terminal ticket (W3) answer 501 until their owners build them.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use catalog::app::{CatalogQueries, CourseOutline};
use catalog::domain::LessonKind;
use futures::Stream;
use learning::app::{ConfirmedEmail, Entitlements, LearningQueries};
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::i18n::{Locale, RequestLocale};
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tokio::sync::broadcast;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::checks::CheckRuns;
use super::db::{ExtendRefusal, NewSession, PgLabs, SessionRow, StartRefusal, TemplateRow};
use super::stream::{Notifier, SessionEvents};
use super::terminal_ticket::{TerminalTickets, TicketCaller};
use super::{translations, view};
use crate::app::LabsConfig;
use crate::check::{CheckRequest, CheckRun};
use crate::codes::LabProblemCode;
use crate::events::{LabEvent, LabEventKind, LabNudge};
use crate::keys::RedisKeys;
use crate::session::{
    EndReason, LabSession, SessionPurpose, SessionTask, StartSession, TerminalTicket,
};
use crate::template::{EnvironmentKind, LabTemplate};
use crate::texts;

const PROBLEM: &str = "application/problem+json";

/// Most sessions `GET /me/labs/sessions` returns.
const MY_SESSIONS: i64 = 50;
/// Keep-alive comment interval of the event stream (D-123).
const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// What the lab routes need from other modules (wired in core-api).
#[derive(Clone)]
pub struct LabsPorts {
    /// Courses, lessons and a lesson's lab template.
    pub catalog: Arc<dyn CatalogQueries>,
    /// Enrolments.
    pub learning: Arc<dyn LearningQueries>,
    /// The caller's plan.
    pub entitlements: Arc<dyn Entitlements>,
    /// Whether the caller's e-mail is confirmed (the token's claim can be stale).
    pub email: Arc<dyn ConfirmedEmail>,
}

impl std::fmt::Debug for LabsPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LabsPorts").finish_non_exhaustive()
    }
}

/// Redis for the lab routes: commands, the pub/sub client and the key prefix.
#[derive(Clone)]
pub struct LabsRedis {
    /// Commands (nudges, wake-ups).
    pub connection: redis::aio::ConnectionManager,
    /// Opens the pub/sub connection of the event streams.
    pub client: redis::Client,
    /// `KUBESEC_REDIS_PREFIX`.
    pub prefix: String,
}

impl LabsRedis {
    /// Over the shared connection, with a pub/sub client for `url` (`KUBESEC_REDIS_URL`).
    pub fn open(
        url: &secrecy::SecretString,
        connection: redis::aio::ConnectionManager,
        prefix: impl Into<String>,
    ) -> anyhow::Result<Self> {
        use secrecy::ExposeSecret as _;
        Ok(Self {
            connection,
            client: redis::Client::open(url.expose_secret())?,
            prefix: prefix.into(),
        })
    }
}

impl std::fmt::Debug for LabsRedis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LabsRedis")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

/// State of the lab routes.
#[derive(Debug, Clone)]
pub struct LabsState {
    /// Configuration.
    pub config: Arc<LabsConfig>,
    pub(crate) db: PgLabs,
    pub(crate) ports: LabsPorts,
    pub(crate) notifier: Notifier,
    pub(crate) events: SessionEvents,
    pub(crate) admin_role: String,
    /// Check runs (W2); `None` until wired (those routes then answer 503).
    pub checks: Option<CheckRuns>,
    /// Terminal tickets (W3); `None` answers 501.
    pub terminal: Option<TerminalTickets>,
}

impl LabsState {
    /// State over the configuration, storage, Redis and the other modules; `admin_role` is the
    /// realm role whose holders may read every session.
    pub fn new(
        config: LabsConfig,
        pool: PgPool,
        redis: LabsRedis,
        ports: LabsPorts,
        admin_role: impl Into<String>,
    ) -> Self {
        let keys = RedisKeys::new(redis.prefix);
        Self {
            db: PgLabs::new(pool, config.defaults.clone()),
            notifier: Notifier::new(redis.connection, keys.clone()),
            events: SessionEvents::new(redis.client, &keys),
            config: Arc::new(config),
            ports,
            admin_role: admin_role.into(),
            checks: None,
            terminal: None,
        }
    }

    /// Adds terminal tickets (the labs tables and Redis).
    pub fn with_terminal(mut self, tickets: TerminalTickets) -> Self {
        self.terminal = Some(tickets);
        self
    }

    /// Adds the check runs over the database and Redis (`KUBESEC_REDIS_PREFIX`).
    #[must_use]
    pub fn with_checks(
        mut self,
        pool: sqlx::PgPool,
        redis: redis::aio::ConnectionManager,
        redis_prefix: &str,
    ) -> Self {
        let per_minute = self.config.defaults.check_runs_per_minute;
        self.checks = Some(CheckRuns::new(pool, redis, redis_prefix, per_minute));
        self
    }

    fn checks(&self) -> ApiResult<&CheckRuns> {
        self.checks
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(texts::checks_not_configured()))
    }

    fn is_admin(&self, user: &AuthUser) -> bool {
        user.has_role(&self.admin_role)
    }

    /// A session of the caller; administrators may read any when `admin_reads` is set.
    async fn session_of(
        &self,
        user: &AuthUser,
        id: Uuid,
        admin_reads: bool,
    ) -> ApiResult<SessionRow> {
        self.db
            .session(id)
            .await?
            .filter(|row| row.user_id == user.id || (admin_reads && self.is_admin(user)))
            .ok_or_else(|| ApiError::not_found(texts::session_not_found()))
    }

    /// The browser's view of a session: its template's texts in a reader's language (D-213), the
    /// checker's messages in `locale` (D-206).
    pub(crate) async fn view(&self, row: &SessionRow, locale: Locale) -> ApiResult<LabSession> {
        let template = self
            .db
            .template(&row.template_id, row.template_version)
            .await?
            .ok_or_else(|| anyhow::anyhow!("session {} without its template", row.id))?;
        self.view_with(row, &template.spec, locale).await
    }

    /// [`Self::view`] with the session's template version (`spec`, in Uzbek) at hand.
    async fn view_with(
        &self,
        row: &SessionRow,
        spec: &LabTemplate,
        locale: Locale,
    ) -> ApiResult<LabSession> {
        let (spec, text) = translations::localize(self.db.pool(), spec, locale).await?;
        let last = self.db.last_check_run(row.id).await?;
        let position = if row.state == "queued" {
            Some(self.db.queue_position(row).await?)
        } else {
            None
        };
        Ok(view::session(row, &spec, text, last, position, locale)?)
    }

    /// The lab lesson `lesson` of a published course the caller is enrolled in on a plan that
    /// includes it, with the lesson's template id (`catalog.lessons.lab_template`).
    async fn lesson_lab(
        &self,
        user: Uuid,
        lesson: Uuid,
    ) -> ApiResult<(CourseOutline, Option<String>)> {
        let catalog = &self.ports.catalog;
        let course = match catalog.course_of_lesson(lesson).await? {
            Some(course) => catalog.course_by_id(course).await?,
            None => None,
        }
        .filter(CourseOutline::is_published)
        .ok_or_else(|| ApiError::not_found(texts::lesson_not_found()))?;
        let slug = course
            .lessons()
            .find(|(_, l)| l.id == lesson && l.kind == LessonKind::Lab)
            .map(|(_, l)| l.slug.clone())
            .ok_or_else(|| ApiError::not_found(texts::lesson_not_found()))?;
        if !self.ports.learning.is_enrolled(user, course.id).await? {
            return Err(ApiError::not_found(texts::enrollment_not_found()));
        }
        self.check_plan(user, course.plan).await?;
        let template = catalog
            .lab(&course.slug, &slug)
            .await?
            .and_then(|lab| lab.template);
        Ok((course, template))
    }

    pub(crate) async fn check_plan(&self, user: Uuid, required: Plan) -> ApiResult<()> {
        if self.ports.entitlements.plan(user).await?.includes(required) {
            Ok(())
        } else {
            Err(ApiError::PaymentRequired(texts::plan_required(
                platform::texts::plan_name(required),
            )))
        }
    }
}

fn start_refused(refusal: StartRefusal) -> ApiError {
    match refusal {
        StartRefusal::Paused => {
            LabProblemCode::LabPaused.on(ApiError::Unavailable(texts::starts_paused()))
        }
        StartRefusal::QueueFull => {
            LabProblemCode::LabQueueFull.on(ApiError::Unavailable(texts::queue_full()))
        }
        StartRefusal::LiveSession => {
            LabProblemCode::LabActiveExists.on(ApiError::Conflict(texts::active_session_exists()))
        }
        StartRefusal::DailyMinutes => LabProblemCode::LabDailyLimit.on(ApiError::TooManyRequests),
    }
}

/// Creates a session for `user` under the limits, wakes the orchestrator and returns the view in
/// a reader's language. Administrators' test runs skip the daily minutes (D-121).
pub(crate) async fn start_session(
    state: &LabsState,
    new: NewSession,
    locale: Locale,
) -> ApiResult<LabSession> {
    start_seeded_session(state, new, None, locale).await
}

/// [`start_session`] with seed values the caller decides (the ctf module's flag, D-231). The
/// limits are the same.
pub(crate) async fn start_seeded_session(
    state: &LabsState,
    new: NewSession,
    seeds: Option<&std::collections::BTreeMap<String, String>>,
    locale: Locale,
) -> ApiResult<LabSession> {
    let skip_daily = new.purpose == SessionPurpose::TestRun;
    let row = state
        .db
        .start_seeded(&new, skip_daily, seeds)
        .await?
        .map_err(start_refused)?;
    tracing::info!(session = %row.id, template = %row.template_id, purpose = %row.purpose,
        "lab session queued");
    state.notifier.wake_orchestrator().await;
    state.view(&row, locale).await
}

/// The lab routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<LabsState> {
    OpenApiRouter::new()
        .routes(routes!(lesson_labs))
        .routes(routes!(lab_playgrounds))
        .routes(routes!(super::catalogue::lab_catalogue))
        .routes(routes!(start_lab_session))
        .routes(routes!(my_lab_sessions))
        .routes(routes!(lab_session))
        .routes(routes!(lab_session_events))
        .routes(routes!(extend_lab_session))
        .routes(routes!(stop_lab_session))
        .routes(routes!(run_lab_checks, lab_check_history))
        .routes(routes!(lab_terminal_ticket))
}

fn terminal_not_built() -> ApiError {
    ApiError::NotImplemented(texts::terminal_not_configured())
}

/// A lab of a lesson, before or with a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabCard {
    /// Template id (start a session with it).
    pub template_id: String,
    /// Published version.
    pub template_version: u32,
    /// Title (Uzbek).
    pub title: String,
    /// Description (Uzbek).
    pub description: String,
    /// Environment kind.
    pub kind: EnvironmentKind,
    /// Lowest plan that may start it.
    pub plan: Plan,
    /// Minutes a session lasts before extensions.
    pub ttl_minutes: u32,
    /// Sum of the checks' points.
    pub max_points: u32,
    /// Points needed to pass.
    pub pass_points: u32,
    /// Tasks with their checks (statuses `pending`).
    pub tasks: Vec<SessionTask>,
    /// The caller's live session of this lab, else their latest one.
    pub session: Option<LabSession>,
    /// The lesson is verified by a passed session of this lab.
    pub passed: bool,
    /// Language of the template's texts (`title`, `description`, tasks; D-213): the request's
    /// (`Accept-Language`) when the published version has a reviewed translation into it, else
    /// `uz`.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// A playground on `/play`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaygroundCard {
    /// Template id.
    pub template_id: String,
    /// Title.
    pub title: String,
    /// Description.
    pub description: String,
    /// Kind (`linux` ones are the board's "servers").
    pub kind: EnvironmentKind,
    /// Filter group ("Kubernetes", "Xavfsizlik", …).
    pub category: Option<String>,
    /// Lowest plan that may start it.
    pub plan: Plan,
    /// Minutes a session lasts before extensions.
    pub ttl_minutes: u32,
    /// Language of `title`, `description` and `category` (D-213).
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// Filter of the caller's sessions.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MySessionsQuery {
    /// Only live sessions (`queued` to `failed`).
    #[serde(default)]
    pub live: bool,
}

/// The labs of a lesson (a lab lesson has one; the list leaves room for more).
#[utoipa::path(
    get, path = "/api/v1/lessons/{id}/labs", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    responses(
        (status = 200, description = "Labs of the lesson", body = Vec<LabCard>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or not enrolled in its course", body = Problem, content_type = PROBLEM),
    )
)]
async fn lesson_labs(
    State(state): State<LabsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Vec<LabCard>>> {
    let (_, template) = state.lesson_lab(user.id, id).await?;
    // A lesson whose template has no published version says the lab is not ready (no card).
    let published = match template {
        Some(template) => state.db.published(&template).await?,
        None => None,
    };
    let Some(template) = published else {
        return Ok(Json(Vec::new()));
    };
    let session = match state.db.lesson_session(user.id, id, &template.id).await? {
        Some(row) => Some(state.view(&row, locale).await?),
        None => None,
    };
    let passed = state.db.lesson_passed(user.id, id).await?;
    let (spec, text) = translations::localize(state.db.pool(), &template.spec, locale).await?;
    Ok(Json(vec![LabCard {
        template_id: template.id.clone(),
        template_version: u32::try_from(template.version).map_err(anyhow::Error::from)?,
        title: spec.title.clone(),
        description: spec.description.clone(),
        kind: spec.kind,
        plan: spec.access.plan,
        ttl_minutes: spec.resources.ttl_minutes,
        max_points: spec.max_points(),
        pass_points: spec.pass_points,
        tasks: view::tasks(&spec, None, locale),
        session,
        passed,
        locale: text.locale,
        locale_fallback: text.fallback,
    }]))
}

/// The playgrounds the caller may start (published playground templates).
#[utoipa::path(
    get, path = "/api/v1/labs/playgrounds", tag = "labs",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Playgrounds", body = Vec<PlaygroundCard>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_playgrounds(
    State(state): State<LabsState>,
    _user: AuthUser,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<Json<Vec<PlaygroundCard>>> {
    let playgrounds = state.db.playgrounds().await?;
    let cards = translations::localize_all(state.db.pool(), playgrounds, locale)
        .await?
        .into_iter()
        .map(|(TemplateRow { id, spec, .. }, text)| PlaygroundCard {
            template_id: id,
            title: spec.title,
            description: spec.description,
            kind: spec.kind,
            category: spec.category,
            plan: spec.access.plan,
            ttl_minutes: spec.resources.ttl_minutes,
            locale: text.locale,
            locale_fallback: text.fallback,
        })
        .collect();
    Ok(Json(cards))
}

/// Starts a session: `provisioning` at once (or from the warm pool), `queued` when every pool is
/// full. Needs a confirmed e-mail address.
#[utoipa::path(
    post, path = "/api/v1/labs/sessions", tag = "labs",
    security(("bearer" = [])),
    request_body = StartSession,
    responses(
        (status = 201, description = "Session created (state `provisioning` or `queued`)", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the template or the course", body = Problem, content_type = PROBLEM),
        (status = 403, description = "The caller's e-mail is not confirmed (`email-unverified`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such template, lab lesson or enrollment (`not-found`), or the template has no published version (`lab-template-unpublished`)", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The caller already has a live session (`lab-active-exists`; GET /me/labs/sessions?live=true)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The lesson's lab is another template (`lab-lesson-mismatch`), or a lesson is missing for a template that is neither a playground nor a catalogue lab (`lab-lesson-required`)", body = Problem, content_type = PROBLEM),
        (status = 429, description = "The caller's lab minutes for today are used up (`lab-daily-limit`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "New sessions are paused (`lab-paused`), or the queue is full (`lab-queue-full`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn start_lab_session(
    State(state): State<LabsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiJson(body): ApiJson<StartSession>,
) -> ApiResult<(StatusCode, Json<LabSession>)> {
    if !state.ports.email.confirmed(&user).await? {
        return Err(ApiError::EmailUnverified);
    }
    let Some(template) = state.db.published(&body.template_id).await? else {
        // Template ids are not secret (lessons and seed files name them), so saying that a draft
        // or archived one exists tells the learner nothing private.
        return Err(if state.db.template_exists(&body.template_id).await? {
            LabProblemCode::LabTemplateUnpublished
                .on(ApiError::not_found(texts::template_unpublished()))
        } else {
            ApiError::not_found(texts::template_not_found())
        });
    };
    let (purpose, lesson_id, course_id) = match body.lesson_id {
        Some(lesson) => {
            let (course, lab) = state.lesson_lab(user.id, lesson).await?;
            if lab.as_deref() != Some(template.id.as_str()) || template.spec.playground {
                return Err(LabProblemCode::LabLessonMismatch
                    .on(ApiError::Unprocessable(texts::lesson_mismatch())));
            }
            (SessionPurpose::Lesson, Some(lesson), Some(course.id))
        }
        None if template.spec.playground => (SessionPurpose::Playground, None, None),
        // A catalogue lab starts on its own from `/play` (D-191).
        None if template.spec.catalogue.is_some() => (SessionPurpose::Catalogue, None, None),
        None => {
            return Err(LabProblemCode::LabLessonRequired
                .on(ApiError::Unprocessable(texts::lesson_required())));
        }
    };
    state.check_plan(user.id, template.spec.access.plan).await?;
    let session = start_session(
        &state,
        NewSession {
            user: user.id,
            template_id: template.id.clone(),
            template_version: template.version,
            kind: template.spec.kind,
            purpose,
            lesson_id,
            course_id,
        },
        locale,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(session)))
}

/// The caller's sessions, newest first (at most 50).
#[utoipa::path(
    get, path = "/api/v1/me/labs/sessions", tag = "labs",
    security(("bearer" = [])),
    params(MySessionsQuery),
    responses(
        (status = 200, description = "Sessions", body = Vec<LabSession>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn my_lab_sessions(
    State(state): State<LabsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiQuery(query): ApiQuery<MySessionsQuery>,
) -> ApiResult<Json<Vec<LabSession>>> {
    let rows = state
        .db
        .user_sessions(user.id, query.live, MY_SESSIONS)
        .await?;
    let mut specs: HashMap<(String, i32), LabTemplate> = HashMap::new();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let key = (row.template_id.clone(), row.template_version);
        if !specs.contains_key(&key) {
            let template = state
                .db
                .template(&key.0, key.1)
                .await?
                .ok_or_else(|| anyhow::anyhow!("session {} without its template", row.id))?;
            specs.insert(key.clone(), template.spec);
        }
        if let Some(spec) = specs.get(&key) {
            out.push(state.view_with(&row, spec, locale).await?);
        }
    }
    Ok(Json(out))
}

/// A session of the caller (administrators: any).
#[utoipa::path(
    get, path = "/api/v1/labs/sessions/{id}", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Session", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_session(
    State(state): State<LabsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LabSession>> {
    let row = state.session_of(&user, id, true).await?;
    Ok(Json(state.view(&row, locale).await?))
}

/// The session's events (Server-Sent Events; `crate::events` has the wire format). The body
/// schema is one event's `data`.
#[utoipa::path(
    get, path = "/api/v1/labs/sessions/{id}/events", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Event stream: `event: <kind>`, `data: <LabEvent>`", body = LabEvent, content_type = "text/event-stream"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_session_events(
    State(state): State<LabsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    state.session_of(&user, id, true).await?;
    // Subscribed before the snapshot is read, so no change between the two is lost.
    let nudges = state.events.subscribe().await?;
    let stream = futures::stream::unfold(
        EventStream {
            state,
            session: id,
            locale,
            nudges,
            seq: 0,
            done: false,
        },
        EventStream::next,
    );
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(KEEP_ALIVE).text("keep-alive")))
}

/// One client's event stream: a snapshot, then one event per nudge of its session, until the
/// session has ended (D-123).
struct EventStream {
    state: LabsState,
    session: Uuid,
    /// The language the stream's opener asked for.
    locale: Locale,
    nudges: broadcast::Receiver<LabNudge>,
    seq: u64,
    done: bool,
}

impl EventStream {
    async fn next(mut self) -> Option<(Result<Event, Infallible>, Self)> {
        if self.done {
            return None;
        }
        let nudge = if self.seq == 0 {
            None
        } else {
            loop {
                match self.nudges.recv().await {
                    Ok(nudge) if nudge.session_id == self.session => break Some(nudge),
                    Ok(_) => {}
                    // Missed nudges: the session as it is now says everything.
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        break Some(LabNudge {
                            kind: LabEventKind::State,
                            session_id: self.session,
                            check_run_id: None,
                            minutes_left: None,
                        });
                    }
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        };
        match self.event(nudge).await {
            Ok(event) => {
                self.seq += 1;
                self.done = event.session.state.is_ended();
                let sse = Event::default()
                    .id(self.seq.to_string())
                    .event(event.kind.as_str())
                    .json_data(&event)
                    .unwrap_or_else(|_| Event::default().comment("unencodable event"));
                Some((Ok(sse), self))
            }
            Err(error) => {
                tracing::warn!(session = %self.session, error = %format!("{error:#}"),
                    "labs: event stream ended");
                None
            }
        }
    }

    /// The event for a nudge (`None`: the snapshot) with the session read now.
    async fn event(&self, nudge: Option<LabNudge>) -> anyhow::Result<LabEvent> {
        let row = self
            .state
            .db
            .session(self.session)
            .await?
            .ok_or_else(|| anyhow::anyhow!("the session is gone"))?;
        let session = self
            .state
            .view(&row, self.locale)
            .await
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let Some(nudge) = nudge else {
            return Ok(LabEvent {
                kind: LabEventKind::Snapshot,
                session,
                check_run: None,
                minutes_left: None,
            });
        };
        let mut check_run = match nudge.check_run_id {
            Some(run) => self.state.db.check_run(self.session, run).await?,
            None => None,
        };
        if let Some(run) = &mut check_run {
            run.localize(self.locale);
        }
        let kind = if session.state.is_ended() {
            LabEventKind::Ended
        } else {
            nudge.kind
        };
        Ok(LabEvent {
            kind,
            session,
            check_run,
            minutes_left: nudge.minutes_left,
        })
    }
}

/// Adds the template's `extend_minutes` to the expiry (up to `max_extends` times and the caller's
/// daily minutes). A passed session cannot be extended (D-127).
#[utoipa::path(
    post, path = "/api/v1/labs/sessions/{id}/extend", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Session with the new expiry", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
        (status = 409, description = "No extensions left (`lab-no-extensions`), the session passed (`lab-passed`), or it is not usable (`lab-not-usable`)", body = Problem, content_type = PROBLEM),
        (status = 429, description = "The caller's lab minutes for today are used up (`lab-daily-limit`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn extend_lab_session(
    State(state): State<LabsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LabSession>> {
    let row = state.session_of(&user, id, false).await?;
    let template = state
        .db
        .template(&row.template_id, row.template_version)
        .await?
        .ok_or_else(|| anyhow::anyhow!("session {id} without its template"))?;
    let resources = &template.spec.resources;
    let skip_daily = row.purpose()? == SessionPurpose::TestRun;
    let row = state
        .db
        .extend(
            id,
            resources.extend_minutes,
            resources.max_extends,
            skip_daily,
        )
        .await?
        .map_err(|refusal| match refusal {
            ExtendRefusal::NotUsable => {
                LabProblemCode::LabNotUsable.on(ApiError::Conflict(texts::session_not_usable()))
            }
            ExtendRefusal::Passed => {
                LabProblemCode::LabPassed.on(ApiError::Conflict(texts::passed_cannot_extend()))
            }
            ExtendRefusal::NoneLeft => {
                LabProblemCode::LabNoExtensions.on(ApiError::Conflict(texts::no_extensions_left()))
            }
            ExtendRefusal::NoMinutes => LabProblemCode::LabDailyLimit.on(ApiError::TooManyRequests),
        })?;
    state.notifier.nudge(LabEventKind::Extended, id).await;
    state.notifier.wake_orchestrator().await;
    Ok(Json(state.view_with(&row, &template.spec, locale).await?))
}

/// Stops the session and removes its environment (a queued one leaves the queue). Stopping an
/// ended session answers it unchanged.
#[utoipa::path(
    post, path = "/api/v1/labs/sessions/{id}/stop", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Session (`stopped`, or as it ended)", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
    )
)]
async fn stop_lab_session(
    State(state): State<LabsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LabSession>> {
    let row = state.session_of(&user, id, false).await?;
    if row.state()?.is_ended() {
        return Ok(Json(state.view(&row, locale).await?));
    }
    let row = match stop_session(&state, id, EndReason::Stopped).await? {
        Some(row) => row,
        // It ended meanwhile.
        None => state.session_of(&user, id, false).await?,
    };
    Ok(Json(state.view(&row, locale).await?))
}

/// Stops a live session, tells its streams and wakes the orchestrator (which removes the
/// environment); `None` when it is not live.
pub(crate) async fn stop_session(
    state: &LabsState,
    id: Uuid,
    reason: EndReason,
) -> ApiResult<Option<SessionRow>> {
    let row = state.db.stop(id, reason).await?;
    if row.is_some() {
        tracing::info!(session = %id, reason = %reason, "lab session stopped");
        state.notifier.nudge(LabEventKind::Ended, id).await;
        state.notifier.wake_orchestrator().await;
    }
    Ok(row)
}

/// Runs every check of the session (state `ready` or `failed`). Results arrive as events and in
/// the run; a pass verifies the lesson (`lesson.completed`, `verified: true`).
#[utoipa::path(
    post, path = "/api/v1/labs/sessions/{id}/checks", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    request_body = CheckRequest,
    responses(
        (status = 202, description = "Run queued", body = CheckRun),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Not `ready` or `failed`: a run is going on (`lab-check-running`), the session passed (`lab-passed`) or is not usable (`lab-not-usable`); or a playground (`lab-no-checks`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "An answer for an unknown check, or longer than 500 characters", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many runs this minute (`lab-check-rate-limit`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn run_lab_checks(
    State(state): State<LabsState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<CheckRequest>,
) -> ApiResult<(StatusCode, Json<CheckRun>)> {
    let run = state.checks()?.queue(user.id, id, body.answers).await?;
    Ok((StatusCode::ACCEPTED, Json(run)))
}

/// The session's check runs, newest first.
#[utoipa::path(
    get, path = "/api/v1/labs/sessions/{id}/checks", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Check runs", body = Vec<CheckRun>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_check_history(
    State(state): State<LabsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Vec<CheckRun>>> {
    let runs = state.checks()?.history(user.id, id, locale).await?;
    runs.map(Json)
        .ok_or_else(|| ApiError::not_found(texts::session_not_found()))
}

/// A single-use ticket for the terminal socket (60 s; `crate::terminal` has the protocol).
/// Administrators get a read-only ticket for any session.
#[utoipa::path(
    post, path = "/api/v1/labs/sessions/{id}/terminal", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Ticket", body = TerminalTicket),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The session is not usable: not ready yet, or ended (`lab-not-usable`)", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many terminal tickets this minute (`lab-terminal-rate-limit`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_terminal_ticket(
    State(state): State<LabsState>,
    caller: TicketCaller,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<TerminalTicket>> {
    let tickets = state.terminal.as_ref().ok_or_else(terminal_not_built)?;
    Ok(Json(
        tickets
            .issue(&state.config.terminal_public_url, &caller, id)
            .await?,
    ))
}
