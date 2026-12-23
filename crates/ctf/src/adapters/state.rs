//! The state of the CTF routes and what the learner routes and the admin port share: who the
//! caller is in an event, the rows of a board, and the views built from them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use accounts::app::AccountsQueries;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse as _, Response};
use classroom::app::ClassroomQueries;
use labs::app::LabInstances;
use learning::app::ConfirmedEmail;
use platform::error::{ApiError, ApiResult};
use platform::i18n::Locale;
use platform::objects::ObjectStore;
use platform::sealer::SecretSealer;
use platform::time_fmt::rfc3339;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::board::BoardInput;
use super::db::{
    self, ChallengeRow, EventChallengeRow, EventRow, HintRow, ParticipantRow, SolveRow, TeamRow,
    TranslationRow, UnlockRow,
};
use super::limits::Limits;
use super::stream::EventNudges;
use crate::app::{
    AttachmentView, ChallengeCard, ChallengeDetail, EventMe, HintView, InstanceView, TeamMember,
    TeamView,
};
use crate::domain::{EventMode, EventState, RichNode};
use crate::flags::FlagKey;
use crate::texts;

/// What the CTF routes need from other modules (wired in core-api).
#[derive(Clone)]
pub struct CtfPorts {
    /// Names of participants.
    pub profiles: Arc<dyn AccountsQueries>,
    /// Class membership, for `class` events.
    pub classroom: Arc<dyn ClassroomQueries>,
    /// Whether the caller's e-mail is confirmed, for `everyone` events.
    pub email: Arc<dyn ConfirmedEmail>,
    /// Lab sessions of instance challenges; `None`: instances answer 503.
    pub labs: Option<Arc<dyn LabInstances>>,
    /// Attachments; `None`: they answer 503 `storage-off`.
    pub objects: Option<Arc<dyn ObjectStore>>,
    /// Seals regex flags; `None`: a regex flag is refused (422).
    pub sealer: Option<Arc<dyn SecretSealer>>,
}

impl std::fmt::Debug for CtfPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CtfPorts").finish_non_exhaustive()
    }
}

/// Redis for the CTF routes: commands, the pub/sub client and the key prefix.
#[derive(Clone)]
pub struct CtfRedis {
    /// Commands (limits, nudges).
    pub connection: redis::aio::ConnectionManager,
    /// Opens the pub/sub connection of the event streams.
    pub client: redis::Client,
    /// `KUBESEC_REDIS_PREFIX`.
    pub prefix: String,
}

impl CtfRedis {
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

impl std::fmt::Debug for CtfRedis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CtfRedis")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

/// State of the CTF routes; also the admin crate's [`crate::app::CtfAdmin`].
#[derive(Debug, Clone)]
pub struct CtfState {
    pub(crate) pool: PgPool,
    pub(crate) flags: Option<FlagKey>,
    pub(crate) ports: CtfPorts,
    pub(crate) limits: Limits,
    pub(crate) nudges: EventNudges,
}

impl CtfState {
    /// State over the storage, Redis, the flag key (`None`: the routes that need flags answer
    /// 503 `ctf-off`) and the other modules.
    pub fn new(pool: PgPool, redis: CtfRedis, flags: Option<FlagKey>, ports: CtfPorts) -> Self {
        Self {
            pool,
            flags,
            ports,
            limits: Limits::new(redis.connection.clone(), redis.prefix.clone()),
            nudges: EventNudges::new(redis.connection, redis.client, &redis.prefix),
        }
    }

    /// The flag key, or 503 `ctf-off`.
    pub(crate) fn key(&self) -> ApiResult<&FlagKey> {
        self.flags
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(texts::ctf_off()).with_code("ctf-off"))
    }

    /// The object storage, or 503 `storage-off`.
    pub(crate) fn objects(&self) -> ApiResult<&Arc<dyn ObjectStore>> {
        self.ports
            .objects
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(texts::storage_off()).with_code("storage-off"))
    }

    /// Display names and whether each profile is public.
    pub(crate) async fn names(
        &self,
        ids: &[Uuid],
    ) -> anyhow::Result<HashMap<Uuid, (String, bool)>> {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(self
            .ports
            .profiles
            .profiles(&ids)
            .await?
            .into_iter()
            .map(|p| (p.id, (p.display_name, p.profile_public)))
            .collect())
    }
}

/// A name for an administrator: the profile's, else the id.
pub(crate) fn name_of(names: &HashMap<Uuid, (String, bool)>, id: Uuid) -> String {
    names
        .get(&id)
        .map_or_else(|| id.to_string(), |(name, _)| name.clone())
}

