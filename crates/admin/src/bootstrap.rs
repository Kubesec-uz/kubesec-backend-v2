//! The first administrator (D-116). A new installation has no account with `kubesec-admin`, and
//! nobody to invite one. When `KUBESEC_BOOTSTRAP_ADMIN_EMAIL` is set and no administrator exists,
//! core-api creates that one account in Keycloak at start: no password, the role, and the
//! set-password invitation by e-mail. Keycloak asks for a one-time code at the first sign-in, as
//! for all staff (D-62).
//!
//! Several instances may start at once: a PostgreSQL advisory lock lets one of them work and the
//! others then find the administrator. An account that exists already is never changed (taking it
//! over would give the role to whoever registered the address first). If a start stops after
//! Keycloak created the account, its `pending` audit entry names the account, and the next start
//! finishes it.

use std::sync::Arc;

use accounts::app::{AccountsAdmin, UserFilter};
use accounts::domain::Locale;
use accounts::identity::{IdentityAdmin, IdentityError, LinkPurpose, NewIdentity, Role};
use platform::config::{ConfigError, var};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::adapters::db::{Outcome, PgAdmin};

/// The actor of what core-api does by itself in the audit log: the nil UUID.
pub const SYSTEM_ACTOR: Uuid = Uuid::nil();

const EMAIL_VAR: &str = "KUBESEC_BOOTSTRAP_ADMIN_EMAIL";
const NAME_VAR: &str = "KUBESEC_BOOTSTRAP_ADMIN_NAME";
/// The name when `KUBESEC_BOOTSTRAP_ADMIN_NAME` is empty; the person can change it later.
const DEFAULT_NAME: &str = "Administrator";

/// The administrator to create: `KUBESEC_BOOTSTRAP_ADMIN_EMAIL` and, optionally,
/// `KUBESEC_BOOTSTRAP_ADMIN_NAME` ("First Last"; the last name may be left out).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapAdmin {
    email: String,
    first_name: String,
    last_name: String,
}

impl BootstrapAdmin {
    /// Reads the two variables; `None` when the e-mail is empty.
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        Self::from_values(var(EMAIL_VAR)?.as_deref(), var(NAME_VAR)?.as_deref())
    }

    /// The administrator from the variables' values; `None` when the e-mail is empty.
    pub fn from_values(
        email: Option<&str>,
        name: Option<&str>,
    ) -> Result<Option<Self>, ConfigError> {
        let Some(email) = email.map(str::trim).filter(|e| !e.is_empty()) else {
            return Ok(None);
        };
        let email = email.to_lowercase();
        if email.len() > 254 || !validator::ValidateEmail::validate_email(&email) {
            return Err(invalid(EMAIL_VAR, "not an e-mail address"));
        }
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        let name = name.unwrap_or(DEFAULT_NAME);
        // The first word is the first name, the rest the last name (as the registration form).
        let (first, last) = name.split_once(char::is_whitespace).unwrap_or((name, ""));
        let last = last.trim();
        // The limits of an invited account's names (`POST /admin/users`).
        if first.chars().count() > 100 || last.chars().count() > 100 {
            return Err(invalid(NAME_VAR, "a name longer than 100 characters"));
        }
        Ok(Some(Self {
            email,
            first_name: first.to_owned(),
            last_name: last.to_owned(),
        }))
    }

    /// The e-mail.
    pub fn email(&self) -> &str {
        &self.email
    }

    fn display_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name)
            .trim()
            .to_owned()
    }
}

fn invalid(name: &str, reason: &str) -> ConfigError {
    ConfigError::Invalid {
        name: name.to_owned(),
        reason: reason.to_owned(),
    }
}

/// What a start did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootstrapOutcome {
    /// `KUBESEC_BOOTSTRAP_ADMIN_EMAIL` is empty.
    NotWanted,
    /// Keycloak's Admin API is not configured, so no account can be created.
    NoIdentityProvider,
    /// An account that is not blocked has `kubesec-admin` (it may still be invited).
    AdminExists,
    /// Keycloak has an account with this e-mail; it is left as it is.
    EmailTaken,
    /// The account was created (or a stopped start finished); `invited` tells whether the
    /// invitation went out.
    Created {
        /// Keycloak id.
        id: Uuid,
        /// Whether Keycloak sent the set-password e-mail.
        invited: bool,
    },
}

/// Creates the first administrator; see the module documentation.
#[derive(Clone)]
pub struct Bootstrap {
    db: PgAdmin,
    accounts: Arc<dyn AccountsAdmin>,
    identity: Option<Arc<dyn IdentityAdmin>>,
}

impl std::fmt::Debug for Bootstrap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bootstrap").finish_non_exhaustive()
    }
}

impl Bootstrap {
    /// Over the audit log's pool, account administration and Keycloak (`None` when not configured).
    pub fn new(
        pool: PgPool,
        accounts: Arc<dyn AccountsAdmin>,
        identity: Option<Arc<dyn IdentityAdmin>>,
    ) -> Self {
        Self {
            db: PgAdmin::new(pool),
            accounts,
            identity,
        }
    }

