//! Storage of the ctf module. Every function works on the caller's connection: the admin routes
//! pass the transaction that also writes their audit row, the learner routes their own.

use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

/// Class of this module's advisory locks ("ctf\0" in ASCII).
const LOCK_CLASS: i32 = 0x6374_6600;

const CHALLENGE_COLUMNS: &str = "id, slug, kind, category, difficulty, status, author, tags, \
    title, description, scoring, points, min_points, decay, flag_kind, flag_hash, \
    flag_regex_sealed, flag_case_sensitive, flag_trim, template_id, created_at, updated_at";

/// A row of `ctf.challenges`.
#[derive(Clone, sqlx::FromRow)]
pub(crate) struct ChallengeRow {
    pub id: Uuid,
    pub slug: String,
    pub kind: String,
    pub category: String,
    pub difficulty: String,
    pub status: String,
    pub author: String,
    pub tags: Vec<String>,
    pub title: String,
    pub description: serde_json::Value,
    pub scoring: String,
    pub points: i32,
    pub min_points: i32,
    pub decay: i32,
    pub flag_kind: String,
    pub flag_hash: Option<String>,
    pub flag_regex_sealed: Option<Vec<u8>>,
    pub flag_case_sensitive: bool,
    pub flag_trim: bool,
    pub template_id: Option<String>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

impl std::fmt::Debug for ChallengeRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the hash or the sealed pattern.
        f.debug_struct("ChallengeRow")
            .field("id", &self.id)
            .field("slug", &self.slug)
            .finish_non_exhaustive()
    }
}

/// What a challenge is saved with (every column an editor decides).
#[derive(Clone)]
pub(crate) struct ChallengeWrite {
    pub slug: String,
    pub kind: String,
    pub category: String,
    pub difficulty: String,
    pub author: String,
    pub tags: Vec<String>,
    pub title: String,
    pub description: serde_json::Value,
    pub scoring: String,
    pub points: i32,
    pub min_points: i32,
    pub decay: i32,
    pub flag_kind: String,
    pub flag_hash: Option<String>,
    pub flag_regex_sealed: Option<Vec<u8>>,
    pub flag_case_sensitive: bool,
    pub flag_trim: bool,
    pub template_id: Option<String>,
}

