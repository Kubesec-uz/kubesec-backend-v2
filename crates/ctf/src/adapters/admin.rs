//! CTF administration ([`CtfAdmin`], step 20 contract 3.9 and 3.10) over the same storage as the
//! learners' routes. The admin crate's routes call it inside the transaction that writes their
//! audit row. A flag arrives here in plain once, is hashed or sealed, and is dropped.

use std::collections::{HashMap, HashSet};

use axum::body::Bytes;
use labs::app::{TemplateError, TemplateValidation};
use platform::error::{ApiError, ApiResult};
use platform::i18n::Locale;
use platform::pagination::Page;
use platform::time_fmt::{parse_rfc3339, rfc3339};
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::db::{self, AttachmentRow, ChallengeRow, ChallengeWrite, EventRow, EventWrite, HintRow};
use super::learner::regex_context;
use super::state::{
    BoardData, CtfState, DetailContext, challenge_not_found, event_not_found, name_of, nodes,
    parsed, state_of,
};
use crate::app::{
    AdminAttachment, AdminChallenge, AdminChallengeSummary, AdminEvent, AdminEventChallenge,
    AdminHint, AdminScoreRow, AdminScoreboard, ChallengeDetail, ChallengeDraft, ChallengeExport,
    ChallengePatch, ChallengeTranslation, CtfAdmin, Disqualify, EventDraft, EventPatch, HintDraft,
    IncidentView, InviteCode, Monitor, MonitorChallenge, Reinstate, StreamEventKind,
    SubmissionView, TranslationView,
};
use crate::domain::{
    ChallengeKind, ChallengeStatus, EventAccess, EventMode, FlagKind, RichNode, Scoring,
    clean_description, is_slug,
};
use crate::flags::{self, MAX_FLAG_CHARS};
use crate::texts;
use crate::yaml::{self, ChallengeFile, FileAttachment, FileFlag, FileHint, FileTranslation};

/// Largest attachment, in bytes (20 MiB).
pub const MAX_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;
const MAX_ATTACHMENT_MIB: i64 = 20;
const MAX_ATTACHMENTS: usize = 20;
const MAX_HINTS: usize = 10;
const MAX_TAGS: usize = 10;
const MAX_EVENT_CHALLENGES: usize = 100;
const TITLE_MAX: usize = 200;
const HINT_MAX: usize = 2000;
const POINTS_MAX: i32 = 100_000;
const DECAY_MAX: i32 = 10_000;
const DEFAULT_DECAY: i32 = 10;
const INVITE_CODE_LEN: usize = 10;

/// A flag as it reaches storage: typed by an administrator, or in the stored form an export
/// wrote.
enum FlagSource {
    Typed {
        kind: FlagKind,
        value: Option<SecretString>,
        case_sensitive: bool,
        trim: bool,
    },
    Hash {
        hash: String,
        case_sensitive: bool,
        trim: bool,
    },
    Sealed {
        sealed: Vec<u8>,
        case_sensitive: bool,
        trim: bool,
    },
}

fn field(name: &str, code: &str, message: platform::text::Msg) -> ApiError {
    ApiError::field(name, code, message)
}

fn slug(value: &str) -> ApiResult<String> {
    let value = value.trim();
    if !is_slug(value) || value == "competitions" {
        return Err(field("slug", "slug", texts::slug_invalid()));
    }
    Ok(value.to_owned())
}

fn optional(name: &str, value: Option<&str>, max: usize) -> ApiResult<Option<String>> {
    match value {
        Some(value) => {
            Ok(Some(platform::input::optional_text(name, value, max)?).filter(|v| !v.is_empty()))
        }
        None => Ok(None),
    }
}

fn scoring(
    scoring: Scoring,
    points: i32,
    min_points: Option<i32>,
    decay: Option<i32>,
) -> ApiResult<(i32, i32, i32)> {
    let points = platform::input::range("points", points, 1, POINTS_MAX)?;
    let decay = platform::input::range("decay", decay.unwrap_or(DEFAULT_DECAY), 1, DECAY_MAX)?;
    let min = match scoring {
        Scoring::Static => points,
        Scoring::Dynamic => min_points.unwrap_or(points),
    };
    if !(1..=points).contains(&min) {
        return Err(field("minPoints", "range", texts::min_points_range()));
    }
    Ok((points, min, decay))
}

fn description(name: &str, nodes: Vec<RichNode>) -> ApiResult<serde_json::Value> {
    Ok(serde_json::to_value(clean_description(name, nodes)?).map_err(anyhow::Error::from)?)
}

fn time_field(name: &str, value: &str) -> ApiResult<OffsetDateTime> {
    parse_rfc3339(value)
        .map(|at| at.to_offset(time::UtcOffset::UTC))
        .ok_or_else(|| field(name, "time", texts::time_invalid()))
}

fn flag_set(row: &ChallengeRow) -> bool {
    match row.flag_kind.as_str() {
        "static" => row.flag_hash.is_some(),
        "regex" => row.flag_regex_sealed.is_some(),
        _ => true,
    }
}

fn admin_hint(hint: &HintRow) -> AdminHint {
    AdminHint {
        id: hint.id,
        cost: hint.cost,
        unlock_after_minutes: hint.unlock_after_minutes,
        body: hint.body.clone(),
        body_ru: hint.body_ru.clone(),
        body_en: hint.body_en.clone(),
    }
}

fn admin_attachment(row: &AttachmentRow) -> AdminAttachment {
    AdminAttachment {
        id: row.id,
        name: row.name.clone(),
        content_type: row.content_type.clone(),
        size_bytes: row.size_bytes,
        sha256: row.sha256.clone(),
    }
}

/// A hint as stored: the texts checked, the id it keeps or gets.
fn hint_row(index: usize, challenge: Uuid, draft: &HintDraft) -> ApiResult<HintRow> {
    let at = |name: &str| format!("hints[{index}].{name}");
    Ok(HintRow {
        id: draft.id.unwrap_or_else(Uuid::now_v7),
        challenge_id: challenge,
        cost: platform::input::range(&at("cost"), draft.cost, 0, POINTS_MAX)?,
        unlock_after_minutes: draft
            .unlock_after_minutes
            .map(|minutes| {
                platform::input::range(&at("unlockAfterMinutes"), minutes, 0, POINTS_MAX)
            })
            .transpose()?,
        body: platform::input::text(&at("body"), &draft.body, HINT_MAX)?,
        body_ru: optional(&at("bodyRu"), draft.body_ru.as_deref(), HINT_MAX)?,
        body_en: optional(&at("bodyEn"), draft.body_en.as_deref(), HINT_MAX)?,
        added_at: None,
    })
}

