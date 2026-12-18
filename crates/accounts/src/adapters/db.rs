//! PostgreSQL access to the `accounts` schema.

use platform::auth::{AuthUser, UserGate};
use platform::error::ApiError;
use platform::outbox::{Actor, enqueue};
use platform::vocab::decode;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::SCHEMA;
use crate::app::{AccountsQueries, ProfileSummary, UserRegistered};
use crate::domain::{AccountStatus, Locale, initial_display_name};

/// Accounts storage.
#[derive(Debug, Clone)]
pub struct PgAccounts {
    pub(crate) pool: PgPool,
}

/// A stored profile.
#[derive(Debug, Clone)]
pub(crate) struct ProfileRow {
    pub id: Uuid,
    pub email: Option<String>,
    pub display_name: String,
    pub headline: Option<String>,
    pub city: Option<String>,
    pub github_username: Option<String>,
    pub skills: Vec<String>,
    pub locale: String,
    pub profile_public: bool,
    pub created_at: OffsetDateTime,
    /// Created by an administrator; the person has not called the API yet.
    pub invited: bool,
}

/// Profile changes; `None` keeps a field, `Some(None)` clears it.
#[derive(Debug, Clone, Default)]
pub(crate) struct ProfileChanges {
    pub display_name: Option<String>,
    pub headline: Option<Option<String>>,
    pub city: Option<Option<String>>,
    pub github_username: Option<Option<String>>,
    pub skills: Option<Vec<String>>,
}

/// When the previous "confirm your e-mail" message went out (`None`: never).
#[derive(Debug, Clone, Copy)]
pub(crate) struct PreviousMail {
    pub at: Option<OffsetDateTime>,
}

