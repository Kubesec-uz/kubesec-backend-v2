//! The admin app's API. Every route needs the `kubesec-admin` realm role, except hiding forum
//! threads and comments (moderators, and teachers within their classes: D-117, in
//! [`super::moderation`]); every mutation is written to the audit log.

use std::collections::HashMap;
use std::sync::Arc;

use ::live::app::LiveAdmin;
use accounts::app::{AccountsAdmin, AccountsQueries};
use accounts::identity::{IdentityAdmin, IdentityError};
use assessment::app::{AssessmentAdmin, AssessmentEditor};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use billing::app::{BillingAdmin, RefundGateway};
use billing::domain::OrderStatus;
use catalog::app::content::{ContentEditor, CourseTeachers};
use catalog::app::pages::PageEditor;
use catalog::app::visual::VisualEditor;
use catalog::app::{ArticleEditor, CatalogAdmin, CatalogQueries, CourseEditor};
use certificates::app::CertificatesAdmin;
use classroom::app::ClassroomQueries;
use community::app::CommunityModeration;
use learning::app::{LearningQueries, LessonVerification};
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::i18n::RequestLocale;
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::{AuditIntent, Outcome, PgAdmin};
use super::{
    articles, content, courses, ctf, exams, exports, feedback, invites, labs, live, live_youtube,
    moderation, pages, payments, progress, teach, teach_home, teach_visual, teacher_profile,
    translations, users, visual,
};
use crate::settings::AdminSettings;
use crate::texts;

/// The other modules, through their admin traits.
#[derive(Clone)]
pub struct AdminPorts {
    /// Account administration.
    pub accounts: Arc<dyn AccountsAdmin>,
    /// Profile reads (names).
    pub profiles: Arc<dyn AccountsQueries>,
    /// Accounts in Keycloak; `None` when the Admin API is not configured (those routes then answer
    /// 503).
    pub identity: Option<Arc<dyn IdentityAdmin>>,
    /// Payments and subscriptions.
    pub billing: Arc<dyn BillingAdmin>,
    /// Refunds at the provider; `None` outside the sandbox mode (refunding is then refused).
    pub refunds: Option<Arc<dyn RefundGateway>>,
    /// Catalog administration reads.
    pub catalog: Arc<dyn CatalogAdmin>,
    /// Catalog reads (outlines, codes).
    pub courses: Arc<dyn CatalogQueries>,
    /// Enrolment counts.
    pub learning: Arc<dyn LearningQueries>,
    /// Lesson completions confirmed by an admin.
    pub verification: Arc<dyn LessonVerification>,
    /// Course editing.
    pub course_editor: Arc<dyn CourseEditor>,
    /// Article editing.
    pub article_editor: Arc<dyn ArticleEditor>,
    /// Exams with answer keys.
    pub assessment: Arc<dyn AssessmentAdmin>,
    /// Quiz and exam editing.
    pub assessment_editor: Arc<dyn AssessmentEditor>,
    /// Certificate revocation.
    pub certificates: Arc<dyn CertificatesAdmin>,
    /// Community moderation.
    pub community: Arc<dyn CommunityModeration>,
    /// Class membership and assignments: which lessons' comments a teacher may hide.
    pub classroom: Arc<dyn ClassroomQueries>,
    /// Live lessons.
    pub live: Arc<dyn LiveAdmin>,
    /// Lab sessions, pools and limits (step 13, W1).
    pub labs: Arc<dyn ::labs::app::LabsAdmin>,
}

impl std::fmt::Debug for AdminPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminPorts").finish_non_exhaustive()
    }
}