/// A 429 `rate-limited` that says when to try again.
pub(crate) fn rate_limited(wait_seconds: u64) -> Response {
    let mut response = ApiError::TooManyRequests.into_response();
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(wait_seconds.max(1)));
    response
}

pub(crate) fn event_not_found() -> ApiError {
    ApiError::not_found(texts::event_not_found())
}

pub(crate) fn challenge_not_found() -> ApiError {
    ApiError::not_found(texts::challenge_not_found())
}

/// The state of an event now.
pub(crate) fn state_of(event: &EventRow) -> EventState {
    EventState::at(
        OffsetDateTime::now_utc(),
        event.published_at.is_some(),
        event.starts_at,
        event.ends_at,
        event.freeze_at,
    )
}

pub(crate) fn is_teams(event: &EventRow) -> bool {
    event.mode == EventMode::Teams.as_str()
}

/// A stored vocabulary value; a value the code does not know is a broken row (500).
pub(crate) fn parsed<T>(value: &str) -> anyhow::Result<T>
where
    T: std::str::FromStr<Err = platform::vocab::UnknownVariant>,
{
    Ok(value.parse::<T>()?)
}

/// A stored description.
pub(crate) fn nodes(value: &serde_json::Value) -> anyhow::Result<Vec<RichNode>> {
    Ok(serde_json::from_value(value.clone())?)
}

/// The event's title in `locale` when it has one, else in Uzbek.
pub(crate) fn event_title(event: &EventRow, locale: Locale) -> String {
    let translated = match locale {
        Locale::Ru => event.title_ru.as_ref(),
        Locale::En => event.title_en.as_ref(),
        Locale::Uz => None,
    };
    translated.unwrap_or(&event.title).clone()
}

/// A hint's text in `locale` when it has one, else in Uzbek.
pub(crate) fn hint_body(hint: &HintRow, locale: Locale) -> String {
    let translated = match locale {
        Locale::Ru => hint.body_ru.as_ref(),
        Locale::En => hint.body_en.as_ref(),
        Locale::Uz => None,
    };
    translated.unwrap_or(&hint.body).clone()
}

/// The caller in a published event.
#[derive(Debug, Clone)]
pub(crate) struct Scene {
    pub event: EventRow,
    pub state: EventState,
    pub me: Option<ParticipantRow>,
    pub team: Option<TeamRow>,
}

impl Scene {
    /// The published event `slug` and the caller's place in it; 404 when there is no such event.
    pub(crate) async fn load(conn: &mut PgConnection, slug: &str, user: Uuid) -> ApiResult<Self> {
        let event = db::published_event(conn, slug)
            .await?
            .ok_or_else(event_not_found)?;
        let me = db::participant(conn, event.id, user).await?;
        let team = match me.as_ref().and_then(|me| me.team_id) {
            Some(team) => db::team(conn, event.id, team).await?,
            None => None,
        };
        Ok(Self {
            state: state_of(&event),
            event,
            me,
            team,
        })
    }

    /// The caller as a participant, or 403 `ctf-not-joined`.
    pub(crate) fn participant(&self) -> ApiResult<&ParticipantRow> {
        self.me
            .as_ref()
            .ok_or_else(|| ApiError::Forbidden.with_code("ctf-not-joined"))
    }

    /// Who the caller scores for: their team in a team event (`None` without one), else
    /// themselves.
    pub(crate) fn scorer(&self) -> Option<Uuid> {
        let me = self.me.as_ref()?;
        if is_teams(&self.event) {
            me.team_id
        } else {
            Some(me.user_id)
        }
    }

    /// The scorer, or 409 `ctf-team-required`.
    pub(crate) fn required_scorer(&self) -> ApiResult<Uuid> {
        self.participant()?;
        self.scorer().ok_or_else(|| {
            ApiError::Conflict(texts::team_required()).with_code("ctf-team-required")
        })
    }

    /// The caller or their team is disqualified.
    pub(crate) fn disqualified(&self) -> bool {
        self.me
            .as_ref()
            .is_some_and(|me| me.disqualified_at.is_some())
            || self
                .team
                .as_ref()
                .is_some_and(|team| team.disqualified_at.is_some())
    }

    /// 409 unless flags, hints and instances are given out now, to a caller in good standing.
    pub(crate) fn must_be_open(&self) -> ApiResult<()> {
        if !self.state.is_open() {
            return Err(ApiError::Conflict(texts::event_not_running()).with_code("ctf-not-running"));
        }
        if self.disqualified() {
            return Err(ApiError::Conflict(texts::disqualified()).with_code("ctf-disqualified"));
        }
        Ok(())
    }

