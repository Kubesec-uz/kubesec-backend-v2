//! PostgreSQL access to the `certificates` schema, and the issuing consumer.

use std::sync::Arc;

use futures::future::BoxFuture;
use platform::outbox::{Actor, DomainEvent as _, EventEnvelope, EventHandler, claim, enqueue};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use accounts::app::AccountsQueries;
use assessment::app::{AssessmentQueries, ExamPassed, ExamRequirement};
use catalog::app::CatalogQueries;
use learning::app::{CertificateCounter, LearningQueries, LessonCompleted};

use crate::SCHEMA;
use crate::app::CertificateIssued;
use crate::domain::new_code;

/// Certificate storage.
#[derive(Debug, Clone)]
pub struct PgCertificates {
    pub(crate) pool: PgPool,
}

/// A certificate in the holder's list.
#[derive(Debug, Clone)]
pub(crate) struct OwnRow {
    pub id: Uuid,
    pub code: String,
    pub course_slug: String,
    pub course_title: String,
    pub issued_at: OffsetDateTime,
    pub pdf_object_key: Option<String>,
}

/// A certificate as the public verification shows it.
#[derive(Debug, Clone)]
pub(crate) struct VerifyRow {
    pub code: String,
    pub holder_name: String,
    pub course_title: String,
    pub issued_at: OffsetDateTime,
    pub revoked: bool,
}

/// What the PDF needs.
#[derive(Debug, Clone)]
pub(crate) struct PdfSource {
    pub code: String,
    pub holder_name: String,
    pub course_title: String,
    pub issued_at: OffsetDateTime,
    pub pdf_object_key: Option<String>,
    pub revoked: bool,
    pub locale: String,
}

impl PgCertificates {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub(crate) async fn own(&self, user: Uuid) -> anyhow::Result<Vec<OwnRow>> {
        Ok(sqlx::query_as!(
            OwnRow,
            r#"
            SELECT id, code, course_slug, course_title, issued_at, pdf_object_key
            FROM certificates.certificates
            WHERE user_id = $1 AND revoked_at IS NULL
            ORDER BY issued_at DESC, id DESC
            "#,
            user
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn by_code(&self, code: &str) -> anyhow::Result<Option<VerifyRow>> {
        Ok(sqlx::query_as!(
            VerifyRow,
            r#"
            SELECT code, holder_name, course_title, issued_at, revoked_at IS NOT NULL AS "revoked!"
            FROM certificates.certificates WHERE code = $1
            "#,
            code
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn pdf_source(&self, id: Uuid) -> anyhow::Result<Option<PdfSource>> {
        Ok(sqlx::query_as!(
            PdfSource,
            r#"
            SELECT code, holder_name, course_title, issued_at, pdf_object_key,
                   revoked_at IS NOT NULL AS "revoked!", locale
            FROM certificates.certificates WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn missing_pdfs(&self, limit: i64) -> anyhow::Result<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            r#"
            SELECT id FROM certificates.certificates
            WHERE pdf_object_key IS NULL AND revoked_at IS NULL
            ORDER BY issued_at LIMIT $1
            "#,
            limit
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn mark_rendered(&self, id: Uuid, key: &str) -> anyhow::Result<()> {
        sqlx::query!(
            r#"
            UPDATE certificates.certificates SET pdf_object_key = $2, pdf_rendered_at = now()
            WHERE id = $1 AND pdf_object_key IS NULL
            "#,
            id,
            key
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl CertificateCounter for PgCertificates {
    async fn count(&self, user: Uuid) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM certificates.certificates
            WHERE user_id = $1 AND revoked_at IS NULL
            "#,
            user
        )
        .fetch_one(&self.pool)
        .await?)
    }
}

/// Issues a certificate when a learner has completed a course that has one and, if the course
/// has a published exam, has passed it. Reacts to `lesson.completed` (with `courseCompleted`)
/// and `exam.passed`, so it works in either order. Idempotent: the inbox claim and
/// `UNIQUE (user_id, course_id)` make replays and races no-ops.
#[derive(Clone)]
pub struct IssueConsumer {
    db: PgCertificates,
    catalog: Arc<dyn CatalogQueries>,
    learning: Arc<dyn LearningQueries>,
    assessment: Arc<dyn AssessmentQueries>,
    accounts: Arc<dyn AccountsQueries>,
}

impl std::fmt::Debug for IssueConsumer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssueConsumer").finish_non_exhaustive()
    }
}

impl IssueConsumer {
    /// Consumer over storage and the modules it reads.
    pub fn new(
        db: PgCertificates,
        catalog: Arc<dyn CatalogQueries>,
        learning: Arc<dyn LearningQueries>,
        assessment: Arc<dyn AssessmentQueries>,
        accounts: Arc<dyn AccountsQueries>,
    ) -> Self {
        Self {
            db,
            catalog,
            learning,
            assessment,
            accounts,
        }
    }

    async fn apply(&self, event: &EventEnvelope) -> anyhow::Result<()> {
        let (user, course) = if event.kind == LessonCompleted::TYPE {
            let e: LessonCompleted = event.decode()?;
            if !e.course_completed {
                return Ok(());
            }
            (e.user_id, e.course_id)
        } else if event.kind == ExamPassed::TYPE {
            let e: ExamPassed = event.decode()?;
            (e.user_id, e.course_id)
        } else {
            return Ok(());
        };

        let Some(outline) = self.catalog.course_by_id(course).await? else {
            tracing::warn!(%course, "course of a completion event not found");
            return Ok(());
        };
        if !outline.has_certificate || !self.learning.course_completed(user, course).await? {
            return Ok(());
        }
        if self.assessment.requirement(user, course).await? == ExamRequirement::NotPassed {
            return Ok(());
        }
        // The profile exists: it is created on the user's first authenticated request, before
        // any progress. If it is missing, fail so the relay retries.
        let profile = self
            .accounts
            .profile(user)
            .await?
            .ok_or_else(|| anyhow::anyhow!("no profile for user {user}"))?;
        // The course title in the learner's language: its reviewed translation, else Uzbek
        // (D-205, D-211). Printed as it is now, like the holder's name.
        let course_title = self
            .catalog
            .course_by_id_in(course, profile.locale)
            .await?
            .map_or(outline.title, |translated| translated.title);

        let mut tx = self.db.pool.begin().await?;
        if !claim(&mut tx, SCHEMA, self.name(), event.id).await? {
            return Ok(());
        }
        let code = new_code();
        let id = sqlx::query_scalar!(
            r#"
            INSERT INTO certificates.certificates
                (id, user_id, course_id, code, holder_name, course_slug, course_title,
                 source_event_id, locale)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            ON CONFLICT (user_id, course_id) DO NOTHING
            RETURNING id
            "#,
            Uuid::now_v7(),
            user,
            course,
            code,
            profile.display_name,
            outline.slug,
            course_title,
            event.id,
            profile.locale.as_str()
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(certificate_id) = id {
            enqueue(
                &mut tx,
                SCHEMA,
                Actor::System,
                &CertificateIssued {
                    certificate_id,
                    user_id: user,
                    course_id: course,
                    code,
                },
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

impl EventHandler for IssueConsumer {
    fn name(&self) -> &'static str {
        "certificates.issue"
    }

    fn event_types(&self) -> &'static [&'static str] {
        &[LessonCompleted::TYPE, ExamPassed::TYPE]
    }

    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(self.apply(event))
    }
}