impl From<&ChallengeRow> for ChallengeWrite {
    fn from(row: &ChallengeRow) -> Self {
        Self {
            slug: row.slug.clone(),
            kind: row.kind.clone(),
            category: row.category.clone(),
            difficulty: row.difficulty.clone(),
            author: row.author.clone(),
            tags: row.tags.clone(),
            title: row.title.clone(),
            description: row.description.clone(),
            scoring: row.scoring.clone(),
            points: row.points,
            min_points: row.min_points,
            decay: row.decay,
            flag_kind: row.flag_kind.clone(),
            flag_hash: row.flag_hash.clone(),
            flag_regex_sealed: row.flag_regex_sealed.clone(),
            flag_case_sensitive: row.flag_case_sensitive,
            flag_trim: row.flag_trim,
            template_id: row.template_id.clone(),
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct TranslationRow {
    pub challenge_id: Uuid,
    pub locale: String,
    pub title: String,
    pub description: serde_json::Value,
    pub updated_at: OffsetDateTime,
}

/// A hint of a challenge (`ctf.hints`) or an event's extra hint (`ctf.event_hints`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct HintRow {
    pub id: Uuid,
    pub challenge_id: Uuid,
    pub cost: i32,
    pub unlock_after_minutes: Option<i32>,
    pub body: String,
    pub body_ru: Option<String>,
    pub body_en: Option<String>,
    /// Extra hints: when added (their delay counts from then).
    pub added_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct AttachmentRow {
    pub id: Uuid,
    pub challenge_id: Uuid,
    pub name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub object_key: String,
    pub sha256: String,
}

const EVENT_COLUMNS: &str = "id, slug, title, title_ru, title_en, description, starts_at, ends_at, \
    freeze_at, access, class_id, invite_code_hash, mode, max_team_size, published_at, \
    writeups_open, scoreboard_revealed, created_at, updated_at";

/// A row of `ctf.events`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct EventRow {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub title_ru: Option<String>,
    pub title_en: Option<String>,
    pub description: Option<serde_json::Value>,
    pub starts_at: OffsetDateTime,
    pub ends_at: OffsetDateTime,
    pub freeze_at: Option<OffsetDateTime>,
    pub access: String,
    pub class_id: Option<Uuid>,
    pub invite_code_hash: Option<String>,
    pub mode: String,
    pub max_team_size: Option<i32>,
    pub published_at: Option<OffsetDateTime>,
    pub writeups_open: bool,
    pub scoreboard_revealed: bool,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A challenge of an event with what the boards need.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct EventChallengeRow {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub kind: String,
    pub category: String,
    pub difficulty: String,
    pub status: String,
    pub tags: Vec<String>,
    pub scoring: String,
    pub points: i32,
    pub min_points: i32,
    pub decay: i32,
    pub hidden: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct ParticipantRow {
    pub user_id: Uuid,
    pub team_id: Option<Uuid>,
    pub disqualified_at: Option<OffsetDateTime>,
    pub disqualified_reason: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct TeamRow {
    pub id: Uuid,
    pub name: String,
    pub join_code: String,
    pub captain_id: Uuid,
    pub disqualified_at: Option<OffsetDateTime>,
    pub disqualified_reason: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct SolveRow {
    pub challenge_id: Uuid,
    pub scorer_id: Uuid,
    pub solved_at: OffsetDateTime,
    pub first_blood: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct UnlockRow {
    pub hint_id: Uuid,
    pub scorer_id: Uuid,
    pub cost: i32,
    pub unlocked_at: OffsetDateTime,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct SubmissionRow {
    pub id: Uuid,
    pub challenge_id: Uuid,
    pub user_id: Uuid,
    pub team_id: Option<Uuid>,
    pub correct: bool,
    pub submitted_len: i32,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct IncidentRow {
    pub id: Uuid,
    pub kind: String,
    pub user_id: Uuid,
    pub other_user_id: Option<Uuid>,
    pub challenge_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
}

// --- challenges -------------------------------------------------------------------------------

pub(crate) async fn challenge(
    conn: &mut PgConnection,
    id: Uuid,
) -> sqlx::Result<Option<ChallengeRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CHALLENGE_COLUMNS} FROM ctf.challenges WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(conn)
    .await
}

pub(crate) async fn challenge_for_update(
    conn: &mut PgConnection,
    id: Uuid,
) -> sqlx::Result<Option<ChallengeRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CHALLENGE_COLUMNS} FROM ctf.challenges WHERE id = $1 FOR UPDATE"
    )))
    .bind(id)
    .fetch_optional(conn)
    .await
}

pub(crate) async fn challenge_by_slug(
    conn: &mut PgConnection,
    slug: &str,
) -> sqlx::Result<Option<ChallengeRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CHALLENGE_COLUMNS} FROM ctf.challenges WHERE slug = $1 FOR UPDATE"
    )))
    .bind(slug)
    .fetch_optional(conn)
    .await
}

pub(crate) async fn challenges(conn: &mut PgConnection) -> sqlx::Result<Vec<ChallengeRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CHALLENGE_COLUMNS} FROM ctf.challenges ORDER BY created_at DESC, id DESC"
    )))
    .fetch_all(conn)
    .await
}

/// `(challenge, locales it is translated into)`.
pub(crate) async fn translated_locales(
    conn: &mut PgConnection,
) -> sqlx::Result<Vec<(Uuid, String)>> {
    sqlx::query_as(
        "SELECT challenge_id, locale FROM ctf.challenge_translations ORDER BY challenge_id, locale",
    )
    .fetch_all(conn)
    .await
}

/// `(challenge, events that have it)`.
pub(crate) async fn event_counts(conn: &mut PgConnection) -> sqlx::Result<Vec<(Uuid, i64)>> {
    sqlx::query_as("SELECT challenge_id, count(*) FROM ctf.event_challenges GROUP BY challenge_id")
        .fetch_all(conn)
        .await
}

pub(crate) async fn insert_challenge(
    conn: &mut PgConnection,
    id: Uuid,
    by: Uuid,
    w: &ChallengeWrite,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.challenges (id, slug, kind, category, difficulty, author, tags, title, \
         description, scoring, points, min_points, decay, flag_kind, flag_hash, \
         flag_regex_sealed, flag_case_sensitive, flag_trim, template_id, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, \
         $18, $19, $20)",
    )
    .bind(id)
    .bind(&w.slug)
    .bind(&w.kind)
    .bind(&w.category)
    .bind(&w.difficulty)
    .bind(&w.author)
    .bind(&w.tags)
    .bind(&w.title)
    .bind(&w.description)
    .bind(&w.scoring)
    .bind(w.points)
    .bind(w.min_points)
    .bind(w.decay)
    .bind(&w.flag_kind)
    .bind(&w.flag_hash)
    .bind(&w.flag_regex_sealed)
    .bind(w.flag_case_sensitive)
    .bind(w.flag_trim)
    .bind(&w.template_id)
    .bind(by)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn update_challenge(
    conn: &mut PgConnection,
    id: Uuid,
    w: &ChallengeWrite,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE ctf.challenges SET kind = $2, category = $3, difficulty = $4, author = $5, \
         tags = $6, title = $7, description = $8, scoring = $9, points = $10, min_points = $11, \
         decay = $12, flag_kind = $13, flag_hash = $14, flag_regex_sealed = $15, \
         flag_case_sensitive = $16, flag_trim = $17, template_id = $18, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&w.kind)
    .bind(&w.category)
    .bind(&w.difficulty)
    .bind(&w.author)
    .bind(&w.tags)
    .bind(&w.title)
    .bind(&w.description)
    .bind(&w.scoring)
    .bind(w.points)
    .bind(w.min_points)
    .bind(w.decay)
    .bind(&w.flag_kind)
    .bind(&w.flag_hash)
    .bind(&w.flag_regex_sealed)
    .bind(w.flag_case_sensitive)
    .bind(w.flag_trim)
    .bind(&w.template_id)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn set_challenge_status(
    conn: &mut PgConnection,
    id: Uuid,
    status: &str,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE ctf.challenges SET status = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(status)
        .execute(conn)
        .await?;
    Ok(())
}

