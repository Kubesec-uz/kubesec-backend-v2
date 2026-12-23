//! What other modules use (step 20 contract, section 3): the admin crate's CTF routes call
//! [`CtfAdmin`] (they write the audit rows), gamification consumes [`CtfSolved`], and the bodies
//! of both APIs are the views here. No view has a flag, a flag hash or a flag pattern.

use platform::error::ApiResult;
use platform::i18n::Locale;
use platform::outbox::DomainEvent;
use platform::pagination::Page;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::{
    Category, ChallengeDifficulty, ChallengeKind, ChallengeStatus, EventAccess, EventMode,
    EventState, FlagKind, IncidentKind, RichNode, ScorerKind, Scoring,
};

/// `ctf.solved`: a participant's correct flag scored for the first time in an event. The points
/// are the challenge's value at that moment; gamification credits them as KUBE to the submitting
/// user and awards `first-flag` (D-233).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CtfSolved {
    /// The event.
    pub event_id: Uuid,
    /// The challenge.
    pub challenge_id: Uuid,
    /// Who submitted the flag.
    pub user_id: Uuid,
    /// The challenge's value when it was solved.
    pub points: u32,
}

impl DomainEvent for CtfSolved {
    const TYPE: &'static str = "ctf.solved";
    fn aggregate(&self) -> String {
        format!("ctf-event:{}", self.event_id)
    }
}

// --- challenges (admin) -----------------------------------------------------------------------

/// A flag, as an administrator sets it. The value is hashed (or, for a pattern, sealed) at once
/// and never returned.
#[derive(Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlagInput {
    /// How the flag is checked. `dynamic` needs an `instance` challenge.
    pub kind: FlagKind,
    /// `static`: the flag; `regex`: the pattern (it must match the whole flag; at most 500
    /// characters). Not used for `dynamic`.
    #[serde(default)]
    pub value: Option<String>,
    /// Compare with case (default `true`).
    #[serde(default)]
    pub case_sensitive: Option<bool>,
    /// Ignore spaces around the typed flag (default `true`).
    #[serde(default)]
    pub trim: Option<bool>,
}

impl std::fmt::Debug for FlagInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlagInput")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// A new challenge (a draft).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChallengeDraft {
    /// Slug: lower-case words joined by hyphens, unique.
    pub slug: String,
    /// Kind.
    pub kind: ChallengeKind,
    /// Category.
    pub category: Category,
    /// ChallengeDifficulty.
    pub difficulty: ChallengeDifficulty,
    /// Author, as shown to learners.
    #[serde(default)]
    pub author: Option<String>,
    /// Tags (at most 10).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Title (Uzbek).
    pub title: String,
    /// Description (Uzbek).
    #[serde(default)]
    pub description: Vec<RichNode>,
    /// Scoring.
    pub scoring: Scoring,
    /// Points (the starting value with dynamic scoring).
    pub points: i32,
    /// Dynamic scoring: the lowest value (default: `points`).
    #[serde(default)]
    pub min_points: Option<i32>,
    /// Dynamic scoring: the number of solves at which the value reaches `minPoints` (default 10).
    #[serde(default)]
    pub decay: Option<i32>,
    /// The flag. Without it the challenge has no flag yet and cannot be published (a `dynamic`
    /// flag needs no value).
    #[serde(default)]
    pub flag: Option<FlagInput>,
    /// `instance`: the lab template.
    #[serde(default)]
    pub template_id: Option<String>,
}

/// Changes to a challenge: only the fields given.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChallengePatch {
    /// Kind.
    #[serde(default)]
    pub kind: Option<ChallengeKind>,
    /// Category.
    #[serde(default)]
    pub category: Option<Category>,
    /// ChallengeDifficulty.
    #[serde(default)]
    pub difficulty: Option<ChallengeDifficulty>,
    /// Author.
    #[serde(default)]
    pub author: Option<String>,
    /// Tags.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Title (Uzbek).
    #[serde(default)]
    pub title: Option<String>,
    /// Description (Uzbek).
    #[serde(default)]
    pub description: Option<Vec<RichNode>>,
    /// Scoring.
    #[serde(default)]
    pub scoring: Option<Scoring>,
    /// Points.
    #[serde(default)]
    pub points: Option<i32>,
    /// Lowest value.
    #[serde(default)]
    pub min_points: Option<i32>,
    /// Decay.
    #[serde(default)]
    pub decay: Option<i32>,
    /// A new flag: replaces the kind, the value and the options together.
    #[serde(default)]
    pub flag: Option<FlagInput>,
    /// Lab template; `null` removes it (a `static` challenge).
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub template_id: Option<Option<String>>,
}

