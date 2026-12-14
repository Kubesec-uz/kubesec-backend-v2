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