pub(crate) async fn translations(
    conn: &mut PgConnection,
    challenge: Uuid,
) -> sqlx::Result<Vec<TranslationRow>> {
    sqlx::query_as(
        "SELECT challenge_id, locale, title, description, updated_at \
         FROM ctf.challenge_translations WHERE challenge_id = $1 ORDER BY locale",
    )
    .bind(challenge)
    .fetch_all(conn)
    .await
}

pub(crate) async fn translation(
    conn: &mut PgConnection,
    challenge: Uuid,
    locale: &str,
) -> sqlx::Result<Option<TranslationRow>> {
    sqlx::query_as(
        "SELECT challenge_id, locale, title, description, updated_at \
         FROM ctf.challenge_translations WHERE challenge_id = $1 AND locale = $2",
    )
    .bind(challenge)
    .bind(locale)
    .fetch_optional(conn)
    .await
}

/// The translations of several challenges into one language.
pub(crate) async fn translations_in(
    conn: &mut PgConnection,
    challenges: &[Uuid],
    locale: &str,
) -> sqlx::Result<Vec<TranslationRow>> {
    sqlx::query_as(
        "SELECT challenge_id, locale, title, description, updated_at \
         FROM ctf.challenge_translations WHERE challenge_id = ANY($1) AND locale = $2",
    )
    .bind(challenges)
    .bind(locale)
    .fetch_all(conn)
    .await
}

pub(crate) async fn upsert_translation(
    conn: &mut PgConnection,
    challenge: Uuid,
    locale: &str,
    title: &str,
    description: &serde_json::Value,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.challenge_translations (challenge_id, locale, title, description) \
         VALUES ($1, $2, $3, $4) ON CONFLICT (challenge_id, locale) DO UPDATE \
         SET title = $3, description = $4, updated_at = now()",
    )
    .bind(challenge)
    .bind(locale)
    .bind(title)
    .bind(description)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn delete_translations(
    conn: &mut PgConnection,
    challenge: Uuid,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM ctf.challenge_translations WHERE challenge_id = $1")
        .bind(challenge)
        .execute(conn)
        .await?;
    Ok(())
}

pub(crate) async fn hints(conn: &mut PgConnection, challenge: Uuid) -> sqlx::Result<Vec<HintRow>> {
    sqlx::query_as(
        "SELECT id, challenge_id, cost, unlock_after_minutes, body, body_ru, body_en, \
         NULL::timestamptz AS added_at FROM ctf.hints WHERE challenge_id = $1 ORDER BY position, id",
    )
    .bind(challenge)
    .fetch_all(conn)
    .await
}

pub(crate) async fn event_hints(
    conn: &mut PgConnection,
    event: Uuid,
    challenge: Uuid,
) -> sqlx::Result<Vec<HintRow>> {
    sqlx::query_as(
        "SELECT id, challenge_id, cost, unlock_after_minutes, body, body_ru, body_en, \
         created_at AS added_at FROM ctf.event_hints \
         WHERE event_id = $1 AND challenge_id = $2 ORDER BY created_at, id",
    )
    .bind(event)
    .bind(challenge)
    .fetch_all(conn)
    .await
}