/// State of the admin routes.
#[derive(Clone)]
pub struct AdminState {
    pub(crate) db: PgAdmin,
    pub(crate) ports: AdminPorts,
    pub(crate) settings: Arc<AdminSettings>,
    /// The platform's YouTube channel; `None` when YouTube is not configured.
    pub(crate) youtube: Option<::live::providers::youtube::YoutubeAccount>,
    /// Lab templates (step 13, W2); `None` until wired (those routes then answer 503).
    pub(crate) lab_templates: Option<Arc<dyn ::labs::app::LabTemplates>>,
    /// Editable pages and their images (step 20); `None` until wired (those routes then answer
    /// 503).
    pub(crate) pages: Option<Arc<dyn PageEditor>>,
    /// CTF administration (step 20); `None` until wired (those routes then answer 503).
    pub(crate) ctf: Option<Arc<dyn ::ctf::app::CtfAdmin>>,
    /// Lessons and docs (step 21); `None` until wired (those routes then answer 503).
    pub(crate) content: Option<Arc<dyn ContentEditor>>,
    pub(crate) teachers: Option<Arc<dyn CourseTeachers>>,
    /// Visual lessons (step 21); `None` until wired (those routes then answer 503).
    pub(crate) visuals: Option<Arc<dyn VisualEditor>>,
    /// The classes as their teacher sees them, and the teachers' public profiles (step 21);
    /// `None` until wired (those routes then answer 503).
    pub(crate) teaching: Option<Arc<dyn classroom::app::TeacherQueries>>,
    pub(crate) teacher_profiles: Option<Arc<dyn accounts::app::TeacherProfiles>>,
    /// The limit of the upload routes; without it they answer 500, never unlimited.
    pub(crate) uploads: Option<super::uploads::UploadLimit>,
    /// Messages of the feedback button (step 22); without it those routes answer 500.
    pub(crate) feedback: Option<Arc<dyn ::feedback::app::FeedbackAdmin>>,
    /// Invite codes of the closed beta (step 22); `None` until wired (those routes then answer
    /// 500).
    pub(crate) invites: Option<Arc<dyn accounts::app::InviteCodes>>,
}

impl std::fmt::Debug for AdminState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminState").finish_non_exhaustive()
    }
}

impl AdminState {
    /// State over the audit log, the other modules and the configured settings.
    pub fn new(db: PgAdmin, ports: AdminPorts, settings: AdminSettings) -> Self {
        Self {
            db,
            ports,
            settings: Arc::new(settings),
            youtube: None,
            lab_templates: None,
            pages: None,
            ctf: None,
            content: None,
            teachers: None,
            visuals: None,
            teaching: None,
            teacher_profiles: None,
            uploads: None,
            feedback: None,
            invites: None,
        }
    }

    /// Adds the limit of the upload routes, which they need.
    #[must_use]
    pub fn with_upload_limit(mut self, uploads: super::uploads::UploadLimit) -> Self {
        self.uploads = Some(uploads);
        self
    }

    /// Adds the messages of the feedback button (`feedback::PgFeedback`).
    #[must_use]
    pub fn with_feedback(mut self, feedback: Arc<dyn ::feedback::app::FeedbackAdmin>) -> Self {
        self.feedback = Some(feedback);
        self
    }

