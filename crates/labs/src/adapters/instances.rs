//! Sessions for another module's learners ([`LabInstances`], D-231): the ctf module's instance
//! challenges. The start is the learner's own start with another purpose and, at most, seed
//! values chosen by the caller; every limit applies.

use std::collections::{BTreeMap, BTreeSet};

use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult};
use platform::i18n::Locale;
use uuid::Uuid;

use super::db::NewSession;
use super::http::{LabsState, start_seeded_session};
use crate::app::{InstanceTemplate, LabInstances};
use crate::codes::LabProblemCode;
use crate::seed;
use crate::session::{LabSession, SessionPurpose};
use crate::template::LabTemplate;
use crate::texts;

/// The placeholders of every string under `value`.
fn placeholders(value: &serde_json::Value, out: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::String(text) => {
            out.extend(seed::placeholders(text).into_iter().map(str::to_owned));
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| placeholders(item, out)),
        serde_json::Value::Object(fields) => {
            fields.values().for_each(|field| placeholders(field, out));
        }
        _ => {}
    }
}

fn facts(id: String, spec: &LabTemplate, published: bool) -> anyhow::Result<InstanceTemplate> {
    let mut uses = BTreeSet::new();
    placeholders(&serde_json::to_value(&spec.setup)?, &mut uses);
    Ok(InstanceTemplate {
        id,
        title: spec.title.clone(),
        kind: spec.kind,
        published,
        seeds: spec.seed.keys().cloned().collect(),
        setup_uses: uses.into_iter().collect(),
    })
}

#[async_trait::async_trait]
impl LabInstances for LabsState {
    async fn template(&self, id: &str) -> anyhow::Result<Option<InstanceTemplate>> {
        if let Some(published) = self.db.published(id).await? {
            return facts(published.id, &published.spec, true).map(Some);
        }
        match self.db.newest(id).await? {
            Some(newest) => facts(newest.id, &newest.spec, false).map(Some),
            None => Ok(None),
        }
    }

    async fn start(
        &self,
        user: &AuthUser,
        template_id: &str,
        seeds: BTreeMap<String, String>,
        locale: Locale,
    ) -> ApiResult<LabSession> {
        if !self.ports.email.confirmed(user).await? {
            return Err(ApiError::EmailUnverified);
        }
        let Some(template) = self.db.published(template_id).await? else {
            return Err(if self.db.template_exists(template_id).await? {
                LabProblemCode::LabTemplateUnpublished
                    .on(ApiError::not_found(texts::template_unpublished()))
            } else {
                ApiError::not_found(texts::template_not_found())
            });
        };
        if let Some(unknown) = seeds
            .keys()
            .find(|name| !template.spec.seed.contains_key(*name))
        {
            return Err(ApiError::Unprocessable(texts::instance_seed_unknown(
                unknown,
            )));
        }
        self.check_plan(user.id, template.spec.access.plan).await?;
        start_seeded_session(
            self,
            NewSession {
                user: user.id,
                template_id: template.id.clone(),
                template_version: template.version,
                kind: template.spec.kind,
                purpose: SessionPurpose::Ctf,
                lesson_id: None,
                course_id: None,
            },
            Some(&seeds),
            locale,
        )
        .await
    }

    async fn session(
        &self,
        user: Uuid,
        session: Uuid,
        locale: Locale,
    ) -> ApiResult<Option<LabSession>> {
        match self.db.session(session).await? {
            Some(row) if row.user_id == user => Ok(Some(self.view(&row, locale).await?)),
            _ => Ok(None),
        }
    }
}