/// Replaces the hints of a challenge: `hints` in order, each with the id it keeps or gets.
pub(crate) async fn replace_hints(
    conn: &mut PgConnection,
    challenge: Uuid,
    hints: &[HintRow],
) -> sqlx::Result<()> {
    let keep: Vec<Uuid> = hints.iter().map(|hint| hint.id).collect();
    sqlx::query("DELETE FROM ctf.hints WHERE challenge_id = $1 AND NOT (id = ANY($2))")
        .bind(challenge)
        .bind(&keep)
        .execute(&mut *conn)
        .await?;
    for (position, hint) in hints.iter().enumerate() {
        sqlx::query(
            "INSERT INTO ctf.hints (id, challenge_id, position, cost, unlock_after_minutes, \
             body, body_ru, body_en) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             ON CONFLICT (id) DO UPDATE SET position = $3, cost = $4, \
             unlock_after_minutes = $5, body = $6, body_ru = $7, body_en = $8",
        )
        .bind(hint.id)
        .bind(challenge)
        .bind(i32::try_from(position).unwrap_or(i32::MAX))
        .bind(hint.cost)
        .bind(hint.unlock_after_minutes)
        .bind(&hint.body)
        .bind(&hint.body_ru)
        .bind(&hint.body_en)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("UPDATE ctf.challenges SET updated_at = now() WHERE id = $1")
        .bind(challenge)
        .execute(conn)
        .await?;
    Ok(())
}

pub(crate) async fn insert_event_hint(
    conn: &mut PgConnection,
    event: Uuid,
    hint: &HintRow,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.event_hints (id, event_id, challenge_id, cost, unlock_after_minutes, \
         body, body_ru, body_en) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(hint.id)
    .bind(event)
    .bind(hint.challenge_id)
    .bind(hint.cost)
    .bind(hint.unlock_after_minutes)
    .bind(&hint.body)
    .bind(&hint.body_ru)
    .bind(&hint.body_en)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn attachments(
    conn: &mut PgConnection,
    challenge: Uuid,
) -> sqlx::Result<Vec<AttachmentRow>> {
    sqlx::query_as(
        "SELECT id, challenge_id, name, content_type, size_bytes, object_key, sha256 \
         FROM ctf.attachments WHERE challenge_id = $1 ORDER BY name",
    )
    .bind(challenge)
    .fetch_all(conn)
    .await
}

pub(crate) async fn insert_attachment(
    conn: &mut PgConnection,
    row: &AttachmentRow,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.attachments (id, challenge_id, name, content_type, size_bytes, \
         object_key, sha256) VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(row.id)
    .bind(row.challenge_id)
    .bind(&row.name)
    .bind(&row.content_type)
    .bind(row.size_bytes)
    .bind(&row.object_key)
    .bind(&row.sha256)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn delete_attachment(
    conn: &mut PgConnection,
    challenge: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<AttachmentRow>> {
    sqlx::query_as(
        "DELETE FROM ctf.attachments WHERE challenge_id = $1 AND id = $2 \
         RETURNING id, challenge_id, name, content_type, size_bytes, object_key, sha256",
    )
    .bind(challenge)
    .bind(id)
    .fetch_optional(conn)
    .await
}

// --- events -----------------------------------------------------------------------------------

pub(crate) async fn event(conn: &mut PgConnection, id: Uuid) -> sqlx::Result<Option<EventRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {EVENT_COLUMNS} FROM ctf.events WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(conn)
    .await
}

pub(crate) async fn event_for_update(
    conn: &mut PgConnection,
    id: Uuid,
) -> sqlx::Result<Option<EventRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {EVENT_COLUMNS} FROM ctf.events WHERE id = $1 FOR UPDATE"
    )))
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// A published event by its slug.
pub(crate) async fn published_event(
    conn: &mut PgConnection,
    slug: &str,
) -> sqlx::Result<Option<EventRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {EVENT_COLUMNS} FROM ctf.events WHERE slug = $1 AND published_at IS NOT NULL"
    )))
    .bind(slug)
    .fetch_optional(conn)
    .await
}

pub(crate) async fn events(
    conn: &mut PgConnection,
    published_only: bool,
) -> sqlx::Result<Vec<EventRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {EVENT_COLUMNS} FROM ctf.events WHERE (NOT $1 OR published_at IS NOT NULL) \
         ORDER BY starts_at DESC, id DESC LIMIT 200"
    )))
    .bind(published_only)
    .fetch_all(conn)
    .await
}

/// What an event is saved with.
#[derive(Debug, Clone)]
pub(crate) struct EventWrite {
    pub title: String,
    pub title_ru: Option<String>,
    pub title_en: Option<String>,
    pub description: Option<serde_json::Value>,
    pub starts_at: OffsetDateTime,
    pub ends_at: OffsetDateTime,
    pub freeze_at: Option<OffsetDateTime>,
    pub access: String,
    pub class_id: Option<Uuid>,
    pub mode: String,
    pub max_team_size: Option<i32>,
    pub scoreboard_revealed: bool,
}

