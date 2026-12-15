//! What other modules may use: profile reads and the events this module emits.

use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::Locale;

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
    /// Whether an administrator blocked the account.
    pub blocked: bool,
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
    /// Only blocked (`true`) or only active (`false`) accounts.
    pub blocked: Option<bool>,
    /// Only these ids.
    pub only: Option<Vec<Uuid>>,
    /// Not these ids.
    pub except: Vec<Uuid>,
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