    /// One attempt; it logs what it did. An error (Keycloak or the database unreachable) leaves
    /// nothing that a later attempt could not finish.
    pub async fn run(&self, wanted: Option<&BootstrapAdmin>) -> anyhow::Result<BootstrapOutcome> {
        let Some(wanted) = wanted else {
            return Ok(BootstrapOutcome::NotWanted);
        };
        let Some(identity) = self.identity.as_deref() else {
            tracing::warn!(
                "{EMAIL_VAR} is set, but Keycloak's Admin API is not (KUBESEC_KEYCLOAK_CLIENT_SECRET): \
                 no administrator created"
            );
            return Ok(BootstrapOutcome::NoIdentityProvider);
        };
        // Held until this attempt ends: other instances wait here, then see its administrator.
        let lock = self.db.bootstrap_lock().await?;
        let outcome = self.locked(identity, wanted).await?;
        lock.release().await?;
        match outcome {
            BootstrapOutcome::AdminExists => tracing::info!(
                "bootstrap administrator: an administrator exists, nothing to do ({EMAIL_VAR} can \
                 be removed)"
            ),
            BootstrapOutcome::EmailTaken => tracing::warn!(
                "bootstrap administrator: an account with the e-mail in {EMAIL_VAR} exists and is \
                 not changed; give it the kubesec-admin role in the Keycloak console, or use another \
                 address"
            ),
            BootstrapOutcome::Created { id, invited: true } => tracing::info!(
                user = %id,
                "bootstrap administrator created; the set-password invitation was sent"
            ),
            BootstrapOutcome::Created { id, invited: false } => tracing::error!(
                user = %id,
                "bootstrap administrator created, but Keycloak could not send the invitation; fix \
                 its e-mail settings, then use \"forgot password\" on the sign-in page with that \
                 address"
            ),
            BootstrapOutcome::NotWanted | BootstrapOutcome::NoIdentityProvider => {}
        }
        Ok(outcome)
    }

    async fn locked(
        &self,
        identity: &dyn IdentityAdmin,
        wanted: &BootstrapAdmin,
    ) -> anyhow::Result<BootstrapOutcome> {
        let admins = UserFilter {
            role: Some(Role::KubesecAdmin),
            without_blocked: true,
            ..UserFilter::default()
        };
        if !self.accounts.users(&admins, None, 1).await?.is_empty() {
            return Ok(BootstrapOutcome::AdminExists);
        }

        let (intent, id) = match self.unfinished(identity).await? {
            Some(found) => found,
            None => {
                let intent = self
                    .db
                    .intent(
                        SYSTEM_ACTOR,
                        "admin.bootstrap",
                        "user:new".to_owned(),
                        json!({ "email": wanted.email, "roles": [Role::KubesecAdmin.as_str()] }),
                    )
                    .await?;
                let new = NewIdentity {
                    email: wanted.email.clone(),
                    first_name: wanted.first_name.clone(),
                    last_name: wanted.last_name.clone(),
                    // The first administrator's pages and invitation: the default language.
                    locale: Locale::default(),
                };
                match identity.create(&new).await {
                    Ok(id) => {
                        // From here on the entry names the account: a later start finishes it.
                        intent.retarget(format!("user:{id}")).await?;
                        (intent, id)
                    }
                    Err(error) => {
                        intent.settle(Outcome::Failed).await?;
                        return match error {
                            IdentityError::EmailTaken => Ok(BootstrapOutcome::EmailTaken),
                            other => Err(other.into()),
                        };
                    }
                }
            }
        };

        identity.set_roles(id, &[Role::KubesecAdmin]).await?;
        let mut follow_up = intent.follow_up().await?;
        self.accounts
            .add_invited(
                follow_up.conn(),
                id,
                &wanted.email,
                &wanted.display_name(),
                &[Role::KubesecAdmin],
                Locale::default(),
            )
            .await?;
        follow_up.commit(Some(format!("user:{id}"))).await?;

        let invite = self
            .db
            .intent(SYSTEM_ACTOR, "user.invite", format!("user:{id}"), json!({}))
            .await?;
        let sent = identity.send_link(id, LinkPurpose::Invite).await;
        let outcome = if sent.is_ok() {
            Outcome::Done
        } else {
            Outcome::Failed
        };
        invite.settle(outcome).await?;
        if let Err(error) = &sent {
            tracing::warn!(user = %id, error = %error, "bootstrap administrator: invitation failed");
        }
        Ok(BootstrapOutcome::Created {
            id,
            invited: sent.is_ok(),
        })
    }

    /// The account of a start that stopped after Keycloak created it, with its `pending` entry.
    /// An entry whose account is gone is settled as failed.
    async fn unfinished(
        &self,
        identity: &dyn IdentityAdmin,
    ) -> anyhow::Result<Option<(crate::adapters::db::AuditIntent, Uuid)>> {
        let Some((intent, id)) = self.db.unfinished_bootstrap().await? else {
            return Ok(None);
        };
        match identity.identity(id).await {
            Ok(_) => Ok(Some((intent, id))),
            Err(IdentityError::NotFound) => {
                intent.settle(Outcome::Failed).await?;
                Ok(None)
            }
            Err(other) => Err(other.into()),
        }
    }
}
