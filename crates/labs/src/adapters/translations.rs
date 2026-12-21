//! Lab template translations in PostgreSQL (D-213): the reviewed texts learners get in their
//! language, and the translation counters (D-214).

use std::borrow::Cow;
use std::collections::HashMap;

use catalog::app::{TranslationCounts, TranslationKindCounts, TranslationLocales};
use catalog::domain::{TextLocale, TranslatableKind};
use platform::i18n::Locale;
use sqlx::PgPool;

use super::db::TemplateRow;
use crate::template::LabTemplate;
use crate::translations::TemplateTexts;

#[derive(sqlx::FromRow)]
struct RawTexts {
    template_id: String,
    version: i32,
    title: String,
    description: String,
    category: Option<String>,
    tasks: serde_json::Value,
    checks: serde_json::Value,
    hints: Vec<String>,
}

impl TryFrom<RawTexts> for TemplateTexts {
    type Error = anyhow::Error;
    fn try_from(raw: RawTexts) -> anyhow::Result<Self> {
        Ok(Self {
            version: u32::try_from(raw.version)?,
            title: raw.title,
            description: raw.description,
            category: raw.category,
            tasks: serde_json::from_value(raw.tasks)?,
            checks: serde_json::from_value(raw.checks)?,
            hints: raw.hints,
        })
    }
}

/// The reviewed `locale` texts of these templates, by template id. Uzbek has none: it is the
/// templates' own language.
pub(crate) async fn reviewed(
    pool: &PgPool,
    ids: &[&str],
    locale: Locale,
) -> anyhow::Result<HashMap<String, TemplateTexts>> {
    if locale == Locale::Uz || ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<RawTexts> = sqlx::query_as(
        "SELECT template_id, version, title, description, category, tasks, checks, hints \
         FROM labs.template_translations \
         WHERE template_id = ANY($1) AND locale = $2 AND status = 'reviewed'",
    )
    .bind(ids)
    .bind(locale.as_str())
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|raw| Ok((raw.template_id.clone(), TemplateTexts::try_from(raw)?)))
        .collect()
}

/// `spec` in a reader's language: its reviewed translation when one fits it, else the Uzbek
/// source; and which of the two it is.
pub(crate) fn localized<'a>(
    spec: &'a LabTemplate,
    texts: Option<&TemplateTexts>,
    requested: Locale,
) -> (Cow<'a, LabTemplate>, TextLocale) {
    match texts.and_then(|texts| texts.apply(spec)) {
        Some(translated) => (Cow::Owned(translated), TextLocale::served(requested, true)),
        None => (Cow::Borrowed(spec), TextLocale::served(requested, false)),
    }
}

/// One template version in a reader's language, and the language of its texts.
pub(crate) async fn localize<'a>(
    pool: &PgPool,
    spec: &'a LabTemplate,
    requested: Locale,
) -> anyhow::Result<(Cow<'a, LabTemplate>, TextLocale)> {
    let found = reviewed(pool, &[spec.id.as_str()], requested).await?;
    Ok(localized(spec, found.get(&spec.id), requested))
}

/// Templates in a reader's language, each with the language of its texts.
pub(crate) async fn localize_all(
    pool: &PgPool,
    templates: Vec<TemplateRow>,
    requested: Locale,
) -> anyhow::Result<Vec<(TemplateRow, TextLocale)>> {
    let ids: Vec<&str> = templates.iter().map(|t| t.id.as_str()).collect();
    let texts = reviewed(pool, &ids, requested).await?;
    Ok(templates
        .into_iter()
        .map(|mut template| {
            let (spec, text) = localized(&template.spec, texts.get(&template.id), requested);
            if let Cow::Owned(spec) = spec {
                template.spec = spec;
            }
            (template, text)
        })
        .collect())
}

/// The counters of lab templates: every template id once. A translation is `reviewed` only for
/// the version learners start now (the published one, else the newest); a reviewed translation
/// of an older version counts as `draft`, since learners do not get it.
pub(crate) async fn counts(pool: &PgPool) -> anyhow::Result<TranslationKindCounts> {
    let (total, ru_draft, ru_reviewed, en_draft, en_reviewed): (i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "WITH current AS ( \
               SELECT DISTINCT ON (id) id, version FROM labs.templates \
               ORDER BY id, (status = 'published') DESC, version DESC) \
             SELECT count(*), \
               count(*) FILTER (WHERE ru.template_id IS NOT NULL \
                 AND NOT (ru.status = 'reviewed' AND ru.version = c.version)), \
               count(*) FILTER (WHERE ru.status = 'reviewed' AND ru.version = c.version), \
               count(*) FILTER (WHERE en.template_id IS NOT NULL \
                 AND NOT (en.status = 'reviewed' AND en.version = c.version)), \
               count(*) FILTER (WHERE en.status = 'reviewed' AND en.version = c.version) \
             FROM current c \
             LEFT JOIN labs.template_translations ru ON ru.template_id = c.id AND ru.locale = 'ru' \
             LEFT JOIN labs.template_translations en ON en.template_id = c.id AND en.locale = 'en'",
        )
        .fetch_one(pool)
        .await?;
    Ok(TranslationKindCounts {
        kind: TranslatableKind::LabTemplate,
        total,
        locales: TranslationLocales {
            ru: TranslationCounts::of(total, ru_draft, ru_reviewed),
            en: TranslationCounts::of(total, en_draft, en_reviewed),
        },
    })
}