async fn admin_challenge(conn: &mut PgConnection, id: Uuid) -> ApiResult<AdminChallenge> {
    let row = db::challenge(conn, id)
        .await?
        .ok_or_else(challenge_not_found)?;
    let translations = db::translations(conn, id)
        .await?
        .into_iter()
        .map(|t| {
            Ok(TranslationView {
                locale: parsed(&t.locale)?,
                title: t.title,
                description: nodes(&t.description)?,
                updated_at: rfc3339(t.updated_at),
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let hints = db::hints(conn, id).await?.iter().map(admin_hint).collect();
    let attachments = db::attachments(conn, id)
        .await?
        .iter()
        .map(admin_attachment)
        .collect();
    Ok(AdminChallenge {
        id: row.id,
        slug: row.slug.clone(),
        kind: parsed(&row.kind)?,
        category: parsed(&row.category)?,
        difficulty: parsed(&row.difficulty)?,
        status: parsed(&row.status)?,
        author: row.author.clone(),
        tags: row.tags.clone(),
        title: row.title.clone(),
        description: nodes(&row.description)?,
        scoring: parsed(&row.scoring)?,
        points: row.points,
        min_points: row.min_points,
        decay: row.decay,
        flag_kind: parsed(&row.flag_kind)?,
        flag_set: flag_set(&row),
        flag_case_sensitive: row.flag_case_sensitive,
        flag_trim: row.flag_trim,
        template_id: row.template_id.clone(),
        translations,
        hints,
        attachments,
        created_at: rfc3339(row.created_at),
        updated_at: rfc3339(row.updated_at),
    })
}

async fn admin_event(
    conn: &mut PgConnection,
    row: &EventRow,
    participants: i64,
) -> ApiResult<AdminEvent> {
    let challenges = db::event_challenges(conn, row.id)
        .await?
        .into_iter()
        .map(|c| {
            Ok(AdminEventChallenge {
                id: c.id,
                slug: c.slug,
                title: c.title,
                category: parsed(&c.category)?,
                difficulty: parsed(&c.difficulty)?,
                status: parsed(&c.status)?,
                hidden: c.hidden,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    Ok(AdminEvent {
        id: row.id,
        slug: row.slug.clone(),
        title: row.title.clone(),
        title_ru: row.title_ru.clone(),
        title_en: row.title_en.clone(),
        description: row.description.as_ref().map(nodes).transpose()?,
        starts_at: rfc3339(row.starts_at),
        ends_at: rfc3339(row.ends_at),
        freeze_at: row.freeze_at.map(rfc3339),
        access: parsed(&row.access)?,
        class_id: row.class_id,
        invite_code_set: row.invite_code_hash.is_some(),
        mode: parsed(&row.mode)?,
        max_team_size: row.max_team_size,
        state: state_of(row),
        published_at: row.published_at.map(rfc3339),
        writeups_open: row.writeups_open,
        scoreboard_revealed: row.scoreboard_revealed,
        challenges,
        participants: u32::try_from(participants).unwrap_or(0),
        created_at: rfc3339(row.created_at),
        updated_at: rfc3339(row.updated_at),
    })
}

/// The event `id` after a change, as the admin routes answer.
async fn fresh_event(conn: &mut PgConnection, id: Uuid) -> ApiResult<AdminEvent> {
    let row = db::event(conn, id).await?.ok_or_else(event_not_found)?;
    let participants = i64::try_from(db::participants(conn, id).await?.len()).unwrap_or(0);
    admin_event(conn, &row, participants).await
}

async fn locked_event(conn: &mut PgConnection, id: Uuid) -> ApiResult<EventRow> {
    db::event_for_update(conn, id)
        .await?
        .ok_or_else(event_not_found)
}

/// A published event whose start has passed: its shape can no longer change.
fn has_started(event: &EventRow) -> bool {
    state_of(event).has_started()
}

fn started() -> ApiError {
    ApiError::Conflict(texts::event_started()).with_code("ctf-event-started")
}

/// The times, the access and the mode of an event, checked together.
fn check_event(w: &EventWrite) -> ApiResult<()> {
    if w.ends_at <= w.starts_at {
        return Err(field("endsAt", "range", texts::ends_before_start()));
    }
    if w.freeze_at
        .is_some_and(|freeze| freeze <= w.starts_at || freeze >= w.ends_at)
    {
        return Err(field("freezeAt", "range", texts::freeze_outside()));
    }
    if w.access == EventAccess::Class.as_str() && w.class_id.is_none() {
        return Err(field("classId", "required", texts::class_required()));
    }
    let teams = w.mode == EventMode::Teams.as_str();
    let size_fits = match w.max_team_size {
        Some(size) => teams && (2..=20).contains(&size),
        None => !teams,
    };
    if !size_fits {
        return Err(field("maxTeamSize", "range", texts::team_size_invalid()));
    }
    Ok(())
}

impl CtfState {
    /// Puts a flag into `w`: a typed value hashed or sealed for the challenge `id`.
    async fn put_flag(
        &self,
        id: Uuid,
        w: &mut ChallengeWrite,
        source: FlagSource,
    ) -> ApiResult<()> {
        match source {
            FlagSource::Typed {
                kind,
                value,
                case_sensitive,
                trim,
            } => {
                w.flag_kind = kind.as_str().to_owned();
                w.flag_case_sensitive = case_sensitive;
                w.flag_trim = trim;
                w.flag_hash = None;
                w.flag_regex_sealed = None;
                let typed = value.as_ref().map(|value| value.expose_secret());
                let required = || field("flag.value", "required", texts::flag_value_required());
                match kind {
                    FlagKind::Static => {
                        let key = self.keys()?.current();
                        let value = typed.ok_or_else(required)?;
                        let normalised = flags::normalise(value, case_sensitive, trim);
                        let length = normalised.chars().count();
                        if length == 0 || length > MAX_FLAG_CHARS {
                            return Err(field(
                                "flag.value",
                                "length",
                                platform::texts::length_between(1, MAX_FLAG_CHARS),
                            ));
                        }
                        w.flag_hash = Some(key.value_hash(id, &normalised));
                    }
                    FlagKind::Regex => {
                        let pattern = typed.ok_or_else(required)?;
                        let sealer = self.ports.sealer.as_ref().ok_or_else(|| {
                            field("flag.kind", "sealer", texts::regex_needs_sealer())
                        })?;
                        flags::compile_regex(pattern, case_sensitive).map_err(|reason| {
                            field("flag.value", "regex", texts::regex_invalid(reason))
                        })?;
                        let sealed = sealer
                            .seal(&SecretString::from(pattern.to_owned()), &regex_context(id))
                            .await?;
                        w.flag_regex_sealed = Some(sealed.0.into_bytes());
                    }
                    FlagKind::Dynamic => {
                        self.keys()?;
                        if typed.is_some() {
                            return Err(field("flag.value", "unused", texts::flag_value_unused()));
                        }
                    }
                }
            }
            FlagSource::Hash {
                hash,
                case_sensitive,
                trim,
            } => {
                w.flag_kind = FlagKind::Static.as_str().to_owned();
                w.flag_hash = Some(hash);
                w.flag_regex_sealed = None;
                w.flag_case_sensitive = case_sensitive;
                w.flag_trim = trim;
            }
            FlagSource::Sealed {
                sealed,
                case_sensitive,
                trim,
            } => {
                w.flag_kind = FlagKind::Regex.as_str().to_owned();
                w.flag_hash = None;
                w.flag_regex_sealed = Some(sealed);
                w.flag_case_sensitive = case_sensitive;
                w.flag_trim = trim;
            }
        }
        Ok(())
    }

    /// The kind, the flag and the lab template of a challenge fit together, and the template
    /// (when the labs are wired) exists and, for a dynamic flag, places the seed `flag`.
    /// `publishing`: the template must have a published version.
    async fn check_shape(&self, w: &mut ChallengeWrite, publishing: bool) -> ApiResult<()> {
        let instance = w.kind == ChallengeKind::Instance.as_str();
        if !instance {
            w.template_id = None;
            if w.flag_kind == FlagKind::Dynamic.as_str() {
                return Err(field("flag.kind", "kind", texts::dynamic_needs_instance()));
            }
            return Ok(());
        }
        let Some(template) = w.template_id.clone() else {
            return Err(field("templateId", "required", texts::template_required()));
        };
        let Some(labs) = &self.ports.labs else {
            return Ok(());
        };
        let Some(facts) = labs.template(&template).await? else {
            return Err(field(
                "templateId",
                "template",
                texts::template_missing(&template),
            ));
        };
        if w.flag_kind == FlagKind::Dynamic.as_str() {
            let has = |names: &[String]| names.iter().any(|name| name == "flag");
            if !has(&facts.seeds) || !has(&facts.setup_uses) {
                return Err(field(
                    "templateId",
                    "template",
                    texts::template_needs_flag(&template),
                ));
            }
        }
        if publishing && !facts.published {
            return Err(field(
                "templateId",
                "template",
                texts::template_unpublished(&template),
            ));
        }
        Ok(())
    }

    /// A new challenge's columns from a draft (the flag comes after, it needs the id).
    fn draft_columns(draft: &ChallengeDraft) -> ApiResult<ChallengeWrite> {
        let (points, min_points, decay) =
            scoring(draft.scoring, draft.points, draft.min_points, draft.decay)?;
        let instance = draft.kind == ChallengeKind::Instance;
        Ok(ChallengeWrite {
            slug: slug(&draft.slug)?,
            kind: draft.kind.as_str().to_owned(),
            category: draft.category.as_str().to_owned(),
            difficulty: draft.difficulty.as_str().to_owned(),
            author: platform::input::optional_text(
                "author",
                draft.author.as_deref().unwrap_or_default(),
                80,
            )?,
            tags: platform::input::texts("tags", &draft.tags, MAX_TAGS, 30)?,
            title: platform::input::text("title", &draft.title, TITLE_MAX)?,
            description: description("/description", draft.description.clone())?,
            scoring: draft.scoring.as_str().to_owned(),
            points,
            min_points,
            decay,
            // Until a flag is set: a dynamic one for an instance, else a static one without a
            // value (the challenge cannot be published).
            flag_kind: if instance {
                FlagKind::Dynamic
            } else {
                FlagKind::Static
            }
            .as_str()
            .to_owned(),
            flag_hash: None,
            flag_regex_sealed: None,
            flag_case_sensitive: true,
            flag_trim: true,
            template_id: optional("templateId", draft.template_id.as_deref(), 80)?,
        })
    }

    async fn insert(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        by: Uuid,
        mut w: ChallengeWrite,
        flag: Option<FlagSource>,
    ) -> ApiResult<()> {
        if let Some(flag) = flag {
            self.put_flag(id, &mut w, flag).await?;
        }
        self.check_shape(&mut w, false).await?;
        match db::insert_challenge(conn, id, by, &w).await {
            Ok(()) => Ok(()),
            Err(error) if platform::input::violated_unique(&error).is_some() => {
                Err(ApiError::Conflict(texts::slug_taken()).with_code("ctf-slug-taken"))
            }
            Err(error) => Err(error.into()),
        }
    }

    /// The names of users, for an administrator.
    async fn admin_names(&self, ids: &[Uuid]) -> ApiResult<HashMap<Uuid, (String, bool)>> {
        Ok(self.names(ids).await?)
    }

    /// The challenge as a file: the flag in its stored form only.
    async fn file_of(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<ChallengeFile> {
        use base64::Engine as _;
        let row = db::challenge(conn, id)
            .await?
            .ok_or_else(challenge_not_found)?;
        let kind: FlagKind = parsed(&row.flag_kind)?;
        let flag = FileFlag {
            kind,
            value: None,
            hash: row.flag_hash.clone().filter(|_| kind == FlagKind::Static),
            sealed: row
                .flag_regex_sealed
                .as_ref()
                .filter(|_| kind == FlagKind::Regex)
                .map(|sealed| base64::engine::general_purpose::STANDARD.encode(sealed)),
            case_sensitive: Some(row.flag_case_sensitive),
            trim: Some(row.flag_trim),
        };
        let translations = db::translations(conn, id)
            .await?
            .into_iter()
            .map(|t| {
                Ok((
                    t.locale,
                    FileTranslation {
                        title: t.title,
                        description: nodes(&t.description)?,
                    },
                ))
            })
            .collect::<anyhow::Result<_>>()?;
        let hints = db::hints(conn, id)
            .await?
            .into_iter()
            .map(|hint| FileHint {
                id: Some(hint.id),
                cost: hint.cost,
                unlock_after_minutes: hint.unlock_after_minutes,
                body: hint.body,
                body_ru: hint.body_ru,
                body_en: hint.body_en,
            })
            .collect();
        let attachments = db::attachments(conn, id)
            .await?
            .into_iter()
            .map(|a| FileAttachment {
                name: a.name,
                sha256: a.sha256,
            })
            .collect();
        let scoring: Scoring = parsed(&row.scoring)?;
        let dynamic = scoring == Scoring::Dynamic;
        Ok(ChallengeFile {
            id: Some(row.id),
            slug: row.slug.clone(),
            kind: parsed(&row.kind)?,
            category: parsed(&row.category)?,
            difficulty: parsed(&row.difficulty)?,
            author: row.author.clone(),
            tags: row.tags.clone(),
            title: row.title.clone(),
            description: nodes(&row.description)?,
            translations,
            scoring,
            points: row.points,
            min_points: dynamic.then_some(row.min_points),
            decay: dynamic.then_some(row.decay),
            // A flag that is not set yet is not written (a static one without its hash).
            flag: flag_set(&row).then_some(flag),
            template: row.template_id.clone(),
            hints,
            attachments,
        })
    }

    /// The lab template of a file, checked like a saved challenge's; its errors at `/template`.
    async fn file_template_errors(&self, parsed: &yaml::Parsed) -> ApiResult<Vec<TemplateError>> {
        let file = &parsed.file;
        let mut w = Self::draft_columns(&file_draft(file))?;
        // Without a flag in the file the challenge keeps its own (checked when it is saved).
        w.flag_kind = file
            .flag
            .as_ref()
            .map_or(FlagKind::Static, |flag| flag.kind)
            .as_str()
            .to_owned();
        if file.flag.is_none() && file.kind == ChallengeKind::Static {
            w.template_id = None;
        }
        Ok(match self.check_shape(&mut w, false).await {
            Ok(()) => Vec::new(),
            Err(ApiError::Validation(fields)) => fields
                .iter()
                .map(|f| {
                    parsed
                        .positions
                        .error("/template", f.message.render(Locale::En))
                })
                .collect(),
            Err(other) => return Err(other),
        })
    }
}

fn file_draft(file: &ChallengeFile) -> ChallengeDraft {
    ChallengeDraft {
        slug: file.slug.clone(),
        kind: file.kind,
        category: file.category,
        difficulty: file.difficulty,
        author: Some(file.author.clone()),
        tags: file.tags.clone(),
        title: file.title.clone(),
        description: file.description.clone(),
        scoring: file.scoring,
        points: file.points,
        min_points: file.min_points,
        decay: file.decay,
        flag: None,
        template_id: file.template.clone(),
    }
}

fn file_flag(flag: &FileFlag) -> ApiResult<FlagSource> {
    use base64::Engine as _;
    let (case_sensitive, trim) = (
        flag.case_sensitive.unwrap_or(true),
        flag.trim.unwrap_or(true),
    );
    Ok(if let Some(hash) = &flag.hash {
        FlagSource::Hash {
            hash: hash.clone(),
            case_sensitive,
            trim,
        }
    } else if let Some(sealed) = &flag.sealed {
        FlagSource::Sealed {
            sealed: base64::engine::general_purpose::STANDARD
                .decode(sealed)
                .map_err(|_| field("flag.sealed", "base64", platform::texts::invalid_value()))?,
            case_sensitive,
            trim,
        }
    } else {
        FlagSource::Typed {
            kind: flag.kind,
            value: flag.value.clone().map(SecretString::from),
            case_sensitive,
            trim,
        }
    })
}

fn invalid(errors: Vec<TemplateError>) -> TemplateValidation {
    TemplateValidation {
        valid: false,
        errors,
        objects: None,
    }
}

#[async_trait::async_trait]
impl CtfAdmin for CtfState {
    async fn challenges(&self) -> ApiResult<Vec<AdminChallengeSummary>> {
        let mut conn = self.pool.acquire().await?;
        let rows = db::challenges(&mut conn).await?;
        let mut locales: HashMap<Uuid, Vec<Locale>> = HashMap::new();
        for (challenge, locale) in db::translated_locales(&mut conn).await? {
            locales.entry(challenge).or_default().push(parsed(&locale)?);
        }
        let events: HashMap<Uuid, i64> = db::event_counts(&mut conn).await?.into_iter().collect();
        rows.iter()
            .map(|row| {
                Ok(AdminChallengeSummary {
                    id: row.id,
                    slug: row.slug.clone(),
                    title: row.title.clone(),
                    kind: parsed(&row.kind)?,
                    category: parsed(&row.category)?,
                    difficulty: parsed(&row.difficulty)?,
                    status: parsed(&row.status)?,
                    scoring: parsed(&row.scoring)?,
                    points: row.points,
                    flag_kind: parsed(&row.flag_kind)?,
                    flag_set: flag_set(row),
                    translations: locales.get(&row.id).cloned().unwrap_or_default(),
                    events: u32::try_from(events.get(&row.id).copied().unwrap_or(0)).unwrap_or(0),
                    updated_at: rfc3339(row.updated_at),
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()
            .map_err(ApiError::from)
    }

    async fn challenge(&self, id: Uuid) -> ApiResult<AdminChallenge> {
        let mut conn = self.pool.acquire().await?;
        admin_challenge(&mut conn, id).await
    }

    async fn create_challenge(
        &self,
        conn: &mut PgConnection,
        by: Uuid,
        draft: ChallengeDraft,
    ) -> ApiResult<AdminChallenge> {
        let w = Self::draft_columns(&draft)?;
        let flag = draft.flag.map(|flag| FlagSource::Typed {
            kind: flag.kind,
            value: flag.value.map(SecretString::from),
            case_sensitive: flag.case_sensitive.unwrap_or(true),
            trim: flag.trim.unwrap_or(true),
        });
        let id = Uuid::now_v7();
        self.insert(conn, id, by, w, flag).await?;
        admin_challenge(conn, id).await
    }

    async fn update_challenge(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: ChallengePatch,
    ) -> ApiResult<AdminChallenge> {
        let row = db::challenge_for_update(conn, id)
            .await?
            .ok_or_else(challenge_not_found)?;
        let mut w = ChallengeWrite::from(&row);
        if let Some(kind) = patch.kind {
            w.kind = kind.as_str().to_owned();
        }
        if let Some(category) = patch.category {
            w.category = category.as_str().to_owned();
        }
        if let Some(difficulty) = patch.difficulty {
            w.difficulty = difficulty.as_str().to_owned();
        }
        if let Some(author) = &patch.author {
            w.author = platform::input::optional_text("author", author, 80)?;
        }
        if let Some(tags) = &patch.tags {
            w.tags = platform::input::texts("tags", tags, MAX_TAGS, 30)?;
        }
        if let Some(title) = &patch.title {
            w.title = platform::input::text("title", title, TITLE_MAX)?;
        }
        if let Some(nodes) = patch.description {
            w.description = description("/description", nodes)?;
        }
        if let Some(template) = &patch.template_id {
            w.template_id = optional("templateId", template.as_deref(), 80)?;
        }
        let kind: Scoring = match patch.scoring {
            Some(scoring) => scoring,
            None => parsed(&row.scoring)?,
        };
        let (points, min_points, decay) = scoring(
            kind,
            patch.points.unwrap_or(row.points),
            patch.min_points.or(Some(row.min_points)).filter(|min| {
                // A lower `points` without a new minimum takes the minimum down with it.
                patch.min_points.is_some() || *min <= patch.points.unwrap_or(row.points)
            }),
            patch.decay.or(Some(row.decay)),
        )?;
        w.scoring = kind.as_str().to_owned();
        (w.points, w.min_points, w.decay) = (points, min_points, decay);
        if let Some(flag) = patch.flag {
            let source = FlagSource::Typed {
                kind: flag.kind,
                value: flag.value.map(SecretString::from),
                case_sensitive: flag.case_sensitive.unwrap_or(true),
                trim: flag.trim.unwrap_or(true),
            };
            self.put_flag(id, &mut w, source).await?;
        }
        self.check_shape(&mut w, row.status == ChallengeStatus::Published.as_str())
            .await?;
        db::update_challenge(conn, id, &w).await?;
        admin_challenge(conn, id).await
    }

    async fn set_translation(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        locale: Locale,
        translation: ChallengeTranslation,
    ) -> ApiResult<AdminChallenge> {
        if locale == Locale::Uz {
            return Err(ApiError::not_found(platform::texts::resource_not_found()));
        }
        db::challenge_for_update(conn, id)
            .await?
            .ok_or_else(challenge_not_found)?;
        let title = platform::input::text("title", &translation.title, TITLE_MAX)?;
        let nodes = description("/description", translation.description)?;
        db::upsert_translation(conn, id, locale.as_str(), &title, &nodes).await?;
        admin_challenge(conn, id).await
    }

    async fn set_hints(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        hints: Vec<HintDraft>,
    ) -> ApiResult<AdminChallenge> {
        db::challenge_for_update(conn, id)
            .await?
            .ok_or_else(challenge_not_found)?;
        if hints.len() > MAX_HINTS {
            return Err(field(
                "hints",
                "length",
                platform::texts::at_most_items(MAX_HINTS),
            ));
        }
        let known: HashSet<Uuid> = db::hints(conn, id).await?.iter().map(|h| h.id).collect();
        let mut seen = HashSet::new();
        let mut rows = Vec::with_capacity(hints.len());
        for (index, draft) in hints.iter().enumerate() {
            if let Some(kept) = draft.id
                && (!known.contains(&kept) || !seen.insert(kept))
            {
                return Err(field(
                    &format!("hints[{index}].id"),
                    "unknown",
                    texts::hint_unknown(),
                ));
            }
            rows.push(hint_row(index, id, draft)?);
        }
        db::replace_hints(conn, id, &rows).await?;
        admin_challenge(conn, id).await
    }

    async fn set_challenge_status(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        status: ChallengeStatus,
    ) -> ApiResult<AdminChallenge> {
        let row = db::challenge_for_update(conn, id)
            .await?
            .ok_or_else(challenge_not_found)?;
        if status == ChallengeStatus::Published {
            if !flag_set(&row) {
                return Err(
                    ApiError::Unprocessable(texts::flag_missing()).with_code("ctf-flag-missing")
                );
            }
            self.keys()?;
            self.check_shape(&mut ChallengeWrite::from(&row), true)
                .await?;
        }
        db::set_challenge_status(conn, id, status.as_str()).await?;
        admin_challenge(conn, id).await
    }

    async fn add_attachment(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        name: &str,
        bytes: Bytes,
    ) -> ApiResult<AdminAttachment> {
        let store = self.objects()?;
        db::challenge_for_update(conn, id)
            .await?
            .ok_or_else(challenge_not_found)?;
        let name = name.trim();
        let bad_name = name.is_empty()
            || name.chars().count() > 120
            || name == "."
            || name == ".."
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | '"' | '\0'));
        if bad_name {
            return Err(field("name", "name", texts::attachment_name()));
        }
        if bytes.len() > MAX_ATTACHMENT_BYTES {
            return Err(ApiError::PayloadTooLarge(texts::attachment_size(
                MAX_ATTACHMENT_MIB,
            )));
        }
        if bytes.is_empty() {
            return Err(field(
                "body",
                "size",
                texts::attachment_size(MAX_ATTACHMENT_MIB),
            ));
        }
        if db::attachments(conn, id).await?.len() >= MAX_ATTACHMENTS {
            return Err(field(
                "body",
                "length",
                platform::texts::at_most_items(MAX_ATTACHMENTS),
            ));
        }
        let attachment = Uuid::now_v7();
        let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &bytes);
        let row = AttachmentRow {
            id: attachment,
            challenge_id: id,
            name: name.to_owned(),
            // Learners only ever download it; what it claims to be is never trusted.
            content_type: "application/octet-stream".to_owned(),
            size_bytes: i64::try_from(bytes.len()).unwrap_or(i64::MAX),
            object_key: format!("ctf/{id}/{attachment}"),
            sha256: hex::encode(digest.as_ref()),
        };
        match db::insert_attachment(conn, &row).await {
            Ok(()) => {}
            Err(error) if platform::input::violated_unique(&error).is_some() => {
                return Err(ApiError::Conflict(texts::attachment_exists())
                    .with_code("ctf-attachment-exists"));
            }
            Err(error) => return Err(error.into()),
        }
        store
            .put(&row.object_key, &row.content_type, bytes)
            .await
            .map_err(anyhow::Error::from)?;
        Ok(admin_attachment(&row))
    }

    async fn remove_attachment(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        attachment: Uuid,
    ) -> ApiResult<AdminAttachment> {
        let store = self.objects()?;
        let row = db::delete_attachment(conn, id, attachment)
            .await?
            .ok_or_else(|| ApiError::not_found(texts::attachment_not_found()))?;
        // The row decides what exists; a file that could not be deleted is only unused bytes.
        if let Err(error) = store.delete(&row.object_key).await {
            tracing::warn!(key = %row.object_key, %error, "ctf: attachment object not deleted");
        }
        Ok(admin_attachment(&row))
    }

    async fn preview(&self, id: Uuid, locale: Locale) -> ApiResult<ChallengeDetail> {
        let mut conn = self.pool.acquire().await?;
        let row = db::challenge(&mut conn, id)
            .await?
            .ok_or_else(challenge_not_found)?;
        let context = DetailContext {
            scene: None,
            user: None,
        };
        self.challenge_detail(&mut conn, &row, context, locale)
            .await
    }

    async fn validate_import(&self, source: &str) -> ApiResult<TemplateValidation> {
        let parsed = match yaml::parse(source) {
            Ok(parsed) => parsed,
            Err(errors) => return Ok(invalid(errors)),
        };
        let errors = self.file_template_errors(&parsed).await?;
        Ok(TemplateValidation {
            valid: errors.is_empty(),
            errors,
            objects: None,
        })
    }

    async fn import(
        &self,
        conn: &mut PgConnection,
        by: Uuid,
        source: &str,
    ) -> ApiResult<Result<(AdminChallenge, bool), TemplateValidation>> {
        let parsed = match yaml::parse(source) {
            Ok(parsed) => parsed,
            Err(errors) => return Ok(Err(invalid(errors))),
        };
        let errors = self.file_template_errors(&parsed).await?;
        if !errors.is_empty() {
            return Ok(Err(invalid(errors)));
        }
        let file = parsed.file;
        let mut w = Self::draft_columns(&file_draft(&file))?;
        let flag = file.flag.as_ref().map(file_flag).transpose()?;
        // The file's id names the challenge; without one, its slug does.
        let existing = match file.id {
            Some(id) => db::challenge_for_update(conn, id).await?,
            None => db::challenge_by_slug(conn, &file.slug).await?,
        };
        let (id, created) = match existing {
            Some(row) => {
                match flag {
                    Some(flag) => self.put_flag(row.id, &mut w, flag).await?,
                    // No flag in the file: the challenge keeps the one it has.
                    None => {
                        w.flag_kind.clone_from(&row.flag_kind);
                        w.flag_hash.clone_from(&row.flag_hash);
                        w.flag_regex_sealed.clone_from(&row.flag_regex_sealed);
                        w.flag_case_sensitive = row.flag_case_sensitive;
                        w.flag_trim = row.flag_trim;
                    }
                }
                self.check_shape(&mut w, row.status == ChallengeStatus::Published.as_str())
                    .await?;
                if w.slug != row.slug {
                    return Err(ApiError::Conflict(texts::slug_taken()).with_code("ctf-slug-taken"));
                }
                db::update_challenge(conn, row.id, &w).await?;
                (row.id, false)
            }
            None => {
                let id = file.id.unwrap_or_else(Uuid::now_v7);
                self.insert(conn, id, by, w, flag).await?;
                (id, true)
            }
        };
        db::delete_translations(conn, id).await?;
        for (locale, translation) in file.translations {
            let title = platform::input::text("title", &translation.title, TITLE_MAX)?;
            let nodes = description("/description", translation.description)?;
            db::upsert_translation(conn, id, &locale, &title, &nodes).await?;
        }
        let known: HashSet<Uuid> = db::hints(conn, id).await?.iter().map(|h| h.id).collect();
        let hints = file
            .hints
            .iter()
            .enumerate()
            .map(|(index, hint)| {
                let draft = HintDraft {
                    // A hint id from another server's export means nothing here.
                    id: hint.id.filter(|id| known.contains(id) || created),
                    cost: hint.cost,
                    unlock_after_minutes: hint.unlock_after_minutes,
                    body: hint.body.clone(),
                    body_ru: hint.body_ru.clone(),
                    body_en: hint.body_en.clone(),
                };
                hint_row(index, id, &draft)
            })
            .collect::<ApiResult<Vec<_>>>()?;
        db::replace_hints(conn, id, &hints).await?;
        Ok(Ok((admin_challenge(conn, id).await?, created)))
    }

    async fn export(&self, id: Uuid) -> ApiResult<ChallengeExport> {
        let mut conn = self.pool.acquire().await?;
        let file = self.file_of(&mut conn, id).await?;
        Ok(ChallengeExport {
            file_name: format!("{}.yaml", file.slug),
            source: yaml::emit(&file)?,
        })
    }

    fn challenge_schema(&self) -> &'static serde_json::Value {
        yaml::schema()
    }

    async fn events(&self) -> ApiResult<Vec<AdminEvent>> {
        let mut conn = self.pool.acquire().await?;
        let rows = db::events(&mut conn, false).await?;
        let counts: HashMap<Uuid, i64> = db::participant_counts(&mut conn)
            .await?
            .into_iter()
            .collect();
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let participants = counts.get(&row.id).copied().unwrap_or(0);
            out.push(admin_event(&mut conn, row, participants).await?);
        }
        Ok(out)
    }

    async fn event(&self, id: Uuid) -> ApiResult<AdminEvent> {
        let mut conn = self.pool.acquire().await?;
        fresh_event(&mut conn, id).await
    }

    async fn create_event(
        &self,
        conn: &mut PgConnection,
        by: Uuid,
        draft: EventDraft,
    ) -> ApiResult<AdminEvent> {
        let slug = slug(&draft.slug)?;
        let w = EventWrite {
            title: platform::input::text("title", &draft.title, TITLE_MAX)?,
            title_ru: optional("titleRu", draft.title_ru.as_deref(), TITLE_MAX)?,
            title_en: optional("titleEn", draft.title_en.as_deref(), TITLE_MAX)?,
            description: draft
                .description
                .map(|nodes| description("/description", nodes))
                .transpose()?,
            starts_at: time_field("startsAt", &draft.starts_at)?,
            ends_at: time_field("endsAt", &draft.ends_at)?,
            freeze_at: draft
                .freeze_at
                .as_deref()
                .map(|at| time_field("freezeAt", at))
                .transpose()?,
            access: draft.access.as_str().to_owned(),
            class_id: draft
                .class_id
                .filter(|_| draft.access == EventAccess::Class),
            mode: draft.mode.as_str().to_owned(),
            max_team_size: draft.max_team_size,
            scoreboard_revealed: false,
        };
        check_event(&w)?;
        let id = Uuid::now_v7();
        match db::insert_event(conn, id, by, &slug, &w).await {
            Ok(()) => {}
            Err(error) if platform::input::violated_unique(&error).is_some() => {
                return Err(ApiError::Conflict(texts::slug_taken()).with_code("ctf-slug-taken"));
            }
            Err(error) => return Err(error.into()),
        }
        fresh_event(conn, id).await
    }

    async fn update_event(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: EventPatch,
    ) -> ApiResult<AdminEvent> {
        let row = locked_event(conn, id).await?;
        let mut w = EventWrite {
            title: row.title.clone(),
            title_ru: row.title_ru.clone(),
            title_en: row.title_en.clone(),
            description: row.description.clone(),
            starts_at: row.starts_at,
            ends_at: row.ends_at,
            freeze_at: row.freeze_at,
            access: row.access.clone(),
            class_id: row.class_id,
            mode: row.mode.clone(),
            max_team_size: row.max_team_size,
            scoreboard_revealed: row.scoreboard_revealed,
        };
        if let Some(title) = &patch.title {
            w.title = platform::input::text("title", title, TITLE_MAX)?;
        }
        if let Some(title) = &patch.title_ru {
            w.title_ru = optional("titleRu", title.as_deref(), TITLE_MAX)?;
        }
        if let Some(title) = &patch.title_en {
            w.title_en = optional("titleEn", title.as_deref(), TITLE_MAX)?;
        }
        if let Some(nodes) = patch.description {
            w.description = nodes
                .map(|nodes| description("/description", nodes))
                .transpose()?;
        }
        if let Some(at) = &patch.starts_at {
            w.starts_at = time_field("startsAt", at)?;
        }
        if let Some(at) = &patch.ends_at {
            w.ends_at = time_field("endsAt", at)?;
        }
        if let Some(at) = &patch.freeze_at {
            w.freeze_at = at
                .as_deref()
                .map(|at| time_field("freezeAt", at))
                .transpose()?;
        }
        if let Some(access) = patch.access {
            w.access = access.as_str().to_owned();
        }
        if let Some(class) = patch.class_id {
            w.class_id = class;
        }
        if w.access != EventAccess::Class.as_str() {
            w.class_id = None;
        }
        if let Some(mode) = patch.mode {
            w.mode = mode.as_str().to_owned();
        }
        if let Some(size) = patch.max_team_size {
            w.max_team_size = size;
        }
        if let Some(revealed) = patch.scoreboard_revealed {
            w.scoreboard_revealed = revealed;
        }
        check_event(&w)?;
        // The shape of an event people are playing does not change under them.
        let shape_changed = w.starts_at != row.starts_at
            || w.access != row.access
            || w.class_id != row.class_id
            || w.mode != row.mode
            || w.max_team_size != row.max_team_size;
        if shape_changed && has_started(&row) {
            return Err(started());
        }
        let mode_changed = w.mode != row.mode || w.max_team_size != row.max_team_size;
        if mode_changed && !db::participants(conn, id).await?.is_empty() {
            return Err(started());
        }
        db::update_event(conn, id, &w).await?;
        fresh_event(conn, id).await
    }

    async fn set_event_challenges(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        challenges: Vec<Uuid>,
    ) -> ApiResult<AdminEvent> {
        let row = locked_event(conn, id).await?;
        let unique: HashSet<Uuid> = challenges.iter().copied().collect();
        if challenges.len() > MAX_EVENT_CHALLENGES || unique.len() != challenges.len() {
            return Err(field(
                "challengeIds",
                "length",
                platform::texts::at_most_items(MAX_EVENT_CHALLENGES),
            ));
        }
        let current: HashSet<Uuid> = db::event_challenges(conn, id)
            .await?
            .iter()
            .map(|c| c.id)
            .collect();
        if has_started(&row) && !current.is_subset(&unique) {
            return Err(ApiError::Conflict(texts::challenge_in_started_event())
                .with_code("ctf-challenge-in-event"));
        }
        for (index, challenge) in challenges.iter().enumerate() {
            let Some(found) = db::challenge(conn, *challenge).await? else {
                return Err(field(
                    &format!("challengeIds[{index}]"),
                    "unknown",
                    texts::challenge_not_found(),
                ));
            };
            let unpublished = found.status != ChallengeStatus::Published.as_str();
            if row.published_at.is_some() && unpublished && !current.contains(challenge) {
                return Err(
                    ApiError::Unprocessable(texts::challenge_unpublished(&found.slug))
                        .with_code("ctf-challenge-unpublished"),
                );
            }
        }
        db::replace_event_challenges(conn, id, &challenges).await?;
        fresh_event(conn, id).await
    }

    async fn set_published(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        published: bool,
    ) -> ApiResult<AdminEvent> {
        let row = locked_event(conn, id).await?;
        if published {
            self.keys()?;
            let challenges = db::event_challenges(conn, id).await?;
            if challenges.is_empty() {
                return Err(
                    ApiError::Unprocessable(texts::event_empty()).with_code("ctf-event-empty")
                );
            }
            if let Some(draft) = challenges
                .iter()
                .find(|c| c.status != ChallengeStatus::Published.as_str())
            {
                return Err(
                    ApiError::Unprocessable(texts::challenge_unpublished(&draft.slug))
                        .with_code("ctf-challenge-unpublished"),
                );
            }
            if row.access == EventAccess::Invite.as_str() && row.invite_code_hash.is_none() {
                return Err(ApiError::Unprocessable(texts::invite_missing())
                    .with_code("ctf-invite-missing"));
            }
        } else if has_started(&row) {
            return Err(started());
        }
        db::set_event_published(conn, id, published).await?;
        fresh_event(conn, id).await
    }

    async fn new_invite_code(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<InviteCode> {
        let key = self.keys()?.current();
        locked_event(conn, id).await?;
        let code = flags::random_code(INVITE_CODE_LEN);
        db::set_invite_hash(conn, id, &key.invite_hash(id, &code)).await?;
        let (first, second) = code.split_at(INVITE_CODE_LEN / 2);
        Ok(InviteCode {
            invite_code: format!("{first}-{second}"),
        })
    }

    async fn hide_challenge(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        challenge: Uuid,
        hidden: bool,
    ) -> ApiResult<AdminEvent> {
        locked_event(conn, id).await?;
        if !db::set_hidden(conn, id, challenge, hidden).await? {
            return Err(challenge_not_found());
        }
        fresh_event(conn, id).await
    }

    async fn add_event_hint(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        challenge: Uuid,
        hint: HintDraft,
    ) -> ApiResult<AdminHint> {
        locked_event(conn, id).await?;
        let listed = db::event_challenges(conn, id)
            .await?
            .iter()
            .any(|c| c.id == challenge);
        if !listed {
            return Err(challenge_not_found());
        }
        let extra = db::event_hints(conn, id, challenge).await?.len();
        if extra >= MAX_HINTS {
            return Err(field(
                "hints",
                "length",
                platform::texts::at_most_items(MAX_HINTS),
            ));
        }
        let row = hint_row(0, challenge, &HintDraft { id: None, ..hint })?;
        db::insert_event_hint(conn, id, &row).await?;
        Ok(admin_hint(&row))
    }

    async fn extend(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        ends_at: &str,
    ) -> ApiResult<AdminEvent> {
        let row = locked_event(conn, id).await?;
        let ends_at = time_field("endsAt", ends_at)?;
        if ends_at <= row.ends_at {
            return Err(field("endsAt", "range", texts::extend_not_later()));
        }
        db::set_event_ends_at(conn, id, ends_at).await?;
        fresh_event(conn, id).await
    }

    async fn disqualify(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        whom: Disqualify,
    ) -> ApiResult<()> {
        locked_event(conn, id).await?;
        let reason = platform::input::text("reason", &whom.reason, 500)?;
        let found = match (whom.user_id, whom.team_id) {
            (Some(user), None) => db::disqualify_user(conn, id, user, Some(&reason)).await?,
            (None, Some(team)) => db::disqualify_team(conn, id, team, Some(&reason)).await?,
            _ => return Err(ApiError::Unprocessable(texts::whom_required())),
        };
        if !found {
            return Err(ApiError::not_found(texts::participant_not_found()));
        }
        Ok(())
    }

    async fn reinstate(&self, conn: &mut PgConnection, id: Uuid, whom: Reinstate) -> ApiResult<()> {
        locked_event(conn, id).await?;
        let found = match (whom.user_id, whom.team_id) {
            (Some(user), None) => db::disqualify_user(conn, id, user, None).await?,
            (None, Some(team)) => db::disqualify_team(conn, id, team, None).await?,
            _ => return Err(ApiError::Unprocessable(texts::whom_required())),
        };
        if !found {
            return Err(ApiError::not_found(texts::participant_not_found()));
        }
        Ok(())
    }

    async fn set_writeups(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        open: bool,
    ) -> ApiResult<AdminEvent> {
        locked_event(conn, id).await?;
        db::set_writeups(conn, id, open).await?;
        fresh_event(conn, id).await
    }

    async fn monitor(&self, id: Uuid) -> ApiResult<Monitor> {
        let mut conn = self.pool.acquire().await?;
        let event = db::event(&mut conn, id)
            .await?
            .ok_or_else(event_not_found)?;
        let data = BoardData::load(&mut conn, &event).await?;
        let solves = data.input(None).solve_counts();
        let tries: HashMap<Uuid, (i64, i64)> = db::wrong_counts(&mut conn, id)
            .await?
            .into_iter()
            .map(|(challenge, wrong, all)| (challenge, (wrong, all)))
            .collect();
        let titles: HashMap<Uuid, String> = data
            .challenges
            .iter()
            .map(|c| (c.id, c.title.clone()))
            .collect();
        let recent = db::submissions(&mut conn, id, None, 50).await?;
        let incidents = db::incidents(&mut conn, id).await?;
        let instances = db::instance_count(&mut conn, id).await?;
        drop(conn);
        let mut people: Vec<Uuid> = recent.iter().map(|s| s.user_id).collect();
        people.extend(incidents.iter().map(|i| i.user_id));
        people.extend(incidents.iter().filter_map(|i| i.other_user_id));
        let names = self.admin_names(&people).await?;
        let count = |n: i64| u32::try_from(n.max(0)).unwrap_or(u32::MAX);
        Ok(Monitor {
            state: state_of(&event),
            participants: u32::try_from(data.participants.len()).unwrap_or(u32::MAX),
            instances_started: count(instances),
            challenges: data
                .challenges
                .iter()
                .map(|c| {
                    let (wrong, all) = tries.get(&c.id).copied().unwrap_or((0, 0));
                    MonitorChallenge {
                        id: c.id,
                        title: c.title.clone(),
                        solves: count(solves.get(&c.id).copied().unwrap_or(0)),
                        wrong: count(wrong),
                        #[expect(
                            clippy::cast_precision_loss,
                            reason = "counts of tries are far below 2^52"
                        )]
                        wrong_rate: if all > 0 {
                            wrong as f64 / all as f64
                        } else {
                            0.0
                        },
                        hidden: c.hidden,
                    }
                })
                .collect(),
            recent_submissions: recent
                .iter()
                .map(|s| submission_view(s, &names, &titles))
                .collect(),
            incidents: incidents
                .iter()
                .map(|i| {
                    Ok(IncidentView {
                        id: i.id,
                        kind: parsed(&i.kind)?,
                        at: rfc3339(i.created_at),
                        user_id: i.user_id,
                        user: name_of(&names, i.user_id),
                        other_user_id: i.other_user_id,
                        other_user: i.other_user_id.map(|other| name_of(&names, other)),
                        challenge_id: i.challenge_id,
                        challenge: i.challenge_id.and_then(|c| titles.get(&c).cloned()),
                    })
                })
                .collect::<anyhow::Result<Vec<_>>>()?,
        })
    }

    async fn scoreboard(&self, id: Uuid) -> ApiResult<AdminScoreboard> {
        let mut conn = self.pool.acquire().await?;
        let event = db::event(&mut conn, id)
            .await?
            .ok_or_else(event_not_found)?;
        let data = BoardData::load(&mut conn, &event).await?;
        drop(conn);
        let rows = data.input(None).rows();
        let users: Vec<Uuid> = rows
            .iter()
            .filter(|row| row.team_name.is_none())
            .map(|row| row.id)
            .collect();
        let names = self.admin_names(&users).await?;
        let mut rank = 0;
        let rows = rows
            .into_iter()
            .map(|row| {
                if !row.disqualified {
                    rank += 1;
                }
                AdminScoreRow {
                    rank: (!row.disqualified).then_some(rank),
                    id: row.id,
                    name: row
                        .team_name
                        .clone()
                        .unwrap_or_else(|| name_of(&names, row.id)),
                    kind: row.kind,
                    points: row.points,
                    solves: row.solves,
                    last_solve_at: row.last_solve.map(rfc3339),
                    first_bloods: row.first_bloods,
                    hint_cost: row.hint_cost,
                    disqualified: row.disqualified,
                    disqualified_reason: row.reason,
                }
            })
            .collect();
        Ok(AdminScoreboard {
            state: state_of(&event),
            rows,
        })
    }

    async fn submissions(
        &self,
        id: Uuid,
        before: Option<Uuid>,
        limit: u32,
    ) -> ApiResult<Page<SubmissionView>> {
        let mut conn = self.pool.acquire().await?;
        db::event(&mut conn, id)
            .await?
            .ok_or_else(event_not_found)?;
        let rows = db::submissions(&mut conn, id, before, i64::from(limit) + 1).await?;
        let titles: HashMap<Uuid, String> = db::event_challenges(&mut conn, id)
            .await?
            .into_iter()
            .map(|c| (c.id, c.title))
            .collect();
        drop(conn);
        let people: Vec<Uuid> = rows.iter().map(|s| s.user_id).collect();
        let names = self.admin_names(&people).await?;
        let page = Page::from_rows(rows, limit, |row| vec![row.id.to_string()]);
        Ok(page.map(|row| submission_view(&row, &names, &titles)))
    }

    async fn nudge(&self, event: Uuid, kind: StreamEventKind) {
        self.nudges.publish(event, kind).await;
    }
}

fn submission_view(
    row: &db::SubmissionRow,
    names: &HashMap<Uuid, (String, bool)>,
    titles: &HashMap<Uuid, String>,
) -> SubmissionView {
    SubmissionView {
        id: row.id,
        at: rfc3339(row.created_at),
        user_id: row.user_id,
        user: name_of(names, row.user_id),
        team_id: row.team_id,
        challenge_id: row.challenge_id,
        challenge: titles.get(&row.challenge_id).cloned().unwrap_or_default(),
        correct: row.correct,
        length: u32::try_from(row.submitted_len).unwrap_or(0),
    }
}
