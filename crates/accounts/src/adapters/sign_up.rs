//! Signing up with an invite code while the closed beta is on (D-289): the public
//! `POST /api/v1/sign-up`, which the web app's form calls, and its limits (D-292).

use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse as _, Response};
use platform::error::{ApiError, ApiResult, InvalidField, Problem};
use platform::http::ApiJson;
use platform::i18n::RequestLocale;
use platform::limits::{Window, rate_limited, take};
use platform::visitor::visitor;
use redis::aio::ConnectionManager;
use secrecy::SecretString;
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::PgAccounts;
use super::invites::SignedUp;
use crate::app::{AccountsQueries as _, SignUpAudit};
use crate::domain::{DISPLAY_NAME_MAX, Locale, check_line, is_person_name};
use crate::identity::{IdentityAdmin, IdentityError, LinkPurpose, NewIdentity};
use crate::texts;

/// Window of the three limits below, in milliseconds: 15 minutes.
pub const SIGN_UP_WINDOW_MS: u64 = 900_000;
/// Tries from one visitor's address: a hundred people behind one address, three tries each.
pub const SIGN_UPS_PER_VISITOR: u32 = 300;
/// Tries of everybody whose address the web app did not vouch for, together: requests sent to
/// core-api itself, whatever their headers say.
pub const SIGN_UPS_UNVOUCHED: u32 = 60;
/// Tries in all.
pub const SIGN_UPS_TOTAL: u32 = 1000;

/// The counts, in Redis, and the secret the web app vouches with.
#[derive(Clone)]
pub struct SignUpLimits {
    redis: ConnectionManager,
    prefix: String,
    web_secret: Option<SecretString>,
}

impl std::fmt::Debug for SignUpLimits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignUpLimits")
            .field("prefix", &self.prefix)
            .field("vouched", &self.web_secret.is_some())
            .finish_non_exhaustive()
    }
}

impl SignUpLimits {
    /// The counts under `prefix` (`KUBESEC_REDIS_PREFIX`). Without a `web_secret` nobody can
    /// vouch for an address, and all tries share one count.
    pub fn new(
        redis: ConnectionManager,
        prefix: impl Into<String>,
        web_secret: Option<SecretString>,
    ) -> Self {
        Self {
            redis,
            prefix: prefix.into(),
            web_secret,
        }
    }

    /// Takes one try: `None` when it may go on, else the milliseconds to wait.
    async fn take(&self, headers: &HeaderMap) -> anyhow::Result<Option<u64>> {
        let window = |name: String, max| Window {
            key: format!("{}:sign-up:{name}", self.prefix),
            millis: SIGN_UP_WINDOW_MS,
            max,
        };
        let who = match visitor(headers, self.web_secret.as_ref()) {
            Some(address) => window(format!("visitor:{address}"), SIGN_UPS_PER_VISITOR),
            None => window("unvouched".to_owned(), SIGN_UPS_UNVOUCHED),
        };
        take(
            &self.redis,
            [who, window("total".to_owned(), SIGN_UPS_TOTAL)],
        )
        .await
    }
}

/// State of the sign-up route.
#[derive(Clone)]
pub struct SignUpState {
    db: PgAccounts,
    identity: Option<Arc<dyn IdentityAdmin>>,
    audit: Arc<dyn SignUpAudit>,
    limits: SignUpLimits,
    on: bool,
}

impl std::fmt::Debug for SignUpState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignUpState")
            .field("on", &self.on)
            .finish_non_exhaustive()
    }
}

impl SignUpState {
    /// State over the profiles, the identity provider (`None`: not configured, the route answers
    /// 503) and the audit log. `on`: whether the closed beta is on; off, the route answers 404.
    pub fn new(
        db: PgAccounts,
        identity: Option<Arc<dyn IdentityAdmin>>,
        audit: Arc<dyn SignUpAudit>,
        limits: SignUpLimits,
        on: bool,
    ) -> Self {
        Self {
            db,
            identity,
            audit,
            limits,
            on,
        }
    }
}

/// The sign-up route (OpenAPI-annotated).
pub fn sign_up_router() -> OpenApiRouter<SignUpState> {
    OpenApiRouter::new().routes(routes!(sign_up))
}

/// A sign-up with an invite code.
#[derive(Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignUp {
    /// The invite code; spaces, hyphens and case do not matter.
    pub code: String,
    /// The person's name (1–80 characters).
    pub name: String,
    /// E-mail; also the sign-in name.
    pub email: String,
    /// The language of the e-mail, the sign-in pages and the new profile. Absent: the language of
    /// this request (`Accept-Language`, else `uz`).
    #[serde(default)]
    pub locale: Option<Locale>,
}

/// Longest code that is looked at: the code with a separator after every character.
const TYPED_CODE_MAX: usize = 64;
/// Longest e-mail address.
const EMAIL_MAX: usize = 254;

/// The account to create, or every field that is wrong.
fn checked(body: &SignUp, request: Locale) -> Result<NewIdentity, ApiError> {
    let mut errors = Vec::new();
    let code = body.code.trim();
    errors.extend(check_line("code", code, 1, TYPED_CODE_MAX));
    let name = body.name.trim();
    errors.extend(check_line("name", name, 1, DISPLAY_NAME_MAX));
    if !is_person_name(name) {
        errors.push(InvalidField::new("name", "invalid", texts::name_invalid()));
    }
    let email = body.email.trim().to_lowercase();
    if email.len() > EMAIL_MAX
        || !email.is_ascii()
        || !validator::ValidateEmail::validate_email(&email)
    {
        errors.push(InvalidField::new("email", "email", texts::email_invalid()));
    }
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    // The first word is the first name, the rest the last name, as on the registration form.
    let (first, last) = name.split_once(char::is_whitespace).unwrap_or((name, ""));
    Ok(NewIdentity {
        email,
        first_name: first.to_owned(),
        last_name: last.trim().to_owned(),
        locale: body.locale.unwrap_or(request),
    })
}