    /// Whether the learners' board is the one at the freeze: from the freeze to the end, and
    /// after the end until an administrator reveals the final one.
    pub(crate) fn board_cutoff(&self) -> Option<OffsetDateTime> {
        let frozen = match self.state {
            EventState::Frozen => true,
            EventState::Finished => !self.event.scoreboard_revealed,
            _ => false,
        };
        self.event.freeze_at.filter(|_| frozen)
    }
}

/// The rows a board and the challenge values are computed from.
#[derive(Debug, Clone)]
pub(crate) struct BoardData {
    pub teams_mode: bool,
    pub challenges: Vec<EventChallengeRow>,
    pub participants: Vec<ParticipantRow>,
    pub teams: Vec<TeamRow>,
    pub solves: Vec<SolveRow>,
    pub unlocks: Vec<UnlockRow>,
}

impl BoardData {
    pub(crate) async fn load(conn: &mut PgConnection, event: &EventRow) -> sqlx::Result<Self> {
        Ok(Self {
            teams_mode: is_teams(event),
            challenges: db::event_challenges(conn, event.id).await?,
            participants: db::participants(conn, event.id).await?,
            teams: db::teams(conn, event.id).await?,
            solves: db::solves(conn, event.id).await?,
            unlocks: db::unlocks(conn, event.id).await?,
        })
    }

    pub(crate) fn input(&self, cutoff: Option<OffsetDateTime>) -> BoardInput<'_> {
        BoardInput {
            teams_mode: self.teams_mode,
            challenges: &self.challenges,
            participants: &self.participants,
            teams: &self.teams,
            solves: &self.solves,
            unlocks: &self.unlocks,
            cutoff,
        }
    }

    /// The challenges the scorer has solved.
    pub(crate) fn solved_by(&self, scorer: Option<Uuid>) -> HashSet<Uuid> {
        self.solves
            .iter()
            .filter(|solve| Some(solve.scorer_id) == scorer)
            .map(|solve| solve.challenge_id)
            .collect()
    }
}

fn count(n: i64) -> u32 {
    u32::try_from(n.max(0)).unwrap_or(u32::MAX)
}

impl CtfState {
    /// The caller's part of an event view.
    pub(crate) async fn me_view(
        &self,
        conn: &mut PgConnection,
        scene: &Scene,
    ) -> ApiResult<EventMe> {
        let team = match &scene.team {
            Some(team) => {
                let members = db::team_members(conn, team.id).await?;
                let names = self.names(&members).await?;
                let full = scene.event.max_team_size.is_some_and(|max| {
                    i64::try_from(members.len()).unwrap_or(i64::MAX) >= i64::from(max)
                });
                let locked = full || db::has_solves(conn, scene.event.id, team.id).await?;
                Some(TeamView {
                    id: team.id,
                    name: team.name.clone(),
                    join_code: team.join_code.clone(),
                    members: members
                        .into_iter()
                        .map(|id| TeamMember {
                            user_id: id,
                            name: name_of(&names, id),
                            captain: id == team.captain_id,
                        })
                        .collect(),
                    locked,
                })
            }
            None => None,
        };
        Ok(EventMe {
            joined: scene.me.is_some(),
            team,
            disqualified: scene.disqualified(),
        })
    }

    /// The board of challenges a participant sees: the visible ones, in order, titled in
    /// `locale` where translated.
    pub(crate) async fn challenge_cards(
        &self,
        conn: &mut PgConnection,
        scene: &Scene,
        locale: Locale,
    ) -> ApiResult<Vec<ChallengeCard>> {
        let data = BoardData::load(conn, &scene.event).await?;
        let input = data.input(None);
        let (counts, values) = (input.solve_counts(), input.values());
        let solved = data.solved_by(scene.scorer());
        let ids: Vec<Uuid> = data.challenges.iter().map(|c| c.id).collect();
        let titles: HashMap<Uuid, String> = if locale == Locale::Uz {
            HashMap::new()
        } else {
            db::translations_in(conn, &ids, locale.as_str())
                .await?
                .into_iter()
                .map(|t| (t.challenge_id, t.title))
                .collect()
        };
        data.challenges
            .iter()
            .filter(|c| !c.hidden)
            .map(|c| {
                Ok(ChallengeCard {
                    id: c.id,
                    title: titles.get(&c.id).unwrap_or(&c.title).clone(),
                    category: parsed(&c.category)?,
                    difficulty: parsed(&c.difficulty)?,
                    kind: parsed(&c.kind)?,
                    value: values.get(&c.id).copied().unwrap_or(c.points),
                    solves: count(counts.get(&c.id).copied().unwrap_or(0)),
                    solved_by_me: solved.contains(&c.id),
                    tags: c.tags.clone(),
                })
            })
            .collect()
    }
}