/// A challenge's texts in Russian or English.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChallengeTranslation {
    /// Title.
    pub title: String,
    /// Description.
    #[serde(default)]
    pub description: Vec<RichNode>,
}

/// A stored translation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TranslationView {
    /// `ru` or `en`.
    pub locale: Locale,
    /// Title.
    pub title: String,
    /// Description.
    pub description: Vec<RichNode>,
    /// When saved (RFC 3339).
    pub updated_at: String,
}

/// A hint, as an administrator writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HintDraft {
    /// An existing hint to keep (its unlocks stay); absent for a new one.
    #[serde(default)]
    pub id: Option<Uuid>,
    /// Points it costs the scorer (0 or more).
    pub cost: i32,
    /// Minutes after the event's start (an event's extra hint: after it was added) before it can
    /// be unlocked; absent: at once.
    #[serde(default)]
    pub unlock_after_minutes: Option<i32>,
    /// Text (Uzbek).
    pub body: String,
    /// Text (Russian).
    #[serde(default)]
    pub body_ru: Option<String>,
    /// Text (English).
    #[serde(default)]
    pub body_en: Option<String>,
}

/// The whole list of a challenge's hints, in order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HintList {
    /// Hints (at most 10).
    pub hints: Vec<HintDraft>,
}

/// A hint, for an administrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminHint {
    /// Id.
    pub id: Uuid,
    /// Cost.
    pub cost: i32,
    /// Delay in minutes.
    pub unlock_after_minutes: Option<i32>,
    /// Text (Uzbek).
    pub body: String,
    /// Text (Russian).
    pub body_ru: Option<String>,
    /// Text (English).
    pub body_en: Option<String>,
}

/// A file of a challenge, for an administrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminAttachment {
    /// Id.
    pub id: Uuid,
    /// File name.
    pub name: String,
    /// Content type.
    pub content_type: String,
    /// Size in bytes.
    pub size_bytes: i64,
    /// SHA-256 of the content, hex.
    pub sha256: String,
}

/// A challenge in the admin list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminChallengeSummary {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title (Uzbek).
    pub title: String,
    /// Kind.
    pub kind: ChallengeKind,
    /// Category.
    pub category: Category,
    /// ChallengeDifficulty.
    pub difficulty: ChallengeDifficulty,
    /// Status.
    pub status: ChallengeStatus,
    /// Scoring.
    pub scoring: Scoring,
    /// Points.
    pub points: i32,
    /// How the flag is checked.
    pub flag_kind: FlagKind,
    /// Whether a flag is set.
    pub flag_set: bool,
    /// Languages it is translated into.
    pub translations: Vec<Locale>,
    /// Events that have it.
    pub events: u32,
    /// When changed (RFC 3339).
    pub updated_at: String,
}

/// A challenge, for its editor. It never has the flag: only its kind and whether one is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminChallenge {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Kind.
    pub kind: ChallengeKind,
    /// Category.
    pub category: Category,
    /// ChallengeDifficulty.
    pub difficulty: ChallengeDifficulty,
    /// Status.
    pub status: ChallengeStatus,
    /// Author.
    pub author: String,
    /// Tags.
    pub tags: Vec<String>,
    /// Title (Uzbek).
    pub title: String,
    /// Description (Uzbek).
    pub description: Vec<RichNode>,
    /// Scoring.
    pub scoring: Scoring,
    /// Points.
    pub points: i32,
    /// Lowest value.
    pub min_points: i32,
    /// Decay.
    pub decay: i32,
    /// How the flag is checked.
    pub flag_kind: FlagKind,
    /// Whether a flag is set (a `dynamic` flag always is).
    pub flag_set: bool,
    /// Compared with case.
    pub flag_case_sensitive: bool,
    /// Spaces around the typed flag are ignored.
    pub flag_trim: bool,
    /// Lab template of an `instance` challenge.
    pub template_id: Option<String>,
    /// Translations.
    pub translations: Vec<TranslationView>,
    /// Hints, in order.
    pub hints: Vec<AdminHint>,
    /// Files.
    pub attachments: Vec<AdminAttachment>,
    /// When created (RFC 3339).
    pub created_at: String,
    /// When changed (RFC 3339).
    pub updated_at: String,
}

