//! Lab templates in PostgreSQL (step 13, W2): [`LabTemplates`] for the admin routes, and the import
//! of the seed labs (`labs/*.yaml`) at core-api start (D-127).

use platform::time_fmt::rfc3339;
use platform::vocab::decode;
use sqlx::PgPool;
use uuid::Uuid;

use crate::app::{
    AdminTemplate, LabTemplates, TemplateError, TemplateStatus, TemplateSummary,
    TemplateValidation, TemplateVersion,
};
use crate::template::CatalogueStatus;
use crate::validate::{self, Validated};

// Every `labs/*.yaml`, by the build script (D-181).
include!(concat!(env!("OUT_DIR"), "/seed_labs.rs"));

/// Why a template change was refused (the admin routes map it to 404 or 409).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateRefusal {
    /// No template with this id.
    #[error("no such template")]
    NotFound,
    /// Creating a template whose id is taken.
    #[error("a template with this id exists")]
    Exists,
    /// A status change the contract does not allow.
    #[error("a {from} version cannot become {to}")]
    Transition {
        /// Current status.
        from: TemplateStatus,
        /// Wanted status.
        to: TemplateStatus,
    },
}

/// Whether a version may go from `from` to `to` (docs/step13-contract.md, "Templates").
pub fn can_become(from: TemplateStatus, to: TemplateStatus) -> bool {
    use TemplateStatus::*;
    matches!(
        (from, to),
        (Draft, Testing | Published)
            | (Testing, Draft | Published)
            | (Published, Disabled)
            | (Disabled, Published)
    )
}

/// The templates in PostgreSQL.
#[derive(Debug, Clone)]
pub struct PgLabTemplates {
    pool: PgPool,
}

impl PgLabTemplates {
    /// Storage over a pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn invalid(error: TemplateError) -> TemplateValidation {
    TemplateValidation {
        valid: false,
        errors: vec![error],
        objects: None,
    }
}

/// Serializes changes of one template (versions are numbered in the transaction).
async fn lock(conn: &mut sqlx::PgConnection, id: &str) -> anyhow::Result<()> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended($1::text, 0))",
        format!("labs:template:{id}")
    )
    .execute(conn)
    .await?;
    Ok(())
}

