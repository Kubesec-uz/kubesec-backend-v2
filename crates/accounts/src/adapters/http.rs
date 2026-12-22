//! `/me` and `/me/settings`.

use axum::Json;
use axum::extract::State;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, InvalidField, Problem};
use platform::http::ApiJson;
use platform::i18n::RequestLocale;
use platform::time_fmt::rfc3339;
use platform::vocab::decode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::{PgAccounts, ProfileChanges, ProfileRow};
use super::verification::{EmailVerification, RESEND_AFTER_SECONDS, VerificationMail};
use crate::domain::{
    CITY_MAX, DISPLAY_NAME_MAX, HEADLINE_MAX, Locale, check_line, is_github_username,
    normalize_skills,
};
use crate::identity::IdentityError;
use crate::texts;

/// State of the accounts routes.
#[derive(Debug, Clone)]
pub struct AccountsState {
    pub(crate) db: PgAccounts,
    pub(crate) verification: EmailVerification,
}

impl AccountsState {
    /// State over the given storage and e-mail confirmation.
    pub fn new(db: PgAccounts, verification: EmailVerification) -> Self {
        Self { db, verification }
    }
}

/// The accounts routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<AccountsState> {
    OpenApiRouter::new()
        .routes(routes!(get_me, patch_me))
        .routes(routes!(get_settings, patch_settings))
        .routes(routes!(send_email_verification))
}

/// The signed-in user's profile.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Me {
    /// Keycloak user id.
    pub id: Uuid,
    /// Display name.
    pub display_name: String,
    /// E-mail (from Keycloak).
    pub email: Option<String>,
    /// Whether the e-mail was confirmed when the access token was issued. After a confirmation it
    /// turns `true` with the next token (at most a few minutes); labs check the current state.
    pub email_verified: bool,
    /// One-line headline.
    pub headline: Option<String>,
    /// City.
    pub city: Option<String>,
    /// GitHub username.
    pub github_username: Option<String>,
    /// Skills.
    pub skills: Vec<String>,
    /// Profile creation time (RFC 3339).
    pub joined_at: String,
    /// Realm roles from the access token, sorted.
    pub roles: Vec<String>,
}

fn me(row: ProfileRow, user: &AuthUser) -> Me {
    let mut roles: Vec<String> = user.roles.iter().cloned().collect();
    roles.sort();
    Me {
        id: row.id,
        display_name: row.display_name,
        email: row.email,
        email_verified: user.email_verified,
        headline: row.headline,
        city: row.city,
        github_username: row.github_username,
        skills: row.skills,
        joined_at: rfc3339(row.created_at),
        roles,
    }
}

/// Profile changes. Absent fields are kept; `null` or `""` clears an optional field.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateMe {
    /// 1–80 characters.
    pub display_name: Option<String>,
    /// Up to 120 characters.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub headline: Option<Option<String>>,
    /// Up to 80 characters.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub city: Option<Option<String>>,
    /// A GitHub username.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub github_username: Option<Option<String>>,
    /// Up to 20 skills of 1–40 characters; duplicates are dropped.
    pub skills: Option<Vec<String>>,
}

/// `Some(None)` for null or blank, `Some(Some(trimmed))` otherwise.
fn optional_text(value: Option<Option<String>>) -> Option<Option<String>> {
    value.map(|v| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()))
}

fn validate(body: UpdateMe) -> Result<ProfileChanges, ApiError> {
    let mut errors: Vec<InvalidField> = Vec::new();
    let display_name = body.display_name.map(|s| s.trim().to_owned());
    if let Some(name) = &display_name {
        errors.extend(check_line("displayName", name, 1, DISPLAY_NAME_MAX));
    }
    let headline = optional_text(body.headline);
    if let Some(Some(h)) = &headline {
        errors.extend(check_line("headline", h, 1, HEADLINE_MAX));
    }
    let city = optional_text(body.city);
    if let Some(Some(c)) = &city {
        errors.extend(check_line("city", c, 1, CITY_MAX));
    }
    let github_username = optional_text(body.github_username);
    if let Some(Some(g)) = &github_username
        && !is_github_username(g)
    {
        errors.push(InvalidField::new(
            "githubUsername",
            "invalid",
            texts::github_username_invalid(),
        ));
    }
    let skills = match body.skills.as_deref().map(normalize_skills).transpose() {
        Ok(skills) => skills,
        Err(err) => {
            errors.push(err);
            None
        }
    };
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    Ok(ProfileChanges {
        display_name,
        headline,
        city,
        github_username,
        skills,
    })
}