/// A new status of a challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChallengeStatusChange {
    /// The status.
    pub status: ChallengeStatus,
}

/// A challenge as YAML (D-232), to validate or import.
#[derive(Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChallengeSource {
    /// One YAML document (at most 200 000 characters).
    pub source: String,
}

impl std::fmt::Debug for ChallengeSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChallengeSource").finish_non_exhaustive()
    }
}

/// A challenge as YAML (the export).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeExport {
    /// File name to save it under.
    pub file_name: String,
    /// The YAML. It has the flag's hash (or the sealed pattern), never the flag, and imports
    /// back only on a server with the same keys.
    pub source: String,
}

// --- events (admin) ---------------------------------------------------------------------------

/// A new event (a draft).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventDraft {
    /// Slug: lower-case words joined by hyphens, unique; `competitions` is reserved.
    pub slug: String,
    /// Title (Uzbek).
    pub title: String,
    /// Title (Russian).
    #[serde(default)]
    pub title_ru: Option<String>,
    /// Title (English).
    #[serde(default)]
    pub title_en: Option<String>,
    /// Rules and description.
    #[serde(default)]
    pub description: Option<Vec<RichNode>>,
    /// Start (RFC 3339; stored in UTC).
    pub starts_at: String,
    /// End (RFC 3339).
    pub ends_at: String,
    /// From when the learners' scoreboard stands still (RFC 3339), between the start and the end.
    #[serde(default)]
    pub freeze_at: Option<String>,
    /// Who may join.
    pub access: EventAccess,
    /// `class`: the class.
    #[serde(default)]
    pub class_id: Option<Uuid>,
    /// Solo or teams.
    pub mode: EventMode,
    /// `teams`: most members of a team (2 to 20).
    #[serde(default)]
    pub max_team_size: Option<i32>,
}

/// Changes to an event: only the fields given.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventPatch {
    /// Title (Uzbek).
    #[serde(default)]
    pub title: Option<String>,
    /// Title (Russian); `null` removes it.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub title_ru: Option<Option<String>>,
    /// Title (English); `null` removes it.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub title_en: Option<Option<String>>,
    /// Rules and description; `null` removes them.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<Vec<RichNode>>)]
    pub description: Option<Option<Vec<RichNode>>>,
    /// Start; only before the event has started.
    #[serde(default)]
    pub starts_at: Option<String>,
    /// End.
    #[serde(default)]
    pub ends_at: Option<String>,
    /// Freeze; `null` removes it.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub freeze_at: Option<Option<String>>,
    /// Who may join; only before the event has started.
    #[serde(default)]
    pub access: Option<EventAccess>,
    /// The class.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<Uuid>)]
    pub class_id: Option<Option<Uuid>>,
    /// Solo or teams; only before the event has started.
    #[serde(default)]
    pub mode: Option<EventMode>,
    /// Most members of a team; only before the event has started.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<i32>)]
    pub max_team_size: Option<Option<i32>>,
    /// Learners see the final scoreboard after the end (else the one at the freeze).
    #[serde(default)]
    pub scoreboard_revealed: Option<bool>,
}

/// A challenge of an event, for an administrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminEventChallenge {
    /// Challenge id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title (Uzbek).
    pub title: String,
    /// Category.
    pub category: Category,
    /// ChallengeDifficulty.
    pub difficulty: ChallengeDifficulty,
    /// Status of the challenge.
    pub status: ChallengeStatus,
    /// Hidden from the learners of this event.
    pub hidden: bool,
}

/// An event, for an administrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminEvent {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title (Uzbek).
    pub title: String,
    /// Title (Russian).
    pub title_ru: Option<String>,
    /// Title (English).
    pub title_en: Option<String>,
    /// Rules and description.
    pub description: Option<Vec<RichNode>>,
    /// Start (RFC 3339, UTC).
    pub starts_at: String,
    /// End (RFC 3339, UTC).
    pub ends_at: String,
    /// Freeze (RFC 3339, UTC).
    pub freeze_at: Option<String>,
    /// Who may join.
    pub access: EventAccess,
    /// The class.
    pub class_id: Option<Uuid>,
    /// Whether an invite code is set (the code itself is shown once, when it is made).
    pub invite_code_set: bool,
    /// Solo or teams.
    pub mode: EventMode,
    /// Most members of a team.
    pub max_team_size: Option<i32>,
    /// State now.
    pub state: EventState,
    /// When published (RFC 3339).
    pub published_at: Option<String>,
    /// Write-ups may be shared.
    pub writeups_open: bool,
    /// Learners see the final scoreboard after the end.
    pub scoreboard_revealed: bool,
    /// Challenges, in order.
    pub challenges: Vec<AdminEventChallenge>,
    /// Participants.
    pub participants: u32,
    /// When created (RFC 3339).
    pub created_at: String,
    /// When changed (RFC 3339).
    pub updated_at: String,
}

