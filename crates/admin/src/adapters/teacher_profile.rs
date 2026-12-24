//! The teacher's public page (step 21): the teacher's own form, the page everyone may read, and
//! the administrator's switch that takes a page down. The profile is the accounts module's; the
//! courses come from the catalog (`CourseTeachers`) and the lessons from the live module.

use std::sync::Arc;

use ::live::app::Period;
use ::live::domain::{LectureState, LiveAccess};
use accounts::app::{TeacherBio, TeacherProfile, TeacherProfileDraft, TeacherProfiles};
use accounts::domain::{clean_bio, teacher_slug};
use axum::Json;
use axum::extract::State;
use catalog::domain::ContentStatus;
use catalog::pages::media_url;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, InvalidField, Problem};
use platform::http::{ApiJson, ApiPath};
use platform::i18n::{Locale, RequestLocale};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};
use super::teach::Teacher;

/// Days of the schedule a teacher's page shows.
const LIVE_DAYS_AHEAD: i64 = 60;

/// The routes of the teachers' public pages.
pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(own_teacher_profile, save_teacher_profile))
        .routes(routes!(public_teacher))
        .routes(routes!(hide_teacher_profile))
}

impl AdminState {
    /// The teachers' profiles, or 503 when they are not wired.
    fn teacher_profiles(&self) -> ApiResult<&Arc<dyn TeacherProfiles>> {
        self.teacher_profiles
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(crate::texts::teaching_off()))
    }
}

fn not_found() -> ApiError {
    ApiError::not_found(accounts::texts::teacher_profile_not_found())
}

/// A teacher's text about themselves in each language; an empty text means none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TeacherBioTexts {
    /// Uzbek: also shown to readers of a language that has no text.
    #[serde(default)]
    pub uz: String,
    /// Russian.
    #[serde(default)]
    pub ru: String,
    /// English.
    #[serde(default)]
    pub en: String,
}

/// What a teacher saves about their public page.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeacherProfileForm {
    /// The page's address, `/teachers/<slug>`: 3 to 41 lowercase Latin letters, digits and
    /// hyphens, not starting with a hyphen.
    #[schema(pattern = "^[a-z0-9][a-z0-9-]{2,40}$")]
    pub slug: String,
    /// Show the page to everyone (default `false`).
    #[serde(default)]
    pub public: bool,
    /// The photo: the id of an image uploaded with `POST /api/v1/teach/media`; `null` for none.
    #[serde(default)]
    pub photo_media_id: Option<Uuid>,
    /// Plain text, at most 1000 characters a language; line breaks are kept, markup is not
    /// interpreted.
    #[serde(default)]
    pub bio: TeacherBioTexts,
}

/// The teacher's own view of their public page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OwnTeacherProfile {
    /// The page's address; `null` until the teacher saved the form.
    pub slug: Option<String>,
    /// Whether the teacher wants the page shown.
    pub public: bool,
    /// Whether an administrator took the page down (then nobody sees it, whatever `public` says).
    pub hidden_by_admin: bool,
    /// The photo's image id.
    pub photo_media_id: Option<Uuid>,
    /// Where the photo is served: a path on the API's origin.
    pub photo_url: Option<String>,
    /// The texts.
    pub bio: TeacherBioTexts,
    /// Last change (RFC 3339); `null` until the teacher saved the form.
    pub updated_at: Option<String>,
}

impl OwnTeacherProfile {
    fn of(profile: Option<TeacherProfile>) -> Self {
        match profile {
            None => Self {
                slug: None,
                public: false,
                hidden_by_admin: false,
                photo_media_id: None,
                photo_url: None,
                bio: TeacherBioTexts::default(),
                updated_at: None,
            },
            Some(p) => Self {
                slug: Some(p.slug),
                public: p.public,
                hidden_by_admin: p.hidden_by_admin,
                photo_media_id: p.photo_media_id,
                photo_url: p.photo_media_id.map(media_url),
                bio: TeacherBioTexts {
                    uz: p.bio.uz,
                    ru: p.bio.ru,
                    en: p.bio.en,
                },
                updated_at: Some(rfc3339(p.updated_at)),
            },
        }
    }
}