/// Signs up with an invite code, while the closed beta is on.
///
/// Creates an ordinary learner's account without a password and e-mails a link that confirms the
/// address and sets one. The answer is the same when the address has an account already; then
/// nothing is sent, and the code keeps its use. A wrong, used-up, expired or revoked code gets one
/// answer. Without the beta the route answers 404 and people register on the sign-in page.
#[utoipa::path(
    post, path = "/api/v1/sign-up", tag = "accounts",
    request_body = SignUp,
    responses(
        (status = 202, description = "Taken: if the address has no account yet, the e-mail is on its way"),
        (status = 400, description = "Malformed JSON", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`sign-up-off`: the closed beta is off", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invite-code-invalid`, or invalid fields", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many tries; `Retry-After` says when to come back", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The identity provider is not configured or does not answer", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn sign_up(
    State(state): State<SignUpState>,
    headers: HeaderMap,
    RequestLocale(locale): RequestLocale,
    ApiJson(body): ApiJson<SignUp>,
) -> ApiResult<Response> {
    if !state.on {
        return Err(ApiError::not_found(texts::sign_up_by_code_off()).with_code("sign-up-off"));
    }
    let Some(identity) = state.identity.clone() else {
        return Err(ApiError::Unavailable(texts::sign_up_unavailable()));
    };
    let new = checked(&body, locale)?;
    if let Some(wait) = state.limits.take(&headers).await? {
        return Ok(rate_limited(wait.div_ceil(1000)));
    }
    // A task of its own: a visitor who closes the page, or the request's timeout, does not cut
    // the work off between Keycloak and the database.
    let work = tokio::spawn(async move { state.run(identity, &body.code, new).await });
    work.await
        .map_err(|error| ApiError::Internal(error.into()))??;
    Ok(StatusCode::ACCEPTED.into_response())
}

impl SignUpState {
    async fn run(
        &self,
        identity: Arc<dyn IdentityAdmin>,
        code: &str,
        new: NewIdentity,
    ) -> ApiResult<()> {
        let audit = self.audit.as_ref();
        let Some(taken) = self.db.take_use(code, audit).await? else {
            return Err(ApiError::Unprocessable(texts::invite_code_invalid())
                .with_code("invite-code-invalid"));
        };
        let account = async {
            let Some(id) = self.account(identity.as_ref(), &new).await? else {
                return Ok(None);
            };
            let name = format!("{} {}", new.first_name, new.last_name);
            let account = SignedUp {
                id,
                email: &new.email,
                display_name: name.trim(),
                locale: new.locale,
            };
            let stored = self.db.finish_use(taken, &account, audit).await?;
            Ok::<_, ApiError>(stored.then_some(id))
        }
        .await;
        let made = match account {
            Ok(Some(id)) => id,
            // The address has an account. The answer does not say so.
            Ok(None) => {
                self.db.return_use(taken, audit).await?;
                return Ok(());
            }
            Err(error) => {
                if let Err(undo) = self.db.return_use(taken, audit).await {
                    tracing::error!(sign_up = %taken.id, error = %format!("{undo:#}"), "an invite code's use was not given back; it is after ten minutes");
                }
                return Err(error);
            }
        };
        // After the answer: how long sending takes would tell that the address was new.
        let audit = self.audit.clone();
        tokio::spawn(async move {
            let sent = identity.send_link(made, LinkPurpose::Invite).await;
            if let Err(error) = &sent {
                tracing::error!(user = %made, error = %format!("{error:#}"), "sign-up: the e-mail was not sent; \"forgot password\" on the sign-in page sends a new link");
            }
            if let Err(error) = audit.mailed(made, sent.is_ok()).await {
                tracing::error!(user = %made, error = %format!("{error:#}"), "sign-up: audit entry not written");
            }
        });
        Ok(())
    }

    /// The new account's id; `None` when the address belongs to somebody already.
    async fn account(
        &self,
        identity: &dyn IdentityAdmin,
        new: &NewIdentity,
    ) -> ApiResult<Option<Uuid>> {
        match identity.create(new).await {
            Ok(id) => Ok(Some(id)),
            Err(IdentityError::EmailTaken) => self.left_over(identity, new).await,
            Err(error) => Err(refused(error)),
        }
    }

    /// The rest of a sign-up that was cut off after Keycloak made the account: it has no profile
    /// and no password, so nobody has used it, and this sign-up finishes it. Any other account
    /// with the address is somebody's.
    async fn left_over(
        &self,
        identity: &dyn IdentityAdmin,
        new: &NewIdentity,
    ) -> ApiResult<Option<Uuid>> {
        let Some(id) = identity.find_by_email(&new.email).await.map_err(refused)? else {
            return Ok(None);
        };
        if self.db.profile(id).await?.is_some()
            || identity.has_credentials(id).await.map_err(refused)?
        {
            return Ok(None);
        }
        identity.set_locale(id, new.locale).await.map_err(refused)?;
        Ok(Some(id))
    }
}

fn refused(error: IdentityError) -> ApiError {
    match error {
        IdentityError::Rejected(reason) => {
            tracing::warn!(%reason, "sign-up: the identity provider refused the data");
            ApiError::Unprocessable(texts::sign_up_refused())
        }
        IdentityError::Unavailable(cause) => {
            tracing::error!(error = %format!("{cause:#}"), "sign-up: Keycloak Admin API call failed");
            ApiError::Unavailable(texts::sign_up_unavailable())
        }
        other @ (IdentityError::NotFound | IdentityError::EmailTaken) => {
            ApiError::Internal(other.into())
        }
    }
}
