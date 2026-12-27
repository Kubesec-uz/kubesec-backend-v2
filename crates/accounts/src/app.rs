//! What other modules may use: profile reads and the events this module emits.

use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::{AccountStatus, InviteCodeStatus, Locale};
use crate::identity::Role;

/// `user.registered`: a profile was created on the user's first API call. Carries only the id
/// (PII minimization, spec §9); consumers read the profile through [`AccountsQueries`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserRegistered {
    /// Keycloak user id.
    pub user_id: Uuid,
}

impl DomainEvent for UserRegistered {
    const TYPE: &'static str = "user.registered";
    fn aggregate(&self) -> String {
        format!("user:{}", self.user_id)
    }
}

/// Profile facts for other modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSummary {
    /// Keycloak user id.
    pub id: Uuid,
    /// Display name.
    pub display_name: String,
    /// E-mail from the last token seen.
    pub email: Option<String>,
    /// Interface language.
    pub locale: Locale,
    /// Active, blocked or invited.
    pub status: AccountStatus,
    /// Whether the user lets others see the profile (name on leaderboards, public profile).
    pub profile_public: bool,
    /// Profile creation time.
    pub joined_at: OffsetDateTime,
}

/// Profile reads for other modules.
#[async_trait::async_trait]
pub trait AccountsQueries: Send + Sync + 'static {
    /// One profile.
    async fn profile(&self, id: Uuid) -> anyhow::Result<Option<ProfileSummary>>;
    /// Several profiles (unknown ids are skipped).
    async fn profiles(&self, ids: &[Uuid]) -> anyhow::Result<Vec<ProfileSummary>>;
}

/// Filters of the admin user list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserFilter {
    /// Text in the display name or e-mail (case-insensitive).
    pub q: Option<String>,
    /// Only accounts with this status.
    pub status: Option<AccountStatus>,
    /// Only these ids.
    pub only: Option<Vec<Uuid>>,
    /// Not these ids.
    pub except: Vec<Uuid>,
    /// Only accounts with this role, as their profile stores it (D-114).
    pub role: Option<Role>,
    /// Leave out blocked accounts.
    pub without_blocked: bool,
}

/// One account with what only the admin sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountDetail {
    /// Profile facts.
    pub profile: ProfileSummary,
    /// Headline.
    pub headline: Option<String>,
    /// City.
    pub city: Option<String>,
    /// Why the account is blocked.
    pub blocked_reason: Option<String>,
    /// When the account was blocked.
    pub blocked_at: Option<OffsetDateTime>,
    /// When the open invitation was made; `None` once the person signed in.
    pub invited_at: Option<OffsetDateTime>,
}

/// Account administration (admin module).
#[async_trait::async_trait]
pub trait AccountsAdmin: Send + Sync + 'static {
    /// Profiles, newest first, after the `(joined_at, id)` cursor.
    async fn users(
        &self,
        filter: &UserFilter,
        after: Option<(OffsetDateTime, Uuid)>,
        fetch: i64,
    ) -> anyhow::Result<Vec<ProfileSummary>>;
    /// One account.
    async fn account(&self, id: Uuid) -> anyhow::Result<Option<AccountDetail>>;
    /// Stores the profile of an account an administrator just created in Keycloak with `roles`, as
    /// invited, in `locale` (the invitation's language). `false` when there is a profile already.
    /// Runs in the caller's transaction (the admin module commits it with its audit entry).
    async fn add_invited(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        email: &str,
        display_name: &str,
        roles: &[Role],
        locale: Locale,
    ) -> anyhow::Result<bool>;
    /// Stores the roles an administrator just gave in Keycloak, as of now: tokens issued before
    /// do not take them back. `false` when there is no profile (the person's first call stores
    /// them). Runs in the caller's transaction.
    async fn set_roles(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        roles: &[Role],
    ) -> anyhow::Result<bool>;
    /// Number of profiles.
    async fn user_count(&self) -> anyhow::Result<i64>;
    /// New profiles per calendar month (UTC, `YYYY-MM`), oldest first: the last `months` months
    /// including the current one; months without sign-ups have 0.
    async fn signups_by_month(&self, months: i32) -> anyhow::Result<Vec<(String, i64)>>;
    /// Blocks (`Some(reason)`) or unblocks (`None`) an account. `false` when there is no profile.
    /// Runs in the caller's transaction (the admin module commits it with its audit entry).
    async fn set_blocked(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        reason: Option<&str>,
    ) -> anyhow::Result<bool>;
}