/// A course on a teacher's page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TeacherPageCourse {
    /// Slug (`/courses/<slug>`).
    pub slug: String,
    /// Title, in the reader's language when the course has it.
    pub title: String,
}

/// A live lesson on a teacher's page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeacherPageLive {
    /// Lesson id (`/live/<id>`).
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Planned start (RFC 3339).
    pub starts_at: String,
    /// Planned length in minutes.
    pub duration_min: i32,
    /// `scheduled` or `live`.
    pub state: LectureState,
}

/// A teacher's public page. It has no e-mail address and no account id.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeacherPage {
    /// The page's address.
    pub slug: String,
    /// Display name.
    pub name: String,
    /// Where the photo is served: a path on the API's origin.
    pub photo_url: Option<String>,
    /// The teacher's text (plain text with line breaks): in the reader's language when there is
    /// one, else in Uzbek; `null` when there is neither.
    pub bio: Option<String>,
    /// The language `bio` is in (the reader's when there is no text).
    pub locale: Locale,
    /// `true` when `bio` is the Uzbek text because the reader's language has none.
    pub locale_fallback: bool,
    /// The published courses the teacher is assigned to.
    pub courses: Vec<TeacherPageCourse>,
    /// The teacher's live lessons that anyone may watch (`access` `public`), on air or planned
    /// for the next 60 days, earliest first.
    pub live: Vec<TeacherPageLive>,
}

/// Hiding or showing a teacher's page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TeacherPageHidden {
    /// `true` takes the page down; `false` lets the teacher's own choice decide again.
    pub hidden: bool,
}

/// The caller's public page as they saved it.
#[utoipa::path(
    get, path = "/api/v1/teach/profile", tag = "teach",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The profile; `slug` is `null` until it is saved", body = OwnTeacherProfile),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn own_teacher_profile(
    State(state): State<AdminState>,
    teacher: Teacher,
) -> ApiResult<Json<OwnTeacherProfile>> {
    let profile = state.teacher_profiles()?.own(teacher.0.id).await?;
    Ok(Json(OwnTeacherProfile::of(profile)))
}