pub(crate) async fn insert_event(
    conn: &mut PgConnection,
    id: Uuid,
    by: Uuid,
    slug: &str,
    w: &EventWrite,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.events (id, slug, title, title_ru, title_en, description, starts_at, \
         ends_at, freeze_at, access, class_id, mode, max_team_size, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )
    .bind(id)
    .bind(slug)
    .bind(&w.title)
    .bind(&w.title_ru)
    .bind(&w.title_en)
    .bind(&w.description)
    .bind(w.starts_at)
    .bind(w.ends_at)
    .bind(w.freeze_at)
    .bind(&w.access)
    .bind(w.class_id)
    .bind(&w.mode)
    .bind(w.max_team_size)
    .bind(by)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn update_event(
    conn: &mut PgConnection,
    id: Uuid,
    w: &EventWrite,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE ctf.events SET title = $2, title_ru = $3, title_en = $4, description = $5, \
         starts_at = $6, ends_at = $7, freeze_at = $8, access = $9, class_id = $10, mode = $11, \
         max_team_size = $12, scoreboard_revealed = $13, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(&w.title)
    .bind(&w.title_ru)
    .bind(&w.title_en)
    .bind(&w.description)
    .bind(w.starts_at)
    .bind(w.ends_at)
    .bind(w.freeze_at)
    .bind(&w.access)
    .bind(w.class_id)
    .bind(&w.mode)
    .bind(w.max_team_size)
    .bind(w.scoreboard_revealed)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn set_event_published(
    conn: &mut PgConnection,
    id: Uuid,
    published: bool,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE ctf.events SET published_at = CASE WHEN $2 THEN COALESCE(published_at, now()) END, \
         updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(published)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn set_event_ends_at(
    conn: &mut PgConnection,
    id: Uuid,
    ends_at: OffsetDateTime,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE ctf.events SET ends_at = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(ends_at)
        .execute(conn)
        .await?;
    Ok(())
}

pub(crate) async fn set_invite_hash(
    conn: &mut PgConnection,
    id: Uuid,
    hash: &str,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE ctf.events SET invite_code_hash = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(hash)
        .execute(conn)
        .await?;
    Ok(())
}

pub(crate) async fn set_writeups(
    conn: &mut PgConnection,
    id: Uuid,
    open: bool,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE ctf.events SET writeups_open = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(open)
        .execute(conn)
        .await?;
    Ok(())
}

/// The challenges of an event, in order.
pub(crate) async fn event_challenges(
    conn: &mut PgConnection,
    event: Uuid,
) -> sqlx::Result<Vec<EventChallengeRow>> {
    sqlx::query_as(
        "SELECT c.id, c.slug, c.title, c.kind, c.category, c.difficulty, c.status, c.tags, \
         c.scoring, c.points, c.min_points, c.decay, ec.hidden \
         FROM ctf.event_challenges ec JOIN ctf.challenges c ON c.id = ec.challenge_id \
         WHERE ec.event_id = $1 ORDER BY ec.position, c.id",
    )
    .bind(event)
    .fetch_all(conn)
    .await
}

/// Puts `challenges` into the event in this order; challenges not listed are removed.
pub(crate) async fn replace_event_challenges(
    conn: &mut PgConnection,
    event: Uuid,
    challenges: &[Uuid],
) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM ctf.event_challenges WHERE event_id = $1 AND NOT (challenge_id = ANY($2))",
    )
    .bind(event)
    .bind(challenges)
    .execute(&mut *conn)
    .await?;
    for (position, challenge) in challenges.iter().enumerate() {
        sqlx::query(
            "INSERT INTO ctf.event_challenges (event_id, challenge_id, position) \
             VALUES ($1, $2, $3) ON CONFLICT (event_id, challenge_id) DO UPDATE SET position = $3",
        )
        .bind(event)
        .bind(challenge)
        .bind(i32::try_from(position).unwrap_or(i32::MAX))
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("UPDATE ctf.events SET updated_at = now() WHERE id = $1")
        .bind(event)
        .execute(conn)
        .await?;
    Ok(())
}

/// Hides or shows a challenge; `false` when the event does not have it.
pub(crate) async fn set_hidden(
    conn: &mut PgConnection,
    event: Uuid,
    challenge: Uuid,
    hidden: bool,
) -> sqlx::Result<bool> {
    let done = sqlx::query(
        "UPDATE ctf.event_challenges SET hidden = $3 WHERE event_id = $1 AND challenge_id = $2",
    )
    .bind(event)
    .bind(challenge)
    .bind(hidden)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

// --- participants and teams -------------------------------------------------------------------

pub(crate) async fn participants(
    conn: &mut PgConnection,
    event: Uuid,
) -> sqlx::Result<Vec<ParticipantRow>> {
    sqlx::query_as(
        "SELECT user_id, team_id, disqualified_at, disqualified_reason FROM ctf.participants \
         WHERE event_id = $1 ORDER BY joined_at, user_id",
    )
    .bind(event)
    .fetch_all(conn)
    .await
}

pub(crate) async fn participant(
    conn: &mut PgConnection,
    event: Uuid,
    user: Uuid,
) -> sqlx::Result<Option<ParticipantRow>> {
    sqlx::query_as(
        "SELECT user_id, team_id, disqualified_at, disqualified_reason FROM ctf.participants \
         WHERE event_id = $1 AND user_id = $2",
    )
    .bind(event)
    .bind(user)
    .fetch_optional(conn)
    .await
}

/// `(event, participants)` of every event.
pub(crate) async fn participant_counts(conn: &mut PgConnection) -> sqlx::Result<Vec<(Uuid, i64)>> {
    sqlx::query_as("SELECT event_id, count(*) FROM ctf.participants GROUP BY event_id")
        .fetch_all(conn)
        .await
}

/// The events `user` has joined.
pub(crate) async fn joined_events(conn: &mut PgConnection, user: Uuid) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar("SELECT event_id FROM ctf.participants WHERE user_id = $1")
        .bind(user)
        .fetch_all(conn)
        .await
}

pub(crate) async fn join(conn: &mut PgConnection, event: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.participants (event_id, user_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(event)
    .bind(user)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn teams(conn: &mut PgConnection, event: Uuid) -> sqlx::Result<Vec<TeamRow>> {
    sqlx::query_as(
        "SELECT id, name, join_code, captain_id, disqualified_at, disqualified_reason \
         FROM ctf.teams WHERE event_id = $1 ORDER BY created_at, id",
    )
    .bind(event)
    .fetch_all(conn)
    .await
}

pub(crate) async fn team(
    conn: &mut PgConnection,
    event: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<TeamRow>> {
    sqlx::query_as(
        "SELECT id, name, join_code, captain_id, disqualified_at, disqualified_reason \
         FROM ctf.teams WHERE event_id = $1 AND id = $2",
    )
    .bind(event)
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// The team with this join code, locked for the rest of the transaction.
pub(crate) async fn team_by_code(
    conn: &mut PgConnection,
    event: Uuid,
    code: &str,
) -> sqlx::Result<Option<TeamRow>> {
    sqlx::query_as(
        "SELECT id, name, join_code, captain_id, disqualified_at, disqualified_reason \
         FROM ctf.teams WHERE event_id = $1 AND join_code = $2 FOR UPDATE",
    )
    .bind(event)
    .bind(code)
    .fetch_optional(conn)
    .await
}

pub(crate) async fn insert_team(
    conn: &mut PgConnection,
    event: Uuid,
    id: Uuid,
    name: &str,
    code: &str,
    captain: Uuid,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.teams (id, event_id, name, join_code, captain_id) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(event)
    .bind(name)
    .bind(code)
    .bind(captain)
    .execute(conn)
    .await?;
    Ok(())
}

/// Puts a participant without a team into `team`; `false` when they have one already.
pub(crate) async fn set_team(
    conn: &mut PgConnection,
    event: Uuid,
    user: Uuid,
    team: Uuid,
) -> sqlx::Result<bool> {
    let done = sqlx::query(
        "UPDATE ctf.participants SET team_id = $3 \
         WHERE event_id = $1 AND user_id = $2 AND team_id IS NULL",
    )
    .bind(event)
    .bind(user)
    .bind(team)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

pub(crate) async fn team_members(conn: &mut PgConnection, team: Uuid) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar(
        "SELECT user_id FROM ctf.participants WHERE team_id = $1 ORDER BY joined_at, user_id",
    )
    .bind(team)
    .fetch_all(conn)
    .await
}

/// Sets or clears a participant's disqualification; `false` when there is no such participant.
pub(crate) async fn disqualify_user(
    conn: &mut PgConnection,
    event: Uuid,
    user: Uuid,
    reason: Option<&str>,
) -> sqlx::Result<bool> {
    let done = sqlx::query(
        "UPDATE ctf.participants SET disqualified_reason = $3, \
         disqualified_at = CASE WHEN $3::text IS NULL THEN NULL ELSE now() END \
         WHERE event_id = $1 AND user_id = $2",
    )
    .bind(event)
    .bind(user)
    .bind(reason)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Sets or clears a team's disqualification; `false` when there is no such team.
pub(crate) async fn disqualify_team(
    conn: &mut PgConnection,
    event: Uuid,
    team: Uuid,
    reason: Option<&str>,
) -> sqlx::Result<bool> {
    let done = sqlx::query(
        "UPDATE ctf.teams SET disqualified_reason = $3, \
         disqualified_at = CASE WHEN $3::text IS NULL THEN NULL ELSE now() END \
         WHERE event_id = $1 AND id = $2",
    )
    .bind(event)
    .bind(team)
    .bind(reason)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

// --- solving ----------------------------------------------------------------------------------

/// Serialises the solves of one challenge in one event until the transaction ends, so that the
/// count of earlier solves and the first blood are decided one solve at a time.
pub(crate) async fn lock_challenge(
    conn: &mut PgConnection,
    event: Uuid,
    challenge: Uuid,
) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock($1, hashtext($2::text || $3::text))")
        .bind(LOCK_CLASS)
        .bind(event)
        .bind(challenge)
        .execute(conn)
        .await?;
    Ok(())
}

pub(crate) async fn solves(conn: &mut PgConnection, event: Uuid) -> sqlx::Result<Vec<SolveRow>> {
    sqlx::query_as(
        "SELECT challenge_id, scorer_id, solved_at, first_blood FROM ctf.solves \
         WHERE event_id = $1 ORDER BY solved_at, scorer_id",
    )
    .bind(event)
    .fetch_all(conn)
    .await
}

pub(crate) async fn is_solved(
    conn: &mut PgConnection,
    event: Uuid,
    challenge: Uuid,
    scorer: Uuid,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM ctf.solves \
         WHERE event_id = $1 AND challenge_id = $2 AND scorer_id = $3)",
    )
    .bind(event)
    .bind(challenge)
    .bind(scorer)
    .fetch_one(conn)
    .await
}

/// Whether the scorer has solved anything in the event.
pub(crate) async fn has_solves(
    conn: &mut PgConnection,
    event: Uuid,
    scorer: Uuid,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM ctf.solves WHERE event_id = $1 AND scorer_id = $2)",
    )
    .bind(event)
    .bind(scorer)
    .fetch_one(conn)
    .await
}

/// `(every solve, solves of scorers that are not disqualified)` of a challenge in an event.
pub(crate) async fn solve_counts(
    conn: &mut PgConnection,
    event: Uuid,
    challenge: Uuid,
) -> sqlx::Result<(i64, i64)> {
    sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE NOT EXISTS ( \
             SELECT 1 FROM ctf.participants p WHERE p.event_id = s.event_id \
               AND p.disqualified_at IS NOT NULL AND p.user_id = s.scorer_id) \
           AND NOT EXISTS ( \
             SELECT 1 FROM ctf.teams t WHERE t.event_id = s.event_id \
               AND t.disqualified_at IS NOT NULL AND t.id = s.scorer_id)) \
         FROM ctf.solves s WHERE s.event_id = $1 AND s.challenge_id = $2",
    )
    .bind(event)
    .bind(challenge)
    .fetch_one(conn)
    .await
}

/// A new submission.
#[derive(Debug, Clone)]
pub(crate) struct NewSubmission<'a> {
    pub event: Uuid,
    pub challenge: Uuid,
    pub user: Uuid,
    pub team: Option<Uuid>,
    pub correct: bool,
    pub hash: &'a str,
    pub length: i32,
}