/// A teacher's text about themselves in each language; an empty text means none. Plain text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeacherBio {
    /// Uzbek: also shown to readers of a language that has no text.
    pub uz: String,
    /// Russian.
    pub ru: String,
    /// English.
    pub en: String,
}

impl TeacherBio {
    /// The text for a reader of `locale` and the language it is in: the asked language when it
    /// has a text, else Uzbek. `None` when neither has one.
    pub fn for_reader(&self, locale: Locale) -> Option<(&str, Locale)> {
        let asked = match locale {
            Locale::Uz => &self.uz,
            Locale::Ru => &self.ru,
            Locale::En => &self.en,
        };
        if !asked.is_empty() {
            Some((asked, locale))
        } else if !self.uz.is_empty() {
            Some((&self.uz, Locale::Uz))
        } else {
            None
        }
    }
}

/// A teacher's public profile as the teacher and administrators see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeacherProfile {
    /// The teacher.
    pub user_id: Uuid,
    /// The address: `/teachers/<slug>`.
    pub slug: String,
    /// Whether the teacher wants the page shown.
    pub public: bool,
    /// Whether an administrator took the page down.
    pub hidden_by_admin: bool,
    /// The photo: an uploaded image.
    pub photo_media_id: Option<Uuid>,
    /// The texts.
    pub bio: TeacherBio,
    /// Last change.
    pub updated_at: OffsetDateTime,
}

/// What a teacher saves; already checked ([`crate::domain::teacher_slug`],
/// [`crate::domain::clean_bio`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeacherProfileDraft {
    /// The address.
    pub slug: String,
    /// Show the page.
    pub public: bool,
    /// The photo.
    pub photo_media_id: Option<Uuid>,
    /// The texts.
    pub bio: TeacherBio,
}

/// A teacher's page as everyone may see it. `user_id` is for the module that builds the page
/// (courses, live lessons) and is never sent to readers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicTeacher {
    /// The teacher.
    pub user_id: Uuid,
    /// The address.
    pub slug: String,
    /// Display name.
    pub name: String,
    /// The photo.
    pub photo_media_id: Option<Uuid>,
    /// The texts.
    pub bio: TeacherBio,
}

/// The teachers' public profiles (implemented by [`crate::PgTeacherProfiles`]).
#[async_trait::async_trait]
pub trait TeacherProfiles: Send + Sync + 'static {
    /// The user's own profile; `None` until they saved one.
    async fn own(&self, user: Uuid) -> anyhow::Result<Option<TeacherProfile>>;
    /// Creates or replaces the user's profile (`hidden_by_admin` stays as it is). `None` when
    /// another teacher has the slug.
    async fn save(
        &self,
        user: Uuid,
        draft: &TeacherProfileDraft,
    ) -> anyhow::Result<Option<TeacherProfile>>;
    /// The page at `slug`, only while it is public, not hidden by an administrator, and its
    /// account is not blocked and still has the `teacher` role as the profile stores it (D-114).
    async fn public_by_slug(&self, slug: &str) -> anyhow::Result<Option<PublicTeacher>>;
    /// Hides or shows a profile on an administrator's word. `false` when the user has none. Runs
    /// in the caller's transaction (the admin module commits it with its audit entry).
    async fn set_hidden(
        &self,
        conn: &mut sqlx::PgConnection,
        user: Uuid,
        hidden: bool,
    ) -> anyhow::Result<bool>;
}