    /// The messages of the feedback button.
    pub(super) fn feedback(&self) -> ApiResult<&Arc<dyn ::feedback::app::FeedbackAdmin>> {
        self.feedback
            .as_ref()
            .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("feedback is not wired")))
    }

    /// Adds the invite codes (`accounts::PgAccounts`).
    #[must_use]
    pub fn with_invites(mut self, invites: Arc<dyn accounts::app::InviteCodes>) -> Self {
        self.invites = Some(invites);
        self
    }

    /// The invite codes.
    pub(super) fn invites(&self) -> ApiResult<&Arc<dyn accounts::app::InviteCodes>> {
        self.invites
            .as_ref()
            .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("the invite codes are not wired")))
    }

    /// Adds the teacher's home page (`classroom::ClassroomState`) and the teachers' public
    /// profiles (`accounts::PgTeacherProfiles`).
    #[must_use]
    pub fn with_teaching(
        mut self,
        teaching: Arc<dyn classroom::app::TeacherQueries>,
        profiles: Arc<dyn accounts::app::TeacherProfiles>,
    ) -> Self {
        self.teaching = Some(teaching);
        self.teacher_profiles = Some(profiles);
        self
    }

    /// Adds the lessons and docs (`catalog::Content`).
    #[must_use]
    pub fn with_content(
        mut self,
        content: Arc<dyn ContentEditor>,
        teachers: Arc<dyn CourseTeachers>,
    ) -> Self {
        self.content = Some(content);
        self.teachers = Some(teachers);
        self
    }

    /// The lessons and docs, or 503 when they are not wired.
    pub(super) fn content(&self) -> ApiResult<&Arc<dyn ContentEditor>> {
        self.content
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(crate::texts::content_off()))
    }

    /// Who teaches which course, or 503 when it is not wired.
    pub(super) fn teachers(&self) -> ApiResult<&Arc<dyn CourseTeachers>> {
        self.teachers
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(crate::texts::content_off()))
    }

    /// Adds the visual lessons (`catalog::Visuals`).
    #[must_use]
    pub fn with_visuals(mut self, visuals: Arc<dyn VisualEditor>) -> Self {
        self.visuals = Some(visuals);
        self
    }

    /// The visual lessons, or 503 when they are not wired.
    pub(super) fn visuals(&self) -> ApiResult<&Arc<dyn VisualEditor>> {
        self.visuals
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(crate::texts::visual_lessons_off()))
    }

    /// Adds the editable pages (`catalog::Pages`).
    #[must_use]
    pub fn with_pages(mut self, pages: Arc<dyn PageEditor>) -> Self {
        self.pages = Some(pages);
        self
    }

    /// The editable pages, or 503 when they are not wired.
    pub(super) fn pages(&self) -> ApiResult<&Arc<dyn PageEditor>> {
        self.pages
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(crate::texts::pages_off()))
    }

    /// Adds the lab templates (`labs::PgLabTemplates`).
    #[must_use]
    pub fn with_lab_templates(mut self, templates: Arc<dyn ::labs::app::LabTemplates>) -> Self {
        self.lab_templates = Some(templates);
        self
    }

    /// Adds the CTF administration (`ctf::CtfState`).
    #[must_use]
    pub fn with_ctf(mut self, ctf: Arc<dyn ::ctf::app::CtfAdmin>) -> Self {
        self.ctf = Some(ctf);
        self
    }

    /// Adds the administration of the YouTube channel (`LiveProviders::youtube_account`).
    #[must_use]
    pub fn with_youtube(
        mut self,
        youtube: Option<::live::providers::youtube::YoutubeAccount>,
    ) -> Self {
        self.youtube = youtube;
        self
    }

    /// Keycloak, or 503 when it is not configured.
    pub(super) fn identity(&self) -> ApiResult<&Arc<dyn IdentityAdmin>> {
        self.ports
            .identity
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(crate::texts::user_management_off()))
    }

    /// Records the outcome of an action outside the database and turns its error into a response.
    pub(super) async fn settle<T>(
        &self,
        intent: AuditIntent,
        result: Result<T, IdentityError>,
    ) -> ApiResult<T> {
        let outcome = match &result {
            Ok(_) => Outcome::Done,
            Err(_) => Outcome::Failed,
        };
        intent.settle(outcome).await?;
        result.map_err(identity_error)
    }

    pub(super) async fn names(&self, ids: &[Uuid]) -> anyhow::Result<HashMap<Uuid, String>> {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(self
            .ports
            .profiles
            .profiles(&ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p.display_name))
            .collect())
    }
}

/// The admin routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(overview))
        .routes(routes!(users::list_users, users::create_user))
        .routes(routes!(users::user_detail))
        .routes(routes!(users::set_roles))
        .routes(routes!(users::list_teachers))
        .routes(routes!(users::resend_invite))
        .routes(routes!(users::reset_password))
        .routes(routes!(users::end_sessions))
        .routes(routes!(users::block_user))
        .routes(routes!(users::unblock_user))
        .routes(routes!(progress::complete_lesson))
        .routes(routes!(courses::list_courses, courses::create_course))
        .routes(routes!(courses::course_detail, courses::update_course))
        .routes(routes!(courses::reorder_course))
        .routes(routes!(courses::add_module))
        .routes(routes!(courses::rename_module, courses::delete_module))
        .routes(routes!(courses::add_lesson))
        .routes(routes!(
            courses::lesson_detail,
            courses::update_lesson,
            courses::delete_lesson
        ))
        .routes(routes!(exams::list_exams, exams::create_exam))
        .routes(routes!(exams::exam_detail, exams::update_exam))
        .routes(routes!(exams::add_question))
        .routes(routes!(exams::update_question, exams::delete_question))
        .routes(routes!(exams::order_questions))
        .routes(routes!(articles::list_articles, articles::create_article))
        .routes(routes!(articles::article_detail, articles::update_article))
        .routes(routes!(live::list_live, live::create_live))
        .routes(routes!(live::live_providers))
        .routes(routes!(live::live_stats))
        .routes(routes!(live::live_settings, live::change_live_settings))
        .routes(routes!(live::live_video_problems))
        .routes(routes!(live::live_video, live::choose_live_video))
        .routes(routes!(live::hide_live_video))
        .routes(routes!(live::retry_live_video))
        .routes(routes!(
            live_youtube::youtube_channel,
            live_youtube::youtube_disconnect
        ))
        .routes(routes!(live_youtube::youtube_connect))
        .routes(routes!(live_youtube::youtube_oauth_callback))
        .routes(routes!(live::live_detail, live::update_live))
        .routes(routes!(live::start_live))
        .routes(routes!(live::end_live))
        .routes(routes!(live::cancel_live))
        .routes(routes!(payments::list_payments))
        .routes(routes!(payments::payment_stats))
        .routes(routes!(payments::payment_detail))
        .routes(routes!(payments::refund_payment))
        .routes(routes!(exports::list_exports, exports::create_export))
        .routes(routes!(exports::export_detail))
        .routes(routes!(exports::export_file))
        .routes(routes!(labs::lab_overview))
        .routes(routes!(labs::list_lab_templates, labs::create_lab_template))
        .routes(routes!(labs::validate_lab_template))
        .routes(routes!(labs::lab_template_schema))
        .routes(routes!(labs::lab_template, labs::save_lab_template))
        .routes(routes!(labs::set_lab_template_status))
        .routes(routes!(labs::lab_test_run))
        .routes(routes!(labs::lab_sessions))
        .routes(routes!(labs::admin_stop_lab_session))
        .routes(routes!(labs::lab_settings, labs::update_lab_settings))
        .routes(routes!(translations::translation_summary))
        .routes(routes!(settings))
        .routes(routes!(audit))
        .routes(routes!(revoke_certificate))
        .routes(routes!(moderation::hide_thread))
        .routes(routes!(moderation::hide_comment))
        .routes(routes!(moderation::comment_rights))
        .merge(pages::router())
        .merge(content::router())
        .merge(teach::router())
        .merge(teach_visual::router())
        .merge(teach_home::router())
        .merge(teacher_profile::router())
        .merge(ctf::router())
        .merge(visual::router())
        .merge(feedback::router())
        .merge(invites::router())
}

