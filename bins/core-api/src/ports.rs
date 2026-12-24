//! Adapters that connect one module's ports to another module's `app` traits. This is the only
//! place where modules meet; each module crate depends on others' `app` traits at most.

use std::sync::Arc;

use platform::vocab::Plan;
use uuid::Uuid;

/// Course entitlements from billing: the plan of the user's active subscription.
#[derive(Clone)]
pub struct BillingEntitlements(pub Arc<dyn billing::app::BillingQueries>);

impl std::fmt::Debug for BillingEntitlements {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BillingEntitlements")
            .finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
impl learning::app::Entitlements for BillingEntitlements {
    async fn plan(&self, user: Uuid) -> anyhow::Result<Plan> {
        self.0.plan(user).await
    }
}

/// E-mail confirmation from accounts and the identity provider, for the lab check of learning.
#[derive(Debug, Clone)]
pub struct AccountsConfirmedEmail(pub accounts::EmailVerification);

#[async_trait::async_trait]
impl learning::app::ConfirmedEmail for AccountsConfirmedEmail {
    async fn confirmed(&self, user: &platform::auth::AuthUser) -> platform::error::ApiResult<bool> {
        use accounts::identity::IdentityError;
        use platform::error::ApiError;
        match self.0.confirmed(user).await {
            Ok(confirmed) => Ok(confirmed),
            // The account was deleted while its token is still valid.
            Err(IdentityError::NotFound) => Ok(false),
            Err(IdentityError::Unavailable(cause)) => {
                tracing::warn!(error = %format!("{cause:#}"), "identity provider unavailable");
                Err(ApiError::Unavailable(
                    accounts::texts::email_confirmation_check_unavailable(),
                ))
            }
            Err(other) => Err(ApiError::Internal(other.into())),
        }
    }
}

/// Course and lesson facts for classes, from the catalog.
#[derive(Clone)]
pub struct ClassroomCourses(pub Arc<dyn catalog::app::CatalogQueries>);

impl std::fmt::Debug for ClassroomCourses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClassroomCourses").finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
impl classroom::app::CourseDirectory for ClassroomCourses {
    async fn courses(&self, ids: &[Uuid]) -> anyhow::Result<Vec<classroom::app::CourseInfo>> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(course) = self.0.course_by_id(*id).await? {
                out.push(classroom::app::CourseInfo {
                    id: course.id,
                    slug: course.slug.clone(),
                    title: course.title.clone(),
                    published: course.is_published(),
                    lessons: course
                        .lessons()
                        .map(|(_, l)| classroom::app::LessonInfo {
                            id: l.id,
                            slug: l.slug.clone(),
                            title: l.title.clone(),
                            kind: l.kind.as_str().to_owned(),
                        })
                        .collect(),
                });
            }
        }
        Ok(out)
    }

    async fn course_of_lesson(&self, lesson: Uuid) -> anyhow::Result<Option<Uuid>> {
        self.0.course_of_lesson(lesson).await
    }
}

/// Verified lesson completions for class progress, from learning.
#[derive(Clone)]
pub struct ClassroomCompletions(pub Arc<dyn learning::app::LearningQueries>);

impl std::fmt::Debug for ClassroomCompletions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClassroomCompletions")
            .finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
impl classroom::app::Completions for ClassroomCompletions {
    async fn completed_at(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, time::OffsetDateTime)>> {
        self.0.lesson_completions(users, lessons).await
    }
}

/// What a block of a lesson or docs page may point at in other modules (step 21): published lab
/// templates and the recordings of live lessons.
#[derive(Clone)]
pub struct ContentLinks {
    /// Lab templates.
    pub labs: Arc<dyn labs::app::LabTemplates>,
    /// Live lessons.
    pub live: Arc<dyn live::app::LiveAdmin>,
}

impl std::fmt::Debug for ContentLinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContentLinks").finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
impl catalog::app::content::ContentRefs for ContentLinks {
    /// Titles of the published templates among `ids` (Uzbek: templates list their source title).
    async fn lab_titles(
        &self,
        ids: &[String],
        _locale: platform::i18n::Locale,
    ) -> anyhow::Result<std::collections::HashMap<String, String>> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        Ok(self
            .labs
            .list()
            .await?
            .into_iter()
            .filter(|template| template.published_version.is_some() && ids.contains(&template.id))
            .map(|template| (template.id, template.title))
            .collect())
    }

    async fn recordings(
        &self,
        ids: &[Uuid],
    ) -> anyhow::Result<std::collections::HashMap<Uuid, String>> {
        let mut found = std::collections::HashMap::new();
        for id in ids {
            let lecture = self
                .live
                .lecture(*id)
                .await
                .map_err(|error| anyhow::anyhow!("live lesson {id}: {error}"))?;
            if let Some(url) = lecture.and_then(|lecture| lecture.recording_url) {
                found.insert(*id, url);
            }
        }
        Ok(found)
    }
}

/// Lab templates from labs, for the lab a visual lesson of the catalog offers on its last step.
#[derive(Clone)]
pub struct LabsForVisuals(pub Arc<dyn labs::app::LabInstances>);

impl std::fmt::Debug for LabsForVisuals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LabsForVisuals").finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
impl catalog::app::visual::VisualLabs for LabsForVisuals {
    async fn lab(&self, id: &str) -> anyhow::Result<Option<catalog::app::visual::VisualLab>> {
        Ok(self
            .0
            .template(id)
            .await?
            .map(|template| catalog::app::visual::VisualLab {
                title: template.title,
                published: template.published,
            }))
    }
}