impl PgAccounts {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Notes that a "confirm your e-mail" message goes out now, unless the last one is younger
    /// than the resend interval (then `None`). One statement, so two requests cannot both pass.
    pub(crate) async fn start_verification_mail(
        &self,
        user: Uuid,
    ) -> anyhow::Result<Option<PreviousMail>> {
        let row = sqlx::query!(
            r#"
            UPDATE accounts.profiles AS p
            SET verification_sent_at = now()
            FROM (SELECT id, verification_sent_at FROM accounts.profiles WHERE id = $1 FOR UPDATE) AS old
            WHERE p.id = old.id
              AND (old.verification_sent_at IS NULL
                   OR old.verification_sent_at < now() - make_interval(secs => $2::int))
            RETURNING old.verification_sent_at AS previous
            "#,
            user,
            super::verification::RESEND_AFTER_SECONDS,
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| PreviousMail { at: r.previous }))
    }

    /// Puts the time of the last message back after a send that failed.
    pub(crate) async fn reset_verification_mail(
        &self,
        user: Uuid,
        previous: Option<OffsetDateTime>,
    ) -> anyhow::Result<()> {
        sqlx::query!(
            "UPDATE accounts.profiles SET verification_sent_at = $2 WHERE id = $1",
            user,
            previous,
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn find(&self, id: Uuid) -> anyhow::Result<Option<ProfileRow>> {
        Ok(sqlx::query_as!(
            ProfileRow,
            r#"
            SELECT id, email, display_name, headline, city, github_username, skills, locale,
                   profile_public, created_at, invited_at IS NOT NULL AS "invited!"
            FROM accounts.profiles WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The caller's profile, created on first use. An invited account has a profile already; its
    /// first call accepts the invitation. Either way `user.registered` is emitted once. Keeps the
    /// stored e-mail in step with the token.
    pub(crate) async fn ensure_profile(&self, user: &AuthUser) -> anyhow::Result<ProfileRow> {
        if let Some(row) = self.find(user.id).await?
            && !row.invited
            && (user.email.is_none() || row.email == user.email)
        {
            return Ok(row);
        }
        let mut tx = self.pool.begin().await?;
        let display_name = initial_display_name(user.name.as_deref(), user.email.as_deref());
        let row = sqlx::query!(
            r#"
            INSERT INTO accounts.profiles AS p (id, email, display_name)
            VALUES ($1, $2, $3)
            ON CONFLICT (id) DO UPDATE
              SET email = coalesce(EXCLUDED.email, p.email),
                  updated_at = CASE WHEN p.email IS DISTINCT FROM coalesce(EXCLUDED.email, p.email)
                                    THEN now() ELSE p.updated_at END
            RETURNING (xmax = 0) AS "inserted!"
            "#,
            user.id,
            user.email,
            display_name,
        )
        .fetch_one(&mut *tx)
        .await?;
        // The upsert holds the row lock, so concurrent first calls accept one after the other.
        let accepted = sqlx::query!(
            "UPDATE accounts.profiles SET invited_at = NULL WHERE id = $1 AND invited_at IS NOT NULL",
            user.id
        )
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if row.inserted || accepted {
            enqueue(
                &mut tx,
                SCHEMA,
                Actor::User { id: user.id },
                &UserRegistered { user_id: user.id },
            )
            .await?;
        }
        tx.commit().await?;
        self.find(user.id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("profile {} vanished after upsert", user.id))
    }

    pub(crate) async fn update_profile(
        &self,
        id: Uuid,
        c: &ProfileChanges,
    ) -> anyhow::Result<ProfileRow> {
        Ok(sqlx::query_as!(
            ProfileRow,
            r#"
            UPDATE accounts.profiles SET
              display_name = coalesce($2, display_name),
              headline = CASE WHEN $3 THEN $4 ELSE headline END,
              city = CASE WHEN $5 THEN $6 ELSE city END,
              github_username = CASE WHEN $7 THEN $8 ELSE github_username END,
              skills = coalesce($9, skills),
              updated_at = now()
            WHERE id = $1
            RETURNING id, email, display_name, headline, city, github_username, skills, locale,
                      profile_public, created_at, invited_at IS NOT NULL AS "invited!"
            "#,
            id,
            c.display_name.as_deref(),
            c.headline.is_some(),
            c.headline.clone().flatten(),
            c.city.is_some(),
            c.city.clone().flatten(),
            c.github_username.is_some(),
            c.github_username.clone().flatten(),
            c.skills.as_deref(),
        )
        .fetch_one(&self.pool)
        .await?)
    }

    pub(crate) async fn update_settings(
        &self,
        id: Uuid,
        locale: Option<Locale>,
        profile_public: Option<bool>,
    ) -> anyhow::Result<ProfileRow> {
        Ok(sqlx::query_as!(
            ProfileRow,
            r#"
            UPDATE accounts.profiles SET
              locale = coalesce($2, locale),
              profile_public = coalesce($3, profile_public),
              updated_at = now()
            WHERE id = $1
            RETURNING id, email, display_name, headline, city, github_username, skills, locale,
                      profile_public, created_at, invited_at IS NOT NULL AS "invited!"
            "#,
            id,
            locale.map(|l| l.as_str()),
            profile_public,
        )
        .fetch_one(&self.pool)
        .await?)
    }

    /// True when an administrator blocked the account. Unknown users are not blocked.
    /// What the gate needs to know about the caller's profile; `None` when there is none yet.
    async fn gate_view(&self, id: Uuid) -> anyhow::Result<Option<GateView>> {
        Ok(sqlx::query_as!(
            GateView,
            r#"
            SELECT blocked_at IS NOT NULL AS "blocked!", invited_at IS NOT NULL AS "invited!", email
            FROM accounts.profiles WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?)
    }
}

pub(crate) struct SummaryRow {
    pub(crate) id: Uuid,
    pub(crate) display_name: String,
    pub(crate) email: Option<String>,
    pub(crate) locale: String,
    pub(crate) blocked: bool,
    pub(crate) invited: bool,
    pub(crate) profile_public: bool,
    pub(crate) created_at: OffsetDateTime,
}

impl SummaryRow {
    pub(crate) fn into_summary(self) -> anyhow::Result<ProfileSummary> {
        Ok(ProfileSummary {
            id: self.id,
            display_name: self.display_name,
            email: self.email,
            locale: decode(&self.locale)?,
            status: AccountStatus::of(self.blocked, self.invited),
            profile_public: self.profile_public,
            joined_at: self.created_at,
        })
    }
}

#[async_trait::async_trait]
impl AccountsQueries for PgAccounts {
    async fn profile(&self, id: Uuid) -> anyhow::Result<Option<ProfileSummary>> {
        Ok(self.profiles(&[id]).await?.into_iter().next())
    }

    async fn profiles(&self, ids: &[Uuid]) -> anyhow::Result<Vec<ProfileSummary>> {
        let rows = sqlx::query_as!(
            SummaryRow,
            r#"
            SELECT id, display_name, email, locale, blocked_at IS NOT NULL AS "blocked!",
                   invited_at IS NOT NULL AS "invited!", profile_public, created_at
            FROM accounts.profiles WHERE id = ANY($1)
            "#,
            ids
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(SummaryRow::into_summary).collect()
    }
}

struct GateView {
    blocked: bool,
    invited: bool,
    email: Option<String>,
}

/// Runs for every authenticated request of every module (installed on the authenticator):
/// creates the caller's profile at their first request, which emits `user.registered` once and
/// with it the "confirm your e-mail" message; accepts a pending invitation; keeps the stored
/// e-mail in step with the token; rejects blocked accounts. One primary-key read when there is
/// nothing to do.
#[derive(Debug, Clone)]
pub struct AccountGate(pub PgAccounts);

impl UserGate for AccountGate {
    fn admit<'a>(
        &'a self,
        user: &'a AuthUser,
    ) -> futures::future::BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let view = self.0.gate_view(user.id).await?;
            let stale = match &view {
                None => true,
                Some(v) => v.invited || (user.email.is_some() && v.email != user.email),
            };
            if stale {
                self.0.ensure_profile(user).await?;
            }
            if view.is_some_and(|v| v.blocked) {
                Err(ApiError::AccountBlocked)
            } else {
                Ok(())
            }
        })
    }
}