pub(super) const PROBLEM: &str = "application/problem+json";
const OVERVIEW_MONTHS: i32 = 12;
const RECENT_EVENTS: i64 = 10;
const REASON_MAX: usize = 500;

pub(super) fn identity_error(error: IdentityError) -> ApiError {
    match error {
        IdentityError::NotFound => ApiError::not_found(crate::texts::user_not_found()),
        IdentityError::EmailTaken => ApiError::Conflict(crate::texts::email_taken()),
        IdentityError::Rejected(reason) => {
            ApiError::Unprocessable(crate::texts::identity_rejected(reason))
        }
        IdentityError::Unavailable(cause) => {
            tracing::error!(error = %format!("{cause:#}"), "Keycloak Admin API call failed");
            ApiError::Unavailable(crate::texts::identity_unavailable())
        }
    }
}

/// Why an account is blocked, a certificate revoked or a lesson completed by hand.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reason {
    /// 1–500 characters; kept in the audit log.
    pub reason: String,
}

pub(super) fn clean_reason(reason: &str) -> Result<String, ApiError> {
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > REASON_MAX {
        return Err(ApiError::field(
            "reason",
            "length",
            platform::texts::length_between(1, REASON_MAX),
        ));
    }
    Ok(reason.to_owned())
}

// ---------------------------------------------------------------------------------------------
// Overview

/// Sign-ups in one month.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MonthCount {
    /// `YYYY-MM` (UTC).
    pub month: String,
    /// New accounts.
    pub count: i64,
}

platform::string_enum! {
    /// Kind of a recent event on the overview.
    pub enum RecentKind {
        /// A payment.
        Payment = "payment",
        /// A lab (Phase 2).
        Lab = "lab",
        /// A content change.
        Content = "content",
    }
}

/// A recent event on the overview.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecentEvent {
    /// Kind.
    pub kind: RecentKind,
    /// What happened, in the request's language (`Accept-Language`, else Uzbek). Names of
    /// people stay as they are stored.
    pub text: String,
    /// Time (RFC 3339).
    pub at: String,
}

/// Dashboard numbers.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// Accounts (profiles).
    pub users: i64,
    /// Users whose paid period has not ended.
    pub active_subscriptions: i64,
    /// Paid, not refunded, in the last 30 days.
    pub revenue_tiyin_30d: i64,
    /// Lab sessions; `null` until the lab orchestrator exists.
    pub lab_sessions: Option<i64>,
    /// Sign-ups in the last 12 months, oldest first.
    pub signups_by_month: Vec<MonthCount>,
    /// Latest payments, newest first.
    pub recent_events: Vec<RecentEvent>,
}