/// The challenges of an event, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventChallengeList {
    /// Challenge ids (at most 100). Once the event has started a challenge can be added or moved
    /// but not removed (hide it instead).
    pub challenge_ids: Vec<Uuid>,
}

/// A new invite code. It is shown this once; only its keyed hash is stored.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InviteCode {
    /// The code.
    pub invite_code: String,
}

impl std::fmt::Debug for InviteCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InviteCode(..)")
    }
}

/// Hides or shows a challenge of an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HideChallenge {
    /// Hidden.
    pub hidden: bool,
}

/// A later end of an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtendEvent {
    /// The new end (RFC 3339), after the current one.
    pub ends_at: String,
}

/// Whom to disqualify: a participant, or in a team event a team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Disqualify {
    /// A participant.
    #[serde(default)]
    pub user_id: Option<Uuid>,
    /// A team.
    #[serde(default)]
    pub team_id: Option<Uuid>,
    /// Why (1 to 500 characters).
    pub reason: String,
}

/// Whom to reinstate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reinstate {
    /// A participant.
    #[serde(default)]
    pub user_id: Option<Uuid>,
    /// A team.
    #[serde(default)]
    pub team_id: Option<Uuid>,
}

/// Opens or closes write-ups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Writeups {
    /// Open.
    pub open: bool,
}

/// A challenge in the monitor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MonitorChallenge {
    /// Challenge id.
    pub id: Uuid,
    /// Title (Uzbek).
    pub title: String,
    /// Scorers that solved it.
    pub solves: u32,
    /// Wrong flags.
    pub wrong: u32,
    /// Wrong flags among all tries, 0 to 1 (0 without tries).
    pub wrong_rate: f64,
    /// Hidden from the learners.
    pub hidden: bool,
}

/// A try in the monitor and in the submission log: who, what, when and whether it was right. The
/// typed value is not stored anywhere (D-236).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubmissionView {
    /// Id.
    pub id: Uuid,
    /// When (RFC 3339).
    pub at: String,
    /// Who.
    pub user_id: Uuid,
    /// Their name.
    pub user: String,
    /// Their team, in a team event.
    pub team_id: Option<Uuid>,
    /// The challenge.
    pub challenge_id: Uuid,
    /// Its title (Uzbek).
    pub challenge: String,
    /// Whether the flag was right.
    pub correct: bool,
    /// Length of the typed value, in characters.
    pub length: u32,
}

/// Something the engine noticed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IncidentView {
    /// Id.
    pub id: Uuid,
    /// What.
    pub kind: IncidentKind,
    /// When (RFC 3339).
    pub at: String,
    /// Who did it.
    pub user_id: Uuid,
    /// Their name.
    pub user: String,
    /// `shared_flag`: whose flag it was.
    pub other_user_id: Option<Uuid>,
    /// Their name.
    pub other_user: Option<String>,
    /// The challenge.
    pub challenge_id: Option<Uuid>,
    /// Its title (Uzbek).
    pub challenge: Option<String>,
}

/// The monitor of an event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    /// State now.
    pub state: EventState,
    /// Participants.
    pub participants: u32,
    /// Lab sessions started for instance challenges.
    pub instances_started: u32,
    /// Challenges, in order.
    pub challenges: Vec<MonitorChallenge>,
    /// The latest tries, newest first (at most 50).
    pub recent_submissions: Vec<SubmissionView>,
    /// Incidents, newest first (at most 100).
    pub incidents: Vec<IncidentView>,
}

