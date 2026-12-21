//! Whether a person has confirmed their e-mail address, and the message that asks them to.
//!
//! Registration signs a person in at once; the address is confirmed later through a link. The
//! identity provider knows whether that happened and sends the message; this module decides when.

use std::sync::Arc;

use futures::future::BoxFuture;
use platform::auth::AuthUser;
use platform::outbox::{EventEnvelope, EventHandler, claim};
use uuid::Uuid;

use super::db::PgAccounts;
use crate::SCHEMA;
use crate::app::{AccountsQueries as _, UserRegistered};
use crate::domain::Locale;
use crate::identity::{IdentityAdmin, IdentityError, LinkPurpose};

/// Seconds between two messages to the same person.
pub const RESEND_AFTER_SECONDS: i32 = 60;

/// What happened to a request for the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationMail {
    /// The identity provider sent it.
    Sent,
    /// The address is confirmed already; nothing was sent.
    AlreadyConfirmed,
    /// The last message is less than [`RESEND_AFTER_SECONDS`] old; nothing was sent.
    TooSoon,
    /// No identity provider is configured; nothing was sent.
    Off,
}

/// E-mail confirmation of the people who use the product.
#[derive(Clone)]
pub struct EmailVerification {
    db: PgAccounts,
    identity: Option<Arc<dyn IdentityAdmin>>,
}

impl std::fmt::Debug for EmailVerification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmailVerification")
            .field("configured", &self.identity.is_some())
            .finish_non_exhaustive()
    }
}

impl EmailVerification {
    /// Over the profiles and the identity provider (`None`: nothing can be asked or sent).
    pub fn new(db: PgAccounts, identity: Option<Arc<dyn IdentityAdmin>>) -> Self {
        Self { db, identity }
    }

    /// Whether the caller's address is confirmed. A token that says "yes" is believed. A token
    /// that says "no" may be older than the confirmation, so the identity provider is asked.
    pub async fn confirmed(&self, user: &AuthUser) -> Result<bool, IdentityError> {
        if user.email_verified {
            return Ok(true);
        }
        match &self.identity {
            Some(identity) => Ok(identity.identity(user.id).await?.email_verified),
            None => Ok(false),
        }
    }

    /// Asks the identity provider to send the "confirm your e-mail" message, at most once per
    /// [`RESEND_AFTER_SECONDS`] and only while the address is unconfirmed.
    pub async fn send(&self, user: Uuid) -> Result<VerificationMail, IdentityError> {
        let Some(identity) = &self.identity else {
            return Ok(VerificationMail::Off);
        };
        if identity.identity(user).await?.email_verified {
            return Ok(VerificationMail::AlreadyConfirmed);
        }
        let Some(previous) = self
            .db
            .start_verification_mail(user)
            .await
            .map_err(IdentityError::Unavailable)?
        else {
            return Ok(VerificationMail::TooSoon);
        };
        if let Err(error) = identity.send_link(user, LinkPurpose::VerifyEmail).await {
            // Nothing went out: the person may try again at once.
            if let Err(undo) = self.db.reset_verification_mail(user, previous.at).await {
                tracing::warn!(error = %format!("{undo:#}"), "could not reset the resend timer");
            }
            return Err(error);
        }
        Ok(VerificationMail::Sent)
    }

    /// Gives the identity provider the person's new language, so its pages and e-mails (reset
    /// password and the others) follow the profile (D-202). Best effort: the profile has the
    /// language already, and a failure is logged, not returned.
    pub async fn sync_locale(&self, user: Uuid, locale: Locale) {
        let Some(identity) = &self.identity else {
            return;
        };
        if let Err(error) = identity.set_locale(user, locale).await {
            tracing::warn!(%user, %locale, error = %format!("{error:#}"), "could not give the identity provider the new language");
        }
    }
}

/// Sends the first "confirm your e-mail" message when a person has registered.
#[derive(Debug, Clone)]
pub struct VerifyEmailConsumer {
    db: PgAccounts,
    verification: EmailVerification,
}

impl VerifyEmailConsumer {
    const NAME: &'static str = "accounts.verify-email";

    /// A consumer over the profiles and the identity provider.
    pub fn new(db: PgAccounts, verification: EmailVerification) -> Self {
        Self { db, verification }
    }

    async fn apply(&self, event: &EventEnvelope) -> anyhow::Result<()> {
        let registered: UserRegistered = event.decode()?;
        // The inbox row and the message succeed or fail together: a failed send rolls the row
        // back, and the relay delivers the event again.
        let mut tx = self.db.pool.begin().await?;
        if !claim(&mut tx, SCHEMA, Self::NAME, event.id).await? {
            return Ok(());
        }
        // The identity provider writes in the account's `locale`, else in the realm's default
        // (Uzbek). Someone who signed up from the Russian or English site has none: give it the
        // profile's language first (D-199). Best effort, as every language change.
        if let Some(profile) = self.db.profile(registered.user_id).await? {
            self.verification
                .sync_locale(registered.user_id, profile.locale)
                .await;
        }
        match self.verification.send(registered.user_id).await {
            Ok(outcome) => {
                tracing::info!(user = %registered.user_id, ?outcome, "e-mail confirmation after registration");
            }
            // The account is gone from the identity provider: there is nobody to write to.
            Err(IdentityError::NotFound) => {
                tracing::warn!(user = %registered.user_id, "registered user is unknown to the identity provider");
            }
            Err(error) => return Err(error.into()),
        }
        tx.commit().await?;
        Ok(())
    }
}

impl EventHandler for VerifyEmailConsumer {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn event_types(&self) -> &'static [&'static str] {
        use platform::outbox::DomainEvent as _;
        &[UserRegistered::TYPE]
    }

    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(self.apply(event))
    }
}