/// Dashboard numbers for the admin home page.
#[utoipa::path(
    get, path = "/api/v1/admin/overview", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Overview", body = Overview),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
async fn overview(
    State(state): State<AdminState>,
    _admin: AdminUser,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<Json<Overview>> {
    let ports = &state.ports;
    let stats = ports.billing.stats().await?;
    let users = ports.accounts.user_count().await?;
    let signups = ports.accounts.signups_by_month(OVERVIEW_MONTHS).await?;
    let paid = ports
        .billing
        .orders(Some(OrderStatus::Paid), None, RECENT_EVENTS)
        .await?;
    let buyers: Vec<Uuid> = paid.iter().map(|o| o.user_id).collect();
    let names = state.names(&buyers).await?;
    let recent_events = paid
        .into_iter()
        .map(|o| {
            let plan = platform::texts::plan_name(o.plan);
            let text = match names.get(&o.user_id) {
                Some(who) => texts::recent_subscription(who, plan),
                None => texts::recent_subscription_someone(plan),
            };
            RecentEvent {
                kind: RecentKind::Payment,
                text: text.render(locale),
                at: rfc3339(o.created_at),
            }
        })
        .collect();
    Ok(Json(Overview {
        users,
        active_subscriptions: stats.active_subscriptions,
        revenue_tiyin_30d: stats.revenue_30d_tiyin,
        lab_sessions: None,
        signups_by_month: signups
            .into_iter()
            .map(|(month, count)| MonthCount { month, count })
            .collect(),
        recent_events,
    }))
}

// ---------------------------------------------------------------------------------------------
// Settings, audit (labs: adapters/labs.rs)

/// Read-only platform settings, from the server's configuration.
#[utoipa::path(
    get, path = "/api/v1/admin/settings", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Settings", body = AdminSettings),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
async fn settings(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<AdminSettings>> {
    Ok(Json(state.settings.as_ref().clone()))
}

/// An audit entry.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    /// Id.
    pub id: Uuid,
    /// Administrator who acted; the nil UUID when core-api acted by itself (the first
    /// administrator, D-116).
    pub actor_id: Uuid,
    /// Action, e.g. `user.block`.
    pub action: String,
    /// Target, e.g. `user:<id>`.
    pub target: String,
    /// Time (RFC 3339).
    pub at: String,
    /// `done`; for actions in Keycloak or at a payment provider also `pending` (not finished, or
    /// the server stopped meanwhile) and `failed`.
    pub outcome: String,
    /// Extra facts, e.g. the reason.
    #[schema(value_type = Object)]
    pub details: serde_json::Value,
}

/// The audit log, newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/audit", tag = "admin",
    security(("bearer" = [])),
    params(PageQuery),
    responses(
        (status = 200, description = "A page of entries", body = Page<AuditEntry>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid cursor", body = Problem, content_type = PROBLEM),
    )
)]
async fn audit(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(page): ApiQuery<PageQuery>,
) -> ApiResult<Json<Page<AuditEntry>>> {
    let limit = page.limit()?;
    let rows = state
        .db
        .audit_page(page.after_id()?, page.fetch_limit()?)
        .await?;
    let rows = Page::from_rows(rows, limit, |r| vec![r.id.to_string()]);
    Ok(Json(rows.map(|r| AuditEntry {
        id: r.id,
        actor_id: r.actor_id,
        action: r.action,
        target: r.target,
        at: rfc3339(r.at),
        outcome: r.outcome,
        details: r.details,
    })))
}

// ---------------------------------------------------------------------------------------------
// Certificates and moderation

/// Revokes a certificate: public verification then reports it as not valid.
#[utoipa::path(
    post, path = "/api/v1/admin/certificates/{id}/revoke", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Certificate id")),
    request_body = Reason,
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such certificate, or already revoked", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Missing reason", body = Problem, content_type = PROBLEM),
    )
)]
async fn revoke_certificate(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<Reason>,
) -> ApiResult<StatusCode> {
    let reason = clean_reason(&body.reason)?;
    let mut change = state.db.change(admin.id).await?;
    let changed = state
        .ports
        .certificates
        .revoke(change.conn(), id, &reason)
        .await?;
    if !changed {
        return Err(ApiError::not_found(crate::texts::certificate_not_found()));
    }
    change
        .commit(
            "certificate.revoke",
            format!("certificate:{id}"),
            json!({ "reason": reason }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