/// Saves the caller's public page. It is shown only when `public` is `true`, and never while an
/// administrator has taken it down.
#[utoipa::path(
    put, path = "/api/v1/teach/profile", tag = "teach",
    security(("bearer" = [])),
    request_body = TeacherProfileForm,
    responses(
        (status = 200, description = "Saved", body = OwnTeacherProfile),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Another teacher has the address (`slug-taken`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid address, a text that is too long, or an unknown image", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn save_teacher_profile(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiJson(form): ApiJson<TeacherProfileForm>,
) -> ApiResult<Json<OwnTeacherProfile>> {
    let profiles = state.teacher_profiles()?;
    let mut invalid: Vec<InvalidField> = Vec::new();
    let mut keep = |result: Result<String, InvalidField>| match result {
        Ok(value) => value,
        Err(field) => {
            invalid.push(field);
            String::new()
        }
    };
    let draft = TeacherProfileDraft {
        slug: keep(teacher_slug("slug", &form.slug)),
        public: form.public,
        photo_media_id: form.photo_media_id,
        bio: TeacherBio {
            uz: keep(clean_bio("bio.uz", &form.bio.uz)),
            ru: keep(clean_bio("bio.ru", &form.bio.ru)),
            en: keep(clean_bio("bio.en", &form.bio.en)),
        },
    };
    if let Some(photo) = draft.photo_media_id
        && !state.pages()?.image_exists(photo).await?
    {
        invalid.push(InvalidField::new(
            "photoMediaId",
            "unknown",
            accounts::texts::teacher_photo_unknown(),
        ));
    }
    if !invalid.is_empty() {
        return Err(ApiError::Validation(invalid));
    }
    let saved = profiles.save(teacher.0.id, &draft).await?.ok_or_else(|| {
        ApiError::Conflict(accounts::texts::teacher_slug_taken()).with_code("slug-taken")
    })?;
    Ok(Json(OwnTeacherProfile::of(Some(saved))))
}

/// A teacher's public page, for everyone. The text is in the language of `Accept-Language` when
/// the teacher wrote one, else in Uzbek.
#[utoipa::path(
    get, path = "/api/v1/teachers/{slug}", tag = "teach",
    params(("slug" = String, Path, description = "The page's address")),
    responses(
        (status = 200, description = "The page", body = TeacherPage),
        (status = 404, description = "No such page: never saved, not public, taken down by an administrator, or its account is no longer a teacher", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn public_teacher(
    State(state): State<AdminState>,
    RequestLocale(locale): RequestLocale,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Json<TeacherPage>> {
    let teacher = state
        .teacher_profiles()?
        .public_by_slug(&slug)
        .await?
        .ok_or_else(not_found)?;
    let taught = state.teachers()?.courses_of(teacher.user_id).await?;
    let mut courses: Vec<TeacherPageCourse> = Vec::new();
    if !taught.is_empty() {
        let found = state
            .ports
            .courses
            .course_summaries_in(&taught, locale)
            .await?;
        courses = found
            .into_iter()
            .filter(|c| c.status == ContentStatus::Published)
            .map(|c| TeacherPageCourse {
                slug: c.slug,
                title: c.title,
            })
            .collect();
        courses.sort_by_key(|a| a.title.to_lowercase());
    }
    let now = OffsetDateTime::now_utc();
    let period = Period {
        from: now - Duration::days(1),
        to: now + Duration::days(LIVE_DAYS_AHEAD),
    };
    let live = state
        .ports
        .live
        .lectures(period)
        .await?
        .into_iter()
        .filter(|l| {
            l.teacher_id == teacher.user_id
                && l.access == LiveAccess::Public
                && matches!(l.state, LectureState::Scheduled | LectureState::Live)
        })
        .map(|l| TeacherPageLive {
            id: l.id,
            title: l.title,
            starts_at: rfc3339(l.starts_at),
            duration_min: l.duration_min,
            state: l.state,
        })
        .collect();
    let (bio, bio_locale) = match teacher.bio.for_reader(locale) {
        Some((text, language)) => (Some(text.to_owned()), language),
        None => (None, locale),
    };
    Ok(Json(TeacherPage {
        slug: teacher.slug,
        name: teacher.name,
        photo_url: teacher.photo_media_id.map(media_url),
        bio,
        locale: bio_locale,
        locale_fallback: bio_locale != locale,
        courses,
        live,
    }))
}

/// Takes a teacher's public page down, or lets it show again (administrators). Audited as
/// `teacher.profile_hide`.
#[utoipa::path(
    post, path = "/api/v1/admin/teachers/{user_id}/hide", tag = "admin",
    security(("bearer" = [])),
    params(("user_id" = Uuid, Path, description = "The teacher's user id")),
    request_body = TeacherPageHidden,
    responses(
        (status = 200, description = "Done", body = TeacherPageHidden),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "The user has not saved a teacher page", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn hide_teacher_profile(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(user): ApiPath<Uuid>,
    ApiJson(body): ApiJson<TeacherPageHidden>,
) -> ApiResult<Json<TeacherPageHidden>> {
    let profiles = state.teacher_profiles()?;
    let mut change = state.db.change(admin.id).await?;
    if !profiles
        .set_hidden(change.conn(), user, body.hidden)
        .await?
    {
        return Err(not_found());
    }
    change
        .commit(
            "teacher.profile_hide",
            format!("user:{user}"),
            json!({ "hidden": body.hidden }),
        )
        .await?;
    Ok(Json(body))
}