/// A row of the administrators' scoreboard (never frozen).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminScoreRow {
    /// Place, from 1; `null` for a disqualified scorer.
    pub rank: Option<u32>,
    /// The participant's or the team's id.
    pub id: Uuid,
    /// Name.
    pub name: String,
    /// Participant or team.
    pub kind: ScorerKind,
    /// Points: the solved challenges' values less the hints' costs.
    pub points: i64,
    /// Solved challenges.
    pub solves: u32,
    /// The latest solve (RFC 3339).
    pub last_solve_at: Option<String>,
    /// First solves of a challenge.
    pub first_bloods: u32,
    /// Points spent on hints.
    pub hint_cost: i64,
    /// Disqualified.
    pub disqualified: bool,
    /// Why.
    pub disqualified_reason: Option<String>,
}

/// The administrators' scoreboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminScoreboard {
    /// State now.
    pub state: EventState,
    /// Rows: by points, then by the earlier last solve; disqualified scorers last.
    pub rows: Vec<AdminScoreRow>,
}

// --- learners ---------------------------------------------------------------------------------

/// An event in the learners' list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventCard {
    /// Slug.
    pub slug: String,
    /// Title, in the request's language when the event has it, else Uzbek.
    pub title: String,
    /// State now (`scheduled` to `finished`).
    pub state: EventState,
    /// Start (RFC 3339, UTC).
    pub starts_at: String,
    /// End (RFC 3339, UTC).
    pub ends_at: String,
    /// Freeze (RFC 3339, UTC).
    pub freeze_at: Option<String>,
    /// Solo or teams.
    pub mode: EventMode,
    /// Who may join.
    pub access: EventAccess,
    /// The caller has joined.
    pub joined: bool,
    /// Participants.
    pub participants: u32,
}

/// A member of the caller's team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeamMember {
    /// User id.
    pub user_id: Uuid,
    /// Name.
    pub name: String,
    /// The team's captain (who created it).
    pub captain: bool,
}

/// The caller's team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeamView {
    /// Id.
    pub id: Uuid,
    /// Name.
    pub name: String,
    /// The code others join it with.
    pub join_code: String,
    /// Members.
    pub members: Vec<TeamMember>,
    /// No more members: the team is full or has solved a challenge.
    pub locked: bool,
}

/// The caller in an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventMe {
    /// Joined.
    pub joined: bool,
    /// Their team, in a team event.
    pub team: Option<TeamView>,
    /// Disqualified (they or their team): no more flags are taken.
    pub disqualified: bool,
}

/// A challenge on the board of an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeCard {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Category.
    pub category: Category,
    /// ChallengeDifficulty.
    pub difficulty: ChallengeDifficulty,
    /// Kind.
    pub kind: ChallengeKind,
    /// What it is worth on the scoreboard now.
    pub value: i32,
    /// Scorers that solved it.
    pub solves: u32,
    /// The caller (or their team) solved it.
    pub solved_by_me: bool,
    /// Tags.
    pub tags: Vec<String>,
}

/// An event, for a learner. Before the start: its title, times and rules only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventDetail {
    /// Slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Rules and description.
    pub description: Option<Vec<RichNode>>,
    /// State now.
    pub state: EventState,
    /// Start (RFC 3339, UTC).
    pub starts_at: String,
    /// End (RFC 3339, UTC).
    pub ends_at: String,
    /// Freeze (RFC 3339, UTC).
    pub freeze_at: Option<String>,
    /// Solo or teams.
    pub mode: EventMode,
    /// Most members of a team.
    pub max_team_size: Option<i32>,
    /// Who may join.
    pub access: EventAccess,
    /// Participants.
    pub participants: u32,
    /// Write-ups may be shared.
    pub writeups_open: bool,
    /// The caller.
    pub me: EventMe,
    /// The challenges: only for a participant once the event has started.
    pub challenges: Option<Vec<ChallengeCard>>,
}

/// Joins an event.
#[derive(Clone, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JoinEvent {
    /// `invite` events: the code.
    #[serde(default)]
    pub invite_code: Option<String>,
}

impl std::fmt::Debug for JoinEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JoinEvent").finish_non_exhaustive()
    }
}

/// Creates a team.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateTeam {
    /// Name (1 to 40 characters), unique in the event.
    pub name: String,
}

/// Joins a team.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JoinTeam {
    /// The team's code.
    pub code: String,
}

/// A file of a challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentView {
    /// Id.
    pub id: Uuid,
    /// File name.
    pub name: String,
    /// Size in bytes.
    pub size_bytes: i64,
}