pub(crate) async fn insert_submission(
    conn: &mut PgConnection,
    new: &NewSubmission<'_>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.submissions (id, event_id, challenge_id, user_id, team_id, correct, \
         submitted_hash, submitted_len) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(new.event)
    .bind(new.challenge)
    .bind(new.user)
    .bind(new.team)
    .bind(new.correct)
    .bind(new.hash)
    .bind(new.length)
    .execute(conn)
    .await?;
    Ok(())
}

/// Records a solve; `false` when the scorer had solved it already.
pub(crate) async fn insert_solve(
    conn: &mut PgConnection,
    event: Uuid,
    challenge: Uuid,
    scorer: Uuid,
    user: Uuid,
    first_blood: bool,
    points: i32,
) -> sqlx::Result<bool> {
    let done = sqlx::query(
        "INSERT INTO ctf.solves (event_id, challenge_id, scorer_id, user_id, first_blood, \
         points_at_solve) VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (event_id, challenge_id, scorer_id) DO NOTHING",
    )
    .bind(event)
    .bind(challenge)
    .bind(scorer)
    .bind(user)
    .bind(first_blood)
    .bind(points)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

pub(crate) async fn unlocks(conn: &mut PgConnection, event: Uuid) -> sqlx::Result<Vec<UnlockRow>> {
    sqlx::query_as(
        "SELECT hint_id, scorer_id, cost, unlocked_at FROM ctf.hint_unlocks WHERE event_id = $1",
    )
    .bind(event)
    .fetch_all(conn)
    .await
}

/// Records an unlock; `false` when the scorer had it already.
pub(crate) async fn insert_unlock(
    conn: &mut PgConnection,
    event: Uuid,
    hint: Uuid,
    scorer: Uuid,
    user: Uuid,
    cost: i32,
) -> sqlx::Result<bool> {
    let done = sqlx::query(
        "INSERT INTO ctf.hint_unlocks (event_id, hint_id, scorer_id, user_id, cost) \
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
    )
    .bind(event)
    .bind(hint)
    .bind(scorer)
    .bind(user)
    .bind(cost)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Stores the hash of the dynamic flag issued to a user (the same hash on every
/// issue under one key).
pub(crate) async fn record_dynamic_flag(
    conn: &mut PgConnection,
    challenge: Uuid,
    user: Uuid,
    hash: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.dynamic_flags (challenge_id, user_id, flag_hash) VALUES ($1, $2, $3) \
         ON CONFLICT (challenge_id, user_id) DO UPDATE SET flag_hash = $3",
    )
    .bind(challenge)
    .bind(user)
    .bind(hash)
    .execute(conn)
    .await?;
    Ok(())
}

/// The users whose issued dynamic flag of `challenge` has one of these hashes.
pub(crate) async fn dynamic_flag_owners(
    conn: &mut PgConnection,
    challenge: Uuid,
    hashes: &[String],
) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar(
        "SELECT user_id FROM ctf.dynamic_flags WHERE challenge_id = $1 AND flag_hash = ANY($2)",
    )
    .bind(challenge)
    .bind(hashes)
    .fetch_all(conn)
    .await
}

pub(crate) async fn insert_incident(
    conn: &mut PgConnection,
    event: Uuid,
    kind: &str,
    user: Uuid,
    other: Option<Uuid>,
    challenge: Option<Uuid>,
    details: &serde_json::Value,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.incidents (id, event_id, kind, user_id, other_user_id, challenge_id, \
         details) VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(event)
    .bind(kind)
    .bind(user)
    .bind(other)
    .bind(challenge)
    .bind(details)
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn incidents(
    conn: &mut PgConnection,
    event: Uuid,
) -> sqlx::Result<Vec<IncidentRow>> {
    sqlx::query_as(
        "SELECT id, kind, user_id, other_user_id, challenge_id, created_at FROM ctf.incidents \
         WHERE event_id = $1 ORDER BY created_at DESC, id DESC LIMIT 100",
    )
    .bind(event)
    .fetch_all(conn)
    .await
}

/// Submissions of an event, newest first, older than `before`.
pub(crate) async fn submissions(
    conn: &mut PgConnection,
    event: Uuid,
    before: Option<Uuid>,
    fetch: i64,
) -> sqlx::Result<Vec<SubmissionRow>> {
    sqlx::query_as(
        "SELECT id, challenge_id, user_id, team_id, correct, submitted_len, created_at \
         FROM ctf.submissions WHERE event_id = $1 AND ($2::uuid IS NULL OR id < $2) \
         ORDER BY id DESC LIMIT $3",
    )
    .bind(event)
    .bind(before)
    .bind(fetch)
    .fetch_all(conn)
    .await
}

/// `(challenge, wrong tries)` of an event.
pub(crate) async fn wrong_counts(
    conn: &mut PgConnection,
    event: Uuid,
) -> sqlx::Result<Vec<(Uuid, i64, i64)>> {
    sqlx::query_as(
        "SELECT challenge_id, count(*) FILTER (WHERE NOT correct), count(*) \
         FROM ctf.submissions WHERE event_id = $1 GROUP BY challenge_id",
    )
    .bind(event)
    .fetch_all(conn)
    .await
}

// --- instances --------------------------------------------------------------------------------

pub(crate) async fn insert_instance(
    conn: &mut PgConnection,
    session: Uuid,
    event: Uuid,
    challenge: Uuid,
    user: Uuid,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ctf.instances (session_id, event_id, challenge_id, user_id) \
         VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
    )
    .bind(session)
    .bind(event)
    .bind(challenge)
    .bind(user)
    .execute(conn)
    .await?;
    Ok(())
}

/// The latest session the user started for a challenge of an event.
pub(crate) async fn latest_instance(
    conn: &mut PgConnection,
    event: Uuid,
    challenge: Uuid,
    user: Uuid,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar(
        "SELECT session_id FROM ctf.instances \
         WHERE event_id = $1 AND challenge_id = $2 AND user_id = $3 \
         ORDER BY started_at DESC, session_id DESC LIMIT 1",
    )
    .bind(event)
    .bind(challenge)
    .bind(user)
    .fetch_optional(conn)
    .await
}

pub(crate) async fn instance_count(conn: &mut PgConnection, event: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM ctf.instances WHERE event_id = $1")
        .bind(event)
        .fetch_one(conn)
        .await
}