async fn insert(
    conn: &mut sqlx::PgConnection,
    valid: &Validated,
    source: &str,
    status: TemplateStatus,
    by: Option<Uuid>,
) -> anyhow::Result<bool> {
    let template = &valid.template;
    let done = sqlx::query!(
        r#"
        INSERT INTO labs.templates
          (id, version, status, kind, title, playground, source, spec, created_by, published_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9,
                CASE WHEN $3 = 'published' THEN now() END)
        ON CONFLICT (id, version) DO NOTHING
        "#,
        template.id,
        i32::try_from(template.version)?,
        status.as_str(),
        template.kind.as_str(),
        template.title,
        template.playground,
        source,
        valid.spec,
        by
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

#[async_trait::async_trait]
impl LabTemplates for PgLabTemplates {
    async fn translation_counts(&self) -> anyhow::Result<catalog::app::TranslationKindCounts> {
        super::translations::counts(&self.pool).await
    }

    async fn list(&self) -> anyhow::Result<Vec<TemplateSummary>> {
        let rows = sqlx::query!(
            r#"
            SELECT DISTINCT ON (t.id) t.id, t.version, t.status, t.title, t.kind, t.playground,
                   (SELECT p.version FROM labs.templates p
                    WHERE p.id = t.id AND p.status = 'published') AS published_version
            FROM labs.templates t
            ORDER BY t.id, t.version DESC
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        let stats = sqlx::query!(
            r#"
            SELECT template_id AS "template_id!",
                   count(*) FILTER (WHERE ended_at IS NOT NULL) AS "ended!",
                   count(*) FILTER (WHERE ended_at IS NOT NULL AND passed_at IS NOT NULL)
                       AS "passed!",
                   percentile_cont(0.5) WITHIN GROUP (
                       ORDER BY extract(epoch FROM passed_at - ready_at)::float8
                   ) FILTER (WHERE passed_at IS NOT NULL AND ready_at IS NOT NULL)
                       AS median_seconds
            FROM labs.sessions
            WHERE purpose IN ('lesson', 'catalogue') AND queued_at > now() - interval '30 days'
            GROUP BY template_id
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                let stat = stats.iter().find(|s| s.template_id == row.id);
                let pass_rate = stat
                    .filter(|s| s.ended > 0)
                    .map(|s| u32::try_from(s.passed * 100 / s.ended))
                    .transpose()?;
                let median_minutes = stat
                    .and_then(|s| s.median_seconds)
                    .map(|seconds| (seconds / 60.0).round() as u32);
                Ok(TemplateSummary {
                    id: row.id,
                    version: u32::try_from(row.version)?,
                    status: decode(&row.status)?,
                    title: row.title,
                    kind: decode(&row.kind)?,
                    playground: row.playground,
                    published_version: row.published_version.map(u32::try_from).transpose()?,
                    // The course of the lessons that use it is the catalog's (a port, after the
                    // merge; contract request of W2).
                    course_code: None,
                    median_minutes,
                    pass_rate,
                })
            })
            .collect()
    }

    async fn validate(&self, source: &str) -> anyhow::Result<TemplateValidation> {
        Ok(validate::validation(source))
    }

    async fn save(
        &self,
        id: Option<&str>,
        source: &str,
        by: Uuid,
    ) -> anyhow::Result<Result<AdminTemplate, TemplateValidation>> {
        let valid = match validate::validate(source) {
            Ok(valid) => valid,
            Err(errors) => {
                return Ok(Err(TemplateValidation {
                    valid: false,
                    errors,
                    objects: None,
                }));
            }
        };
        let template_id = valid.template.id.clone();
        if let Some(path) = id
            && path != template_id
        {
            return Ok(Err(invalid(valid.positions.error(
                "/id",
                format!("the id must be `{path}`, the template being saved"),
            ))));
        }
        let mut tx = self.pool.begin().await?;
        lock(&mut tx, &template_id).await?;
        let newest = sqlx::query_scalar!(
            "SELECT max(version) FROM labs.templates WHERE id = $1",
            template_id
        )
        .fetch_one(&mut *tx)
        .await?;
        let next = match (id, newest) {
            (None, Some(_)) => return Err(TemplateRefusal::Exists.into()),
            (Some(_), None) => return Err(TemplateRefusal::NotFound.into()),
            (_, newest) => u32::try_from(newest.unwrap_or(0))? + 1,
        };
        if valid.template.version != next {
            return Ok(Err(invalid(valid.positions.error(
                "/version",
                format!("version must be {next}: saving makes the next version (D-120)"),
            ))));
        }
        insert(&mut tx, &valid, source, TemplateStatus::Draft, Some(by)).await?;
        tx.commit().await?;
        let saved = self.template(&template_id, Some(next)).await?;
        saved
            .map(Ok)
            .ok_or_else(|| anyhow::anyhow!("the saved template {template_id} v{next} is gone"))
    }

    async fn template(
        &self,
        id: &str,
        version: Option<u32>,
    ) -> anyhow::Result<Option<AdminTemplate>> {
        let versions = sqlx::query!(
            "SELECT version, status, source, created_at, published_at FROM labs.templates
             WHERE id = $1 ORDER BY version DESC",
            id
        )
        .fetch_all(&self.pool)
        .await?;
        let wanted = match version {
            Some(v) => i32::try_from(v)?,
            None => match versions.first() {
                Some(row) => row.version,
                None => return Ok(None),
            },
        };
        let Some(row) = versions.iter().find(|row| row.version == wanted) else {
            return Ok(None);
        };
        Ok(Some(AdminTemplate {
            id: id.to_owned(),
            version: u32::try_from(row.version)?,
            status: decode(&row.status)?,
            source: row.source.clone(),
            created_at: rfc3339(row.created_at),
            published_at: row.published_at.map(rfc3339),
            // The session view is the orchestrator's (W1); the editor shows the latest test run
            // once it is merged.
            last_test_run: None,
            versions: versions
                .iter()
                .map(|row| {
                    Ok(TemplateVersion {
                        version: u32::try_from(row.version)?,
                        status: decode(&row.status)?,
                        created_at: rfc3339(row.created_at),
                    })
                })
                .collect::<anyhow::Result<_>>()?,
        }))
    }

    async fn set_status(
        &self,
        id: &str,
        version: u32,
        status: TemplateStatus,
    ) -> anyhow::Result<Option<AdminTemplate>> {
        let mut tx = self.pool.begin().await?;
        lock(&mut tx, id).await?;
        let version = i32::try_from(version)?;
        let current = sqlx::query_scalar!(
            "SELECT status FROM labs.templates WHERE id = $1 AND version = $2 FOR UPDATE",
            id,
            version
        )
        .fetch_optional(&mut *tx)
        .await?;
        let Some(current) = current else {
            return Ok(None);
        };
        let from: TemplateStatus = decode(&current)?;
        if from != status {
            if !can_become(from, status) {
                return Err(TemplateRefusal::Transition { from, to: status }.into());
            }
            if status == TemplateStatus::Published {
                sqlx::query!(
                    "UPDATE labs.templates SET status = 'disabled'
                     WHERE id = $1 AND status = 'published' AND version <> $2",
                    id,
                    version
                )
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query!(
                "UPDATE labs.templates
                 SET status = $3,
                     published_at = CASE WHEN $3 = 'published' THEN now() ELSE published_at END
                 WHERE id = $1 AND version = $2",
                id,
                version,
                status.as_str()
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        self.template(id, Some(u32::try_from(version)?)).await
    }
}

/// Imports the seed labs: each `(id, version)` that is absent is inserted as `draft`, or as
/// `published` when `publish` is set (`KUBESEC_DEV_AUTOPUBLISH_LABS`, the dev stack only), the
/// lab's catalogue status is `ready` and the template has no published version. A draft stays a
/// draft for an administrator to test and publish (D-188). Existing rows are never changed
/// (D-127). Returns how many were inserted.
pub async fn import_seed_labs(pool: &PgPool, publish: bool) -> anyhow::Result<u32> {
    let mut inserted = 0;
    for &(file, source) in SEED_LABS {
        let valid = validate::validate(source).map_err(|errors| {
            anyhow::anyhow!("seed lab {file} is invalid: {}", errors[0].message)
        })?;
        let mut tx = pool.begin().await?;
        lock(&mut tx, &valid.template.id).await?;
        let published = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM labs.templates WHERE id = $1 AND status = 'published'"#,
            valid.template.id
        )
        .fetch_one(&mut *tx)
        .await?;
        let ready = valid
            .template
            .catalogue
            .as_ref()
            .is_some_and(|catalogue| catalogue.status == CatalogueStatus::Ready);
        let status = if publish && ready && published == 0 {
            TemplateStatus::Published
        } else {
            TemplateStatus::Draft
        };
        if insert(&mut tx, &valid, source, status, None).await? {
            inserted += 1;
            tracing::info!(
                template = %valid.template.id,
                version = valid.template.version,
                status = %status,
                "seed lab imported"
            );
        }
        tx.commit().await?;
    }
    Ok(inserted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use TemplateStatus::*;

    #[test]
    fn the_status_transitions_of_the_contract() {
        let allowed = [
            (Draft, Testing),
            (Draft, Published),
            (Testing, Draft),
            (Testing, Published),
            (Published, Disabled),
            (Disabled, Published),
        ];
        for &from in TemplateStatus::ALL {
            for &to in TemplateStatus::ALL {
                assert_eq!(
                    can_become(from, to),
                    allowed.contains(&(from, to)),
                    "{from} → {to}"
                );
            }
        }
    }
}