/// A hint of a challenge, for a learner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HintView {
    /// Id.
    pub id: Uuid,
    /// Points it costs.
    pub cost: i32,
    /// Not unlocked by the caller (or their team).
    pub locked: bool,
    /// From when it can be unlocked (RFC 3339), while that is in the future.
    pub available_at: Option<String>,
    /// The text, once unlocked.
    pub body: Option<String>,
}

/// The caller's lab session of an instance challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstanceView {
    /// The latest session they started for it, if any (read it with the lab session routes).
    pub session_id: Option<Uuid>,
    /// Its state.
    pub state: Option<labs::session::SessionState>,
}

/// A challenge, for a participant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeDetail {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Category.
    pub category: Category,
    /// ChallengeDifficulty.
    pub difficulty: ChallengeDifficulty,
    /// Kind.
    pub kind: ChallengeKind,
    /// Tags.
    pub tags: Vec<String>,
    /// Author.
    pub author: String,
    /// What it is worth on the scoreboard now.
    pub value: i32,
    /// Scorers that solved it.
    pub solves: u32,
    /// The caller (or their team) solved it.
    pub solved_by_me: bool,
    /// Description.
    pub description: Vec<RichNode>,
    /// Language of `title` and `description`: the request's when the challenge is translated
    /// into it, else `uz`.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
    /// Files.
    pub attachments: Vec<AttachmentView>,
    /// Hints.
    pub hints: Vec<HintView>,
    /// `instance` challenges: the caller's lab session.
    pub instance: Option<InstanceView>,
}

/// An unlocked hint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HintBody {
    /// Id.
    pub id: Uuid,
    /// Points it cost.
    pub cost: i32,
    /// The text.
    pub body: String,
}

/// The lab session started for an instance challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstanceStarted {
    /// The session (`/api/v1/labs/sessions/{id}` and its other routes).
    pub session_id: Uuid,
}

/// A flag to check.
#[derive(Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubmitFlag {
    /// The flag (at most 512 characters).
    pub flag: String,
}

impl std::fmt::Debug for SubmitFlag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SubmitFlag(..)")
    }
}

/// The result of a try. A wrong flag is `{"correct": false}` and nothing else, whatever it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubmitResult {
    /// Whether the flag was right.
    pub correct: bool,
    /// Right: the points the scorer got.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points_awarded: Option<i32>,
    /// Right: whether it was the first solve of the challenge in the event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_blood: Option<bool>,
}

/// A row of the learners' scoreboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScoreRow {
    /// Place, from 1.
    pub rank: u32,
    /// Name; `null` for a participant whose profile is private (the caller always sees their
    /// own).
    pub name: Option<String>,
    /// Participant or team.
    pub kind: ScorerKind,
    /// Points.
    pub points: i64,
    /// Solved challenges.
    pub solves: u32,
    /// The latest solve (RFC 3339).
    pub last_solve_at: Option<String>,
    /// First solves of a challenge.
    pub first_bloods: u32,
    /// The caller's row (or their team's).
    pub is_me: bool,
}

/// The learners' scoreboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Scoreboard {
    /// The rows are as they were at `frozenAt`.
    pub frozen: bool,
    /// When the board froze (RFC 3339).
    pub frozen_at: Option<String>,
    /// Rows: by points, then by the earlier last solve.
    pub rows: Vec<ScoreRow>,
}

platform::string_enum! {
    /// What a nudge of the event stream says changed.
    pub enum StreamEventKind {
        /// The scoreboard: read it again.
        Scoreboard = "scoreboard",
        /// The event or its challenges: read the event again.
        Event = "event",
    }
}

/// One message of `GET /ctf/events/{slug}/stream`: what to read again, never the data itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StreamEvent {
    /// What changed.
    pub kind: StreamEventKind,
}

// --- the admin port ---------------------------------------------------------------------------

