//! PostgreSQL access to the `accounts` schema.

use std::sync::Arc;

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
use crate::identity::{IdentityAdmin, IdentityError, Role};
use crate::texts;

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
    /// Roles out of [`Role`], as of `roles_at`.
    pub roles: Vec<String>,
    /// When Keycloak had these roles: the `iat` of the token they came from, or the time of an
    /// administrator's change.
    pub roles_at: Option<OffsetDateTime>,
}

impl ProfileRow {
    fn token_facts(&self) -> TokenFacts<'_> {
        TokenFacts {
            invited: self.invited,
            email: self.email.as_deref(),
            roles: &self.roles,
            roles_at: self.roles_at,
        }
    }
}

/// The caller's roles out of [`Role`], as profiles store them.
fn token_roles(user: &AuthUser) -> Vec<String> {
    Role::names(|role| user.has_role(role.as_str()))
}

/// What a stored profile keeps from the caller's tokens.
struct TokenFacts<'a> {
    invited: bool,
    email: Option<&'a str>,
    roles: &'a [String],
    roles_at: Option<OffsetDateTime>,
}

impl TokenFacts<'_> {
    /// True when the token brings what the profile does not have yet: an invitation to accept,
    /// another e-mail, or other roles in a token issued after the stored ones. An older token
    /// (still in use, or from before an administrator's change) never takes roles back.
    fn behind(&self, user: &AuthUser) -> bool {
        let email = user.email.is_some() && self.email != user.email.as_deref();
        let newer = user
            .issued_at
            .is_some_and(|issued| self.roles_at.is_none_or(|at| issued > at));
        self.invited || email || (newer && self.roles != token_roles(user).as_slice())
    }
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
                   profile_public, created_at, invited_at IS NOT NULL AS "invited!", roles,
                   roles_at
            FROM accounts.profiles WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The caller's profile, created on first use in the language chosen on the sign-in page (the
    /// token's `locale`, D-199), else in `locale` (the first request's language, D-202). An
    /// invited account has a profile already, in the invitation's language; its first
    /// call accepts the invitation. Either way `user.registered` is emitted once. Keeps the stored
    /// e-mail and roles in step with the token (roles only from a newer token); never changes the
    /// language.
    pub(crate) async fn ensure_profile(
        &self,
        user: &AuthUser,
        locale: Locale,
    ) -> anyhow::Result<ProfileRow> {
        if let Some(row) = self.find(user.id).await?
            && !row.token_facts().behind(user)
        {
            return Ok(row);
        }
        let locale = user.locale.unwrap_or(locale);
        let mut tx = self.pool.begin().await?;
        let display_name = initial_display_name(user.name.as_deref(), user.email.as_deref());
        // The comparison of the times is in the statement, so an administrator's change that
        // commits in between is not overwritten by an older token.
        let row = sqlx::query!(
            r#"
            INSERT INTO accounts.profiles AS p (id, email, display_name, roles, roles_at, locale)
            VALUES ($1, $2, $3, $4, $5, $6)
            ON CONFLICT (id) DO UPDATE
              SET email = coalesce(EXCLUDED.email, p.email),
                  updated_at = CASE WHEN p.email IS DISTINCT FROM coalesce(EXCLUDED.email, p.email)
                                    THEN now() ELSE p.updated_at END,
                  roles = CASE WHEN EXCLUDED.roles_at > coalesce(p.roles_at, '-infinity')
                               THEN EXCLUDED.roles ELSE p.roles END,
                  roles_at = greatest(p.roles_at, EXCLUDED.roles_at)
            RETURNING (xmax = 0) AS "inserted!"
            "#,
            user.id,
            user.email,
            display_name,
            &token_roles(user),
            user.issued_at,
            locale.as_str(),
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
                      profile_public, created_at, invited_at IS NOT NULL AS "invited!", roles,
                      roles_at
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
                      profile_public, created_at, invited_at IS NOT NULL AS "invited!", roles,
                      roles_at
            "#,
            id,
            locale.map(|l| l.as_str()),
            profile_public,
        )
        .fetch_one(&self.pool)
        .await?)
    }

    /// What the gate needs to know about the caller's profile; `None` when there is none yet.
    async fn gate_view(&self, id: Uuid) -> anyhow::Result<Option<GateView>> {
        Ok(sqlx::query_as!(
            GateView,
            r#"
            SELECT blocked_at IS NOT NULL AS "blocked!", invited_at IS NOT NULL AS "invited!", email,
                   roles, roles_at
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
    roles: Vec<String>,
    roles_at: Option<OffsetDateTime>,
}

impl GateView {
    fn token_facts(&self) -> TokenFacts<'_> {
        TokenFacts {
            invited: self.invited,
            email: self.email.as_deref(),
            roles: &self.roles,
            roles_at: self.roles_at,
        }
    }
}

/// The closed beta as the gate enforces it: Keycloak's registration is closed, and should an
/// account be made there all the same, it gets no profile here (D-290).
#[derive(Clone)]
pub struct InviteOnly {
    since: OffsetDateTime,
    identity: Option<Arc<dyn IdentityAdmin>>,
}

impl std::fmt::Debug for InviteOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InviteOnly")
            .field("since", &self.since)
            .finish_non_exhaustive()
    }
}