/// An invite code of the closed beta, without the code itself: only its hash is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteCode {
    /// Id (UUIDv7).
    pub id: Uuid,
    /// Whom it is for, in the administrator's words.
    pub note: String,
    /// Uses it allows.
    pub max_uses: i32,
    /// Uses taken, a sign-up that is under way included.
    pub used: i32,
    /// End of its life.
    pub expires_at: OffsetDateTime,
    /// The administrator who made it.
    pub created_by: Uuid,
    /// Creation.
    pub created_at: OffsetDateTime,
    /// When it was taken back.
    pub revoked_at: Option<OffsetDateTime>,
}

impl InviteCode {
    /// What the code is good for at `now`.
    pub fn status(&self, now: OffsetDateTime) -> InviteCodeStatus {
        if self.revoked_at.is_some() {
            InviteCodeStatus::Revoked
        } else if self.used >= self.max_uses {
            InviteCodeStatus::UsedUp
        } else if self.expires_at <= now {
            InviteCodeStatus::Expired
        } else {
            InviteCodeStatus::Active
        }
    }
}

/// An invite code to make; already checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteCodeDraft {
    /// Whom it is for.
    pub note: String,
    /// Uses it allows.
    pub max_uses: i32,
    /// Days it lives.
    pub days: i32,
}

/// An account that came in with a code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteUse {
    /// The account.
    pub user_id: Uuid,
    /// Its display name.
    pub display_name: String,
    /// Its e-mail.
    pub email: Option<String>,
    /// `invited` until the first sign-in.
    pub status: AccountStatus,
    /// When the person signed up.
    pub at: OffsetDateTime,
}

/// The invite codes of the closed beta (admin module).
#[async_trait::async_trait]
pub trait InviteCodes: Send + Sync + 'static {
    /// Makes a code and returns it with its text, which is stored nowhere. Runs in the caller's
    /// transaction (the admin module commits it with its audit entry).
    async fn create(
        &self,
        conn: &mut sqlx::PgConnection,
        by: Uuid,
        draft: &InviteCodeDraft,
    ) -> anyhow::Result<(InviteCode, String)>;
    /// Codes, newest first, older than `before`.
    async fn codes(&self, before: Option<Uuid>, fetch: i64) -> anyhow::Result<Vec<InviteCode>>;
    /// One code.
    async fn code(&self, id: Uuid) -> anyhow::Result<Option<InviteCode>>;
    /// The accounts that came in with a code, newest first.
    async fn uses(&self, code: Uuid) -> anyhow::Result<Vec<InviteUse>>;
    /// Takes a code back; accounts made with it stay. `false` when there is no such code or it is
    /// revoked already. Runs in the caller's transaction.
    async fn revoke(&self, conn: &mut sqlx::PgConnection, id: Uuid) -> anyhow::Result<bool>;
}

/// The audit log as signing up with a code writes it (implemented by the admin module, which owns
/// the log). The actor is the server itself.
#[async_trait::async_trait]
pub trait SignUpAudit: Send + Sync + 'static {
    /// A sign-up with `code` begins: the `pending` entry `entry`, in the transaction that takes
    /// the use.
    async fn begin(
        &self,
        conn: &mut sqlx::PgConnection,
        entry: Uuid,
        code: Uuid,
    ) -> anyhow::Result<()>;
    /// It ended: with the account `user`, or (`None`) with nothing made and the use given back.
    async fn end(
        &self,
        conn: &mut sqlx::PgConnection,
        entry: Uuid,
        user: Option<Uuid>,
    ) -> anyhow::Result<()>;
    /// The e-mail with the link went out to the new account, or did not.
    async fn mailed(&self, user: Uuid, sent: bool) -> anyhow::Result<()>;
}
