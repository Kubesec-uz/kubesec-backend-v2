//! The translation counters of courses, modules and lessons (D-214): how many of each have a
//! Russian and an English text, and in which review state. A lesson's texts are revisions
//! (D-240): a published one counts as reviewed, a working copy alone as a draft.

use platform::vocab::decode;

use super::db::PgCatalog;
use crate::app::{TranslationCounts, TranslationKindCounts, TranslationLocales};
use crate::domain::TranslatableKind;

impl PgCatalog {
    /// Courses, modules and lessons of every status, with their translations' states.
    pub(crate) async fn count_translations(&self) -> anyhow::Result<Vec<TranslationKindCounts>> {
        let rows = sqlx::query!(
            r#"
            SELECT 'course' AS "kind!", count(*) AS "total!",
                   count(*) FILTER (WHERE ru.status = 'draft') AS "ru_draft!",
                   count(*) FILTER (WHERE ru.status = 'reviewed') AS "ru_reviewed!",
                   count(*) FILTER (WHERE en.status = 'draft') AS "en_draft!",
                   count(*) FILTER (WHERE en.status = 'reviewed') AS "en_reviewed!"
            FROM catalog.courses c
            LEFT JOIN catalog.course_translations ru ON ru.course_id = c.id AND ru.locale = 'ru'
            LEFT JOIN catalog.course_translations en ON en.course_id = c.id AND en.locale = 'en'
            UNION ALL
            SELECT 'module', count(*),
                   count(*) FILTER (WHERE ru.status = 'draft'),
                   count(*) FILTER (WHERE ru.status = 'reviewed'),
                   count(*) FILTER (WHERE en.status = 'draft'),
                   count(*) FILTER (WHERE en.status = 'reviewed')
            FROM catalog.modules m
            LEFT JOIN catalog.module_translations ru ON ru.module_id = m.id AND ru.locale = 'ru'
            LEFT JOIN catalog.module_translations en ON en.module_id = m.id AND en.locale = 'en'
            UNION ALL
            SELECT 'lesson', count(*),
                   count(*) FILTER (WHERE ru.state = 'draft'),
                   count(*) FILTER (WHERE ru.state = 'published'),
                   count(*) FILTER (WHERE en.state = 'draft'),
                   count(*) FILTER (WHERE en.state = 'published')
            FROM catalog.lessons l
            LEFT JOIN LATERAL (
                SELECT CASE WHEN bool_or(state = 'published') THEN 'published' ELSE 'draft' END
                         AS state
                FROM catalog.content_revisions
                WHERE owner_kind = 'lesson' AND owner_id = l.id AND locale = 'ru'
                  AND state <> 'superseded'
                HAVING count(*) > 0) ru ON true
            LEFT JOIN LATERAL (
                SELECT CASE WHEN bool_or(state = 'published') THEN 'published' ELSE 'draft' END
                         AS state
                FROM catalog.content_revisions
                WHERE owner_kind = 'lesson' AND owner_id = l.id AND locale = 'en'
                  AND state <> 'superseded'
                HAVING count(*) > 0) en ON true
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(TranslationKindCounts {
                    kind: decode::<TranslatableKind>(&r.kind)?,
                    total: r.total,
                    locales: TranslationLocales {
                        ru: TranslationCounts::of(r.total, r.ru_draft, r.ru_reviewed),
                        en: TranslationCounts::of(r.total, r.en_draft, r.en_reviewed),
                    },
                })
            })
            .collect()
    }
}