impl InviteOnly {
    /// On since that moment ([`crate::record_invite_only`]); `identity` tells how old an account
    /// is (`None`: nothing is known, so no account is let in).
    pub fn new(since: OffsetDateTime, identity: Option<Arc<dyn IdentityAdmin>>) -> Self {
        Self { since, identity }
    }

    /// Whether an account without a profile may have one. Everybody who was invited has a profile
    /// already. The others are let in when the account is older than the beta, or has a staff
    /// role, which only an administrator can have given.
    async fn check(&self, user: &AuthUser) -> Result<(), ApiError> {
        if !token_roles(user).is_empty() {
            return Ok(());
        }
        let Some(identity) = &self.identity else {
            return Err(ApiError::InviteOnly);
        };
        match identity.identity(user.id).await {
            Ok(account) if account.created_at.is_some_and(|at| at < self.since) => Ok(()),
            Ok(_) | Err(IdentityError::NotFound) => {
                tracing::warn!(user = %user.id, "closed beta: refused an account nobody invited; is registration open in Keycloak?");
                Err(ApiError::InviteOnly)
            }
            Err(error) => {
                tracing::error!(error = %format!("{error:#}"), "closed beta: the identity provider cannot tell how old an account is");
                Err(ApiError::Unavailable(texts::sign_up_unavailable()))
            }
        }
    }
}

/// Runs for every authenticated request of every module (installed on the authenticator):
/// creates the caller's profile at their first request (during the closed beta only for those who
/// may have one, [`InviteOnly`]), which emits `user.registered` once and
/// with it the "confirm your e-mail" message; accepts a pending invitation; keeps the stored
/// e-mail and roles in step with the token; rejects blocked accounts. One primary-key read when
/// there is nothing to do.
#[derive(Debug, Clone)]
pub struct AccountGate {
    db: PgAccounts,
    invite_only: Option<InviteOnly>,
}

impl AccountGate {
    /// The gate over the profiles; `invite_only` while the closed beta is on.
    pub fn new(db: PgAccounts, invite_only: Option<InviteOnly>) -> Self {
        Self { db, invite_only }
    }
}

impl UserGate for AccountGate {
    fn admit<'a>(
        &'a self,
        user: &'a AuthUser,
        locale: Locale,
    ) -> futures::future::BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let view = self.db.gate_view(user.id).await?;
            if view.is_none()
                && let Some(beta) = &self.invite_only
            {
                beta.check(user).await?;
            }
            if view.as_ref().is_none_or(|v| v.token_facts().behind(user)) {
                self.db.ensure_profile(user, locale).await?;
            }
            if view.is_some_and(|v| v.blocked) {
                Err(ApiError::AccountBlocked)
            } else {
                Ok(())
            }
        })
    }
}