/// CTF administration, as the admin crate calls it. A change is made on the caller's connection
/// (the transaction that also writes the audit row); afterwards the caller sends
/// [`CtfAdmin::nudge`]. Refusals are `ApiError`s. Implemented by [`crate::CtfState`].
#[async_trait::async_trait]
pub trait CtfAdmin: Send + Sync + 'static {
    /// Every challenge, newest first.
    async fn challenges(&self) -> ApiResult<Vec<AdminChallengeSummary>>;
    /// One challenge.
    async fn challenge(&self, id: Uuid) -> ApiResult<AdminChallenge>;
    /// Creates a draft.
    async fn create_challenge(
        &self,
        conn: &mut PgConnection,
        by: Uuid,
        draft: ChallengeDraft,
    ) -> ApiResult<AdminChallenge>;
    /// Changes a challenge.
    async fn update_challenge(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: ChallengePatch,
    ) -> ApiResult<AdminChallenge>;
    /// Saves the Russian or English texts.
    async fn set_translation(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        locale: Locale,
        texts: ChallengeTranslation,
    ) -> ApiResult<AdminChallenge>;
    /// Replaces the hints.
    async fn set_hints(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        hints: Vec<HintDraft>,
    ) -> ApiResult<AdminChallenge>;
    /// Changes the status.
    async fn set_challenge_status(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        status: ChallengeStatus,
    ) -> ApiResult<AdminChallenge>;
    /// Stores a file of a challenge (at most 20 MiB).
    async fn add_attachment(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        name: &str,
        bytes: axum::body::Bytes,
    ) -> ApiResult<AdminAttachment>;
    /// Removes a file.
    async fn remove_attachment(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        attachment: Uuid,
    ) -> ApiResult<AdminAttachment>;
    /// What a learner would get, in `locale`.
    async fn preview(&self, id: Uuid, locale: Locale) -> ApiResult<ChallengeDetail>;
    /// Validates a challenge's YAML without saving.
    async fn validate_import(&self, source: &str) -> ApiResult<labs::app::TemplateValidation>;
    /// Imports a challenge from YAML: creates it, or replaces the one with its slug. Invalid YAML
    /// comes back as `Ok(Err(validation))`; the `bool` says whether it was created.
    async fn import(
        &self,
        conn: &mut PgConnection,
        by: Uuid,
        source: &str,
    ) -> ApiResult<Result<(AdminChallenge, bool), labs::app::TemplateValidation>>;
    /// A challenge as YAML.
    async fn export(&self, id: Uuid) -> ApiResult<ChallengeExport>;
    /// The YAML format as JSON Schema.
    fn challenge_schema(&self) -> &'static serde_json::Value;

    /// Every event, newest first.
    async fn events(&self) -> ApiResult<Vec<AdminEvent>>;
    /// One event.
    async fn event(&self, id: Uuid) -> ApiResult<AdminEvent>;
    /// Creates a draft.
    async fn create_event(
        &self,
        conn: &mut PgConnection,
        by: Uuid,
        draft: EventDraft,
    ) -> ApiResult<AdminEvent>;
    /// Changes an event.
    async fn update_event(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: EventPatch,
    ) -> ApiResult<AdminEvent>;
    /// Replaces the ordered challenges.
    async fn set_event_challenges(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        challenges: Vec<Uuid>,
    ) -> ApiResult<AdminEvent>;
    /// Publishes (`true`) or, before the start, makes it a draft again (`false`).
    async fn set_published(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        published: bool,
    ) -> ApiResult<AdminEvent>;
    /// Makes a new invite code (the old one stops working).
    async fn new_invite_code(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<InviteCode>;
    /// Hides or shows a challenge.
    async fn hide_challenge(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        challenge: Uuid,
        hidden: bool,
    ) -> ApiResult<AdminEvent>;
    /// Adds a hint to a challenge of this event only.
    async fn add_event_hint(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        challenge: Uuid,
        hint: HintDraft,
    ) -> ApiResult<AdminHint>;
    /// Moves the end later.
    async fn extend(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        ends_at: &str,
    ) -> ApiResult<AdminEvent>;
    /// Disqualifies a participant or a team.
    async fn disqualify(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        whom: Disqualify,
    ) -> ApiResult<()>;
    /// Reinstates a participant or a team.
    async fn reinstate(&self, conn: &mut PgConnection, id: Uuid, whom: Reinstate) -> ApiResult<()>;
    /// Opens or closes write-ups.
    async fn set_writeups(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        open: bool,
    ) -> ApiResult<AdminEvent>;
    /// The monitor.
    async fn monitor(&self, id: Uuid) -> ApiResult<Monitor>;
    /// The full scoreboard (never frozen).
    async fn scoreboard(&self, id: Uuid) -> ApiResult<AdminScoreboard>;
    /// The submission log, newest first.
    async fn submissions(
        &self,
        id: Uuid,
        before: Option<Uuid>,
        limit: u32,
    ) -> ApiResult<Page<SubmissionView>>;
    /// Tells the event's streams what changed. Call it after the change has committed.
    async fn nudge(&self, event: Uuid, kind: StreamEventKind);
}