/// What a challenge view is built in: an event and the caller's scorer, or a preview without
/// either (every hint open, the starting value).
#[derive(Debug, Clone, Copy)]
pub(crate) struct DetailContext<'a> {
    pub scene: Option<&'a Scene>,
    pub user: Option<Uuid>,
}

impl CtfState {
    /// A challenge as a learner reads it, in `locale` with the whole-challenge fallback to Uzbek.
    pub(crate) async fn challenge_detail(
        &self,
        conn: &mut PgConnection,
        challenge: &ChallengeRow,
        context: DetailContext<'_>,
        locale: Locale,
    ) -> ApiResult<ChallengeDetail> {
        let translation: Option<TranslationRow> = if locale == Locale::Uz {
            None
        } else {
            db::translation(conn, challenge.id, locale.as_str()).await?
        };
        let (title, description, used) = match &translation {
            Some(t) => (t.title.clone(), nodes(&t.description)?, locale),
            None => (
                challenge.title.clone(),
                nodes(&challenge.description)?,
                Locale::Uz,
            ),
        };
        let mut hints = db::hints(conn, challenge.id).await?;
        let (mut value, mut solves, mut solved_by_me) = (challenge.points, 0, false);
        let mut unlocked: HashSet<Uuid> = HashSet::new();
        let mut instance = None;
        if let Some(scene) = context.scene {
            hints.extend(db::event_hints(conn, scene.event.id, challenge.id).await?);
            let data = BoardData::load(conn, &scene.event).await?;
            let input = data.input(None);
            value = input.values().get(&challenge.id).copied().unwrap_or(value);
            solves = count(
                input
                    .solve_counts()
                    .get(&challenge.id)
                    .copied()
                    .unwrap_or(0),
            );
            let scorer = scene.scorer();
            solved_by_me = data.solved_by(scorer).contains(&challenge.id);
            unlocked = data
                .unlocks
                .iter()
                .filter(|unlock| Some(unlock.scorer_id) == scorer)
                .map(|unlock| unlock.hint_id)
                .collect();
            if challenge.template_id.is_some()
                && let Some(user) = context.user
            {
                let session = db::latest_instance(conn, scene.event.id, challenge.id, user).await?;
                let state = match (session, &self.ports.labs) {
                    (Some(session), Some(labs)) => labs
                        .session(user, session, locale)
                        .await?
                        .map(|session| session.state),
                    _ => None,
                };
                instance = Some(InstanceView {
                    session_id: session,
                    state,
                });
            }
        } else if challenge.template_id.is_some() {
            instance = Some(InstanceView {
                session_id: None,
                state: None,
            });
        }
        let now = OffsetDateTime::now_utc();
        let hints = hints
            .iter()
            .map(|hint| {
                let open = context.scene.is_none() || unlocked.contains(&hint.id);
                let available = context
                    .scene
                    .and_then(|scene| hint_available_at(hint, &scene.event))
                    .filter(|at| *at > now);
                HintView {
                    id: hint.id,
                    cost: hint.cost,
                    locked: !open,
                    available_at: available.filter(|_| !open).map(rfc3339),
                    body: open.then(|| hint_body(hint, locale)),
                }
            })
            .collect();
        let attachments = db::attachments(conn, challenge.id)
            .await?
            .into_iter()
            .map(|a| AttachmentView {
                id: a.id,
                name: a.name,
                size_bytes: a.size_bytes,
            })
            .collect();
        Ok(ChallengeDetail {
            id: challenge.id,
            title,
            category: parsed(&challenge.category)?,
            difficulty: parsed(&challenge.difficulty)?,
            kind: parsed(&challenge.kind)?,
            tags: challenge.tags.clone(),
            author: challenge.author.clone(),
            value,
            solves,
            solved_by_me,
            description,
            locale: used,
            locale_fallback: used != locale,
            attachments,
            hints,
            instance,
        })
    }
}

/// From when a hint can be unlocked: its delay after the event's start, or, for an event's extra
/// hint, after it was added. `None`: at once.
pub(crate) fn hint_available_at(hint: &HintRow, event: &EventRow) -> Option<OffsetDateTime> {
    let minutes = hint.unlock_after_minutes?;
    let from = hint.added_at.unwrap_or(event.starts_at);
    Some(from + time::Duration::minutes(i64::from(minutes)))
}