/// The caller's profile; created on the first call.
#[utoipa::path(
    get, path = "/api/v1/me", tag = "accounts",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Profile", body = Me),
        (status = 401, description = "No or invalid token", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "Account blocked", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn get_me(
    State(state): State<AccountsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<Json<Me>> {
    let row = state.db.ensure_profile(&user, locale).await?;
    Ok(Json(me(row, &user)))
}

/// Updates the caller's profile.
#[utoipa::path(
    patch, path = "/api/v1/me", tag = "accounts",
    security(("bearer" = [])),
    request_body = UpdateMe,
    responses(
        (status = 200, description = "Updated profile", body = Me),
        (status = 400, description = "Malformed JSON", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid or unknown fields", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn patch_me(
    State(state): State<AccountsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiJson(body): ApiJson<UpdateMe>,
) -> ApiResult<Json<Me>> {
    let changes = validate(body)?;
    state.db.ensure_profile(&user, locale).await?;
    let row = state.db.update_profile(user.id, &changes).await?;
    Ok(Json(me(row, &user)))
}

/// Sends the "confirm your e-mail" message again.
///
/// Registration signs a person in at once; labs need a confirmed address. The message carries a
/// link; opening it confirms the address. At most one message per minute.
#[utoipa::path(
    post, path = "/api/v1/me/email-verification", tag = "accounts",
    security(("bearer" = [])),
    responses(
        (status = 204, description = "The message was sent"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "The e-mail is confirmed already", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "The last message is less than a minute old", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The identity provider is unavailable or not configured", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn send_email_verification(
    State(state): State<AccountsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<axum::http::StatusCode> {
    state.db.ensure_profile(&user, locale).await?;
    match state.verification.send(user.id).await {
        Ok(VerificationMail::Sent) => Ok(axum::http::StatusCode::NO_CONTENT),
        Ok(VerificationMail::AlreadyConfirmed) => {
            Err(ApiError::Conflict(texts::email_confirmed_already()))
        }
        Ok(VerificationMail::TooSoon) => {
            tracing::debug!(
                seconds = RESEND_AFTER_SECONDS,
                "confirmation e-mail asked too soon"
            );
            Err(ApiError::TooManyRequests)
        }
        Ok(VerificationMail::Off) => Err(ApiError::Unavailable(texts::email_confirmation_off())),
        Err(IdentityError::Unavailable(cause)) => {
            tracing::warn!(error = %format!("{cause:#}"), "identity provider unavailable");
            Err(ApiError::Unavailable(
                texts::email_confirmation_unavailable(),
            ))
        }
        Err(other) => Err(ApiError::Internal(other.into())),
    }
}

/// Account settings.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Interface language.
    pub locale: Locale,
    /// Whether other users may see the profile.
    pub profile_public: bool,
}

/// Settings changes; absent fields are kept.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateSettings {
    /// Interface language.
    pub locale: Option<Locale>,
    /// Whether other users may see the profile.
    pub profile_public: Option<bool>,
}

fn settings(row: &ProfileRow) -> ApiResult<Settings> {
    Ok(Settings {
        locale: decode(&row.locale)?,
        profile_public: row.profile_public,
    })
}

/// The caller's settings.
#[utoipa::path(
    get, path = "/api/v1/me/settings", tag = "accounts",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Settings", body = Settings),
        (status = 401, description = "No or invalid token", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn get_settings(
    State(state): State<AccountsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<Json<Settings>> {
    let row = state.db.ensure_profile(&user, locale).await?;
    Ok(Json(settings(&row)?))
}

/// Updates the caller's settings. A language goes on to the identity provider when it changes the
/// profile's, or when the token's `locale` says another (D-218).
#[utoipa::path(
    patch, path = "/api/v1/me/settings", tag = "accounts",
    security(("bearer" = [])),
    request_body = UpdateSettings,
    responses(
        (status = 200, description = "Updated settings", body = Settings),
        (status = 400, description = "Malformed JSON", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Unknown field or locale", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn patch_settings(
    State(state): State<AccountsState>,
    user: AuthUser,
    RequestLocale(request_locale): RequestLocale,
    ApiJson(body): ApiJson<UpdateSettings>,
) -> ApiResult<Json<Settings>> {
    let before = state.db.ensure_profile(&user, request_locale).await?;
    let row = state
        .db
        .update_settings(user.id, body.locale, body.profile_public)
        .await?;
    let settings = settings(&row)?;
    // Keycloak learns the language when the profile's changes, and when its own (the token's
    // `locale`) is another: a language picked on the sign-in page that the web app's offer then
    // declined, by saving the profile's language again (D-218).
    if let Some(locale) = body.locale
        && (before.locale != locale.as_str() || user.locale.is_some_and(|said| said != locale))
    {
        state.verification.sync_locale(user.id, locale).await;
    }
    Ok(Json(settings))
}
