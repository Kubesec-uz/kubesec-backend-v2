//! `core-api content import <dir>` (step 21, D-248): reads a tree of Markdown files with front
//! matter and saves each as a draft working copy.
//!
//! ```text
//! <dir>/courses/<course-code>.yaml                      course and module titles per language
//! <dir>/lessons/<course-code>/<nn>-<slug>.<locale>.md   a lesson's text in one language
//! <dir>/docs/<section>/…/_section.yaml                  a docs section's names per language
//! <dir>/docs/<section>/…/<slug>.<locale>.md             a docs page's text in one language
//! ```
//!
//! Nothing is published. A missing course (status `draft`), module, lesson, docs section or page
//! is created; what exists keeps its names. A working copy someone saved after the last import
//! is left alone and reported; a file that has not changed since it was imported writes nothing,
//! so the command may run twice.

use std::path::{Path, PathBuf};

use platform::error::{ApiError, ApiResult};
use platform::i18n::Locale;
use saphyr::LoadableYamlNode;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::{Acquire, PgConnection};
use uuid::Uuid;

use super::content::{Content, DraftTexts, published_copy, working_copy};
use super::docs;
use crate::app::content::{DocNodeKind, NewDocNode, Owner, OwnerKind, SectionName};
use crate::domain::{is_slug, slug_from};
use crate::markdown;

/// What the importer did with one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportOutcome {
    /// A new draft was written.
    Created,
    /// The draft the last import wrote was replaced.
    Updated,
    /// The file is what the last import read: nothing was written.
    Unchanged,
    /// The working copy was saved by someone after the last import (or waits for review): it was
    /// left alone.
    EditedSince,
    /// The file could not be imported.
    Failed,
}

impl ImportOutcome {
    /// The word of the report.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
            Self::Unchanged => "unchanged",
            Self::EditedSince => "edited-since",
            Self::Failed => "failed",
        }
    }
}

/// One line of the importer's report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportLine {
    /// The file, relative to the directory.
    pub file: String,
    /// What happened.
    pub outcome: ImportOutcome,
    /// Why, for `failed` and `edited-since`; what was created besides the draft otherwise.
    pub detail: String,
    /// The audit target of a draft that was written (`lesson:<id>:<locale>`).
    pub target: Option<String>,
    /// The revision that was written.
    pub revision: Option<Uuid>,
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// One line per file, in the order they were read.
    pub lines: Vec<ImportLine>,
}

impl ImportReport {
    /// How many files ended with `outcome`.
    pub fn count(&self, outcome: ImportOutcome) -> usize {
        self.lines.iter().filter(|l| l.outcome == outcome).count()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Names {
    uz: Option<String>,
    ru: Option<String>,
    en: Option<String>,
}

impl Names {
    fn translations(&self) -> [(Locale, Option<&String>); 2] {
        [
            (Locale::Ru, self.ru.as_ref()),
            (Locale::En, self.en.as_ref()),
        ]
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModuleFile {
    title: Names,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CourseFile {
    code: Option<String>,
    slug: Option<String>,
    level: Option<i16>,
    title: Names,
    /// The lead of the course page, per language.
    #[serde(default)]
    summary: Names,
    #[serde(default)]
    modules: Vec<ModuleFile>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SectionFile {
    #[serde(default)]
    title: Names,
    #[serde(default)]
    slug: Names,
}

/// The course's summary in a language, trimmed; empty when the file has none.
fn summary_of(summary: &Names, locale: Locale) -> &str {
    let text = match locale {
        Locale::Uz => &summary.uz,
        Locale::Ru => &summary.ru,
        Locale::En => &summary.en,
    };
    text.as_deref().map_or("", str::trim)
}

fn read_yaml<T: serde::de::DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
    let source = std::fs::read_to_string(path)?;
    let documents = saphyr::Yaml::load_from_str(&source)?;
    let [document] = documents.as_slice() else {
        anyhow::bail!("one YAML document is expected");
    };
    let value = markdown::yaml_json(document).map_err(|error| anyhow::anyhow!(error))?;
    Ok(serde_json::from_value(value)?)
}

/// The files of a directory, sorted by name; nothing when there is no such directory.
fn entries(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    paths.sort();
    Ok(paths)
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `<stem>.<locale>.md` as (stem, locale).
fn text_file(path: &Path) -> Option<(String, Locale)> {
    let name = name_of(path);
    let rest = name.strip_suffix(".md")?;
    let (stem, locale) = rest.rsplit_once('.')?;
    Some((stem.to_owned(), locale.parse().ok()?))
}

/// The Uzbek file of an item first: it creates what the others translate.
fn uzbek_first(files: &mut [(PathBuf, String, Locale)]) {
    let rank = |locale: Locale| match locale {
        Locale::Uz => 0,
        Locale::Ru => 1,
        Locale::En => 2,
    };
    files.sort_by(|a, b| (rank(a.2), &a.1).cmp(&(rank(b.2), &b.1)));
}

fn reason(error: &ApiError) -> String {
    match error {
        ApiError::Validation(fields) => fields
            .iter()
            .map(|field| format!("{}: {}", field.field, field.message.render(Locale::En)))
            .collect::<Vec<_>>()
            .join("; "),
        ApiError::Conflict(message) | ApiError::Unprocessable(message) => {
            message.render(Locale::En)
        }
        other => other.to_string(),
    }
}

/// What one file became.
struct Written {
    outcome: ImportOutcome,
    detail: String,
    target: Option<String>,
    revision: Option<Uuid>,
}

impl Written {
    fn refused(detail: impl Into<String>) -> ApiResult<Self> {
        Ok(Self {
            outcome: ImportOutcome::Failed,
            detail: detail.into(),
            target: None,
            revision: None,
        })
    }
}

impl Content {
    /// Imports a directory on the caller's transaction, each file in its own savepoint: a file
    /// that fails changes nothing and the others go on. The caller writes the audit entries of
    /// the lines with a `target` and commits, or rolls back for a dry run.
    pub async fn import_dir(
        &self,
        conn: &mut PgConnection,
        dir: &Path,
    ) -> anyhow::Result<ImportReport> {
        let mut report = ImportReport::default();
        for path in entries(&dir.join("courses"))? {
            if path.extension().is_some_and(|e| e == "yaml" || e == "yml") {
                let outcome = self.one(conn, dir, &path, Job::Course).await?;
                report.lines.push(outcome);
            }
        }
        for course in entries(&dir.join("lessons"))? {
            if !course.is_dir() {
                continue;
            }
            let mut files: Vec<(PathBuf, String, Locale)> = entries(&course)?
                .into_iter()
                .filter_map(|path| text_file(&path).map(|(stem, locale)| (path, stem, locale)))
                .collect();
            uzbek_first(&mut files);
            for (path, stem, locale) in files {
                let job = Job::Lesson {
                    course: name_of(&course),
                    stem,
                    locale,
                };
                report.lines.push(self.one(conn, dir, &path, job).await?);
            }
        }
        self.docs_dir(conn, dir, &dir.join("docs"), &mut Vec::new(), &mut report)
            .await?;
        Ok(report)
    }

    async fn docs_dir(
        &self,
        conn: &mut PgConnection,
        root: &Path,
        dir: &Path,
        sections: &mut Vec<String>,
        report: &mut ImportReport,
    ) -> anyhow::Result<()> {
        let all = entries(dir)?;
        if !sections.is_empty() {
            let job = Job::Section {
                path: sections.clone(),
            };
            let line = self
                .one(conn, root, &dir.join("_section.yaml"), job)
                .await?;
            if line.outcome != ImportOutcome::Unchanged {
                report.lines.push(line);
            }
        }
        let mut files: Vec<(PathBuf, String, Locale)> = all
            .iter()
            .filter(|path| path.is_file())
            .filter_map(|path| text_file(path).map(|(stem, locale)| (path.clone(), stem, locale)))
            .collect();
        uzbek_first(&mut files);
        for (path, stem, locale) in files {
            let job = Job::Doc {
                sections: sections.clone(),
                stem,
                locale,
            };
            report.lines.push(self.one(conn, root, &path, job).await?);
        }
        for path in all.iter().filter(|path| path.is_dir()) {
            sections.push(name_of(path));
            Box::pin(self.docs_dir(conn, root, path, sections, report)).await?;
            sections.pop();
        }
        Ok(())
    }

    /// One file in its savepoint.
    async fn one(
        &self,
        conn: &mut PgConnection,
        root: &Path,
        path: &Path,
        job: Job,
    ) -> anyhow::Result<ImportLine> {
        let file = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned();
        let mut step = conn.begin().await?;
        let result = match &job {
            Job::Course => self.course_file(&mut step, path).await,
            Job::Section { path: sections } => self.section_file(&mut step, path, sections).await,
            Job::Lesson {
                course,
                stem,
                locale,
            } => {
                self.lesson_file(&mut step, path, course, stem, *locale)
                    .await
            }
            Job::Doc {
                sections,
                stem,
                locale,
            } => {
                self.doc_file(&mut step, path, sections, stem, *locale)
                    .await
            }
        };
        let written = match result {
            Ok(written) if written.outcome != ImportOutcome::Failed => {
                step.commit().await?;
                written
            }
            Ok(written) => {
                step.rollback().await?;
                written
            }
            Err(ApiError::Internal(error)) => return Err(error),
            Err(error) => {
                step.rollback().await?;
                Written {
                    outcome: ImportOutcome::Failed,
                    detail: reason(&error),
                    target: None,
                    revision: None,
                }
            }
        };
        Ok(ImportLine {
            file,
            outcome: written.outcome,
            detail: written.detail,
            target: written.target,
            revision: written.revision,
        })
    }

    async fn course_file(&self, conn: &mut PgConnection, path: &Path) -> ApiResult<Written> {
        let file: CourseFile = match read_yaml(path) {
            Ok(file) => file,
            Err(error) => return Written::refused(format!("{error:#}")),
        };
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let code = file.code.clone().unwrap_or_else(|| stem.clone());
        if code != stem {
            return Written::refused(format!("code {code:?} is not the file's name"));
        }
        let Some(title) = file.title.uz.clone().filter(|t| !t.trim().is_empty()) else {
            return Written::refused("title.uz is missing");
        };
        let mut made = Vec::new();
        let (course, created) =
            match Self::course_by_code(conn, &code, Some((&title, &file))).await? {
                Some(found) => found,
                None => return Written::refused("no slug could be made for the course"),
            };
        if created {
            made.push("course".to_owned());
        }
        for (locale, title) in file.title.translations() {
            if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
                sqlx::query!(
                    "INSERT INTO catalog.course_translations
                         (course_id, locale, status, title, summary)
                     VALUES ($1, $2, 'draft', $3, $4) ON CONFLICT DO NOTHING",
                    course,
                    locale.as_str(),
                    title.trim(),
                    summary_of(&file.summary, locale)
                )
                .execute(&mut *conn)
                .await?;
            }
        }
        for (position, module) in file.modules.iter().enumerate() {
            let position = i32::try_from(position).map_err(anyhow::Error::from)?;
            let title = module.title.uz.clone().unwrap_or_default();
            let (id, created) = Self::module_at(conn, course, position, title.trim()).await?;
            if created {
                made.push(format!("module {}", position + 1));
            }
            for (locale, title) in module.title.translations() {
                if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
                    sqlx::query!(
                        "INSERT INTO catalog.module_translations (module_id, locale, status, title)
                         VALUES ($1, $2, 'draft', $3) ON CONFLICT DO NOTHING",
                        id,
                        locale.as_str(),
                        title.trim()
                    )
                    .execute(&mut *conn)
                    .await?;
                }
            }
        }
        Ok(Written {
            outcome: if made.is_empty() {
                ImportOutcome::Unchanged
            } else {
                ImportOutcome::Created
            },
            detail: made.join(", "),
            target: None,
            revision: None,
        })
    }

    /// The course with this code and whether it was created now (as a draft; `new` gives its
    /// title, else the code stands in).
    async fn course_by_code(
        conn: &mut PgConnection,
        code: &str,
        new: Option<(&str, &CourseFile)>,
    ) -> ApiResult<Option<(Uuid, bool)>> {
        let found = sqlx::query_scalar!("SELECT id FROM catalog.courses WHERE code = $1", code)
            .fetch_optional(&mut *conn)
            .await?;
        if let Some(id) = found {
            return Ok(Some((id, false)));
        }
        let title = new.map_or(code, |(title, _)| title).trim();
        let wanted = new
            .and_then(|(_, file)| file.slug.clone())
            .or_else(|| slug_from(title))
            .or_else(|| slug_from(code));
        let Some(mut slug) = wanted.filter(|slug| is_slug(slug)) else {
            return Ok(None);
        };
        let taken = sqlx::query_scalar!("SELECT id FROM catalog.courses WHERE slug = $1", slug)
            .fetch_optional(&mut *conn)
            .await?;
        if taken.is_some() {
            slug = slug_from(&format!("{slug}-{code}")).unwrap_or(slug);
        }
        let level = new.and_then(|(_, file)| file.level).unwrap_or(1);
        let summary = new.map_or("", |(_, file)| summary_of(&file.summary, Locale::Uz));
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO catalog.courses (id, slug, code, title, level, tag, status, summary)
             VALUES ($1, $2, $3, $4, $5, 'practical', 'draft', $6)",
            id,
            slug,
            code,
            title,
            level.clamp(1, 3),
            summary
        )
        .execute(conn)
        .await?;
        Ok(Some((id, true)))
    }

    /// The module at a place of a course (from 0) and whether it was created now, with the
    /// modules before it that were missing. A module without a title is named by its number.
    async fn module_at(
        conn: &mut PgConnection,
        course: Uuid,
        position: i32,
        title: &str,
    ) -> ApiResult<(Uuid, bool)> {
        let existing = sqlx::query_scalar!(
            "SELECT id FROM catalog.modules WHERE course_id = $1 ORDER BY position, id",
            course
        )
        .fetch_all(&mut *conn)
        .await?;
        let wanted = usize::try_from(position).unwrap_or(0);
        if let Some(id) = existing.get(wanted) {
            return Ok((*id, false));
        }
        let mut last = Uuid::nil();
        for at in existing.len()..=wanted {
            let name = if at == wanted && !title.is_empty() {
                title.to_owned()
            } else {
                format!("Modul {}", at + 1)
            };
            last = Uuid::now_v7();
            sqlx::query!(
                "INSERT INTO catalog.modules (id, course_id, position, title)
                 SELECT $1, $2, coalesce(max(position) + 1, 0), $3
                 FROM catalog.modules WHERE course_id = $2",
                last,
                course,
                name
            )
            .execute(&mut *conn)
            .await?;
        }
        Ok((last, true))
    }

    async fn lesson_file(
        &self,
        conn: &mut PgConnection,
        path: &Path,
        code: &str,
        stem: &str,
        locale: Locale,
    ) -> ApiResult<Written> {
        let source = match std::fs::read_to_string(path) {
            Ok(source) => source,
            Err(error) => return Written::refused(error.to_string()),
        };
        let document = markdown::parse(&source).map_err(ApiError::Validation)?;
        let front = &document.front;
        // `03-network-policy` names the lesson `network-policy`; the number only orders files.
        let slug = match stem.split_once('-') {
            Some((number, rest)) if number.chars().all(|c| c.is_ascii_digit()) => rest,
            _ => stem,
        };
        if !is_slug(slug) {
            return Written::refused(format!("{slug:?} is not a slug"));
        }
        let other = front.kind.as_deref().is_some_and(|kind| kind != "lesson")
            || front.course.as_deref().is_some_and(|course| course != code)
            || front.slug.as_deref().is_some_and(|s| s != slug)
            || front.locale.is_some_and(|l| l != locale);
        if other {
            return Written::refused("kind, course, slug or locale is not the file's place");
        }
        let mut made = Vec::new();
        let Some((course, created)) = Self::course_by_code(conn, code, None).await? else {
            return Written::refused("no slug could be made for the course");
        };
        if created {
            made.push("course".to_owned());
        }
        let found = sqlx::query_scalar!(
            "SELECT id FROM catalog.lessons WHERE course_id = $1 AND slug = $2",
            course,
            slug
        )
        .fetch_optional(&mut *conn)
        .await?;
        let lesson = match found {
            Some(id) => id,
            None if locale != Locale::Uz => {
                return Written::refused("the lesson does not exist: import its Uzbek file first");
            }
            None => {
                let position = front.module.unwrap_or(1).max(1) - 1;
                let (module, created) = Self::module_at(conn, course, position, "").await?;
                if created {
                    made.push(format!("module {}", position + 1));
                }
                made.push("lesson".to_owned());
                Self::insert_text_lesson(conn, course, module, slug, &front.title).await?
            }
        };
        let owner = Owner::lesson(lesson);
        let draft = Self::draft_of(front, document.blocks.clone(), OwnerKind::Lesson);
        let texts = self.check_draft(owner, locale, &draft)?;
        let mut written = Self::write_import(conn, owner, locale, &texts, &source).await?;
        if locale == Locale::Uz
            && matches!(
                written.outcome,
                ImportOutcome::Created | ImportOutcome::Updated
            )
        {
            let patch = Self::meta_patch_of(conn, course, front).await?;
            if !patch.changed().is_empty() {
                self.write_meta(conn, lesson, course, &patch, false).await?;
            }
        }
        if !made.is_empty() {
            written.detail = made.join(", ");
        }
        Ok(written)
    }

    async fn section_file(
        &self,
        conn: &mut PgConnection,
        path: &Path,
        sections: &[String],
    ) -> ApiResult<Written> {
        let file: SectionFile = if path.is_file() {
            match read_yaml(path) {
                Ok(file) => file,
                Err(error) => return Written::refused(format!("{error:#}")),
            }
        } else {
            SectionFile::default()
        };
        let slug = sections.last().cloned().unwrap_or_default();
        if !is_slug(&slug) {
            return Written::refused(format!("{slug:?} is not a slug"));
        }
        docs::lock_tree(conn).await?;
        let tree = docs::Tree::load(conn).await?;
        if tree.section_at(sections).is_some() {
            return Ok(Written {
                outcome: ImportOutcome::Unchanged,
                detail: String::new(),
                target: None,
                revision: None,
            });
        }
        let parent = match sections.len() {
            0 | 1 => None,
            n => match tree.section_at(&sections[..n - 1]) {
                Some(parent) => Some(parent),
                None => return Written::refused("the section above could not be created"),
            },
        };
        let id = docs::create_node(
            conn,
            &NewDocNode {
                parent_id: parent,
                kind: DocNodeKind::Section,
            },
        )
        .await?;
        // A section without a title is named by its slug until someone names it.
        let title = file.title.uz.clone().unwrap_or_else(|| slug.clone());
        let name = SectionName {
            title,
            slug: slug.clone(),
        };
        docs::name_section(conn, id, Locale::Uz, &name).await?;
        let translated = [
            (Locale::Ru, &file.title.ru, &file.slug.ru),
            (Locale::En, &file.title.en, &file.slug.en),
        ];
        for (locale, title, own) in translated {
            if let Some(title) = title {
                let name = SectionName {
                    title: title.clone(),
                    slug: own.clone().unwrap_or_else(|| slug.clone()),
                };
                docs::name_section(conn, id, locale, &name).await?;
            }
        }
        Ok(Written {
            outcome: ImportOutcome::Created,
            detail: "section".to_owned(),
            target: None,
            revision: None,
        })
    }

    async fn doc_file(
        &self,
        conn: &mut PgConnection,
        path: &Path,
        sections: &[String],
        stem: &str,
        locale: Locale,
    ) -> ApiResult<Written> {
        let source = match std::fs::read_to_string(path) {
            Ok(source) => source,
            Err(error) => return Written::refused(error.to_string()),
        };
        let document = markdown::parse(&source).map_err(ApiError::Validation)?;
        let front = &document.front;
        if !is_slug(stem) {
            return Written::refused(format!("{stem:?} is not a slug"));
        }
        let place = sections.join("/");
        // The file's name is the page's Uzbek slug; `slug` in a translation is its own.
        let other = front.kind.as_deref().is_some_and(|kind| kind != "doc")
            || front
                .section
                .as_deref()
                .is_some_and(|s| s.trim_matches('/') != place)
            || front.locale.is_some_and(|l| l != locale)
            || front.page.as_deref().is_some_and(|page| page != stem)
            || (locale == Locale::Uz && front.slug.as_deref().is_some_and(|s| s != stem));
        if other {
            return Written::refused("kind, section, slug, page or locale is not the file's place");
        }
        docs::lock_tree(conn).await?;
        let tree = docs::Tree::load(conn).await?;
        let parent = if sections.is_empty() {
            None
        } else {
            match tree.section_at(sections) {
                Some(parent) => Some(parent),
                None => return Written::refused("the section does not exist"),
            }
        };
        let mut made = String::new();
        let page = match tree.page_in(parent, stem) {
            Some(id) => id,
            None if locale != Locale::Uz => {
                return Written::refused("the page does not exist: import its Uzbek file first");
            }
            None => {
                "page".clone_into(&mut made);
                docs::create_node(
                    conn,
                    &NewDocNode {
                        parent_id: parent,
                        kind: DocNodeKind::Page,
                    },
                )
                .await?
            }
        };
        let owner = Owner::doc(page);
        let mut draft = Self::draft_of(front, document.blocks.clone(), OwnerKind::Doc);
        draft.slug = match locale {
            Locale::Uz => Some(stem.to_owned()),
            _ => front.slug.clone().filter(|slug| slug != stem),
        };
        let texts = self.check_draft(owner, locale, &draft)?;
        if let Some(slug) = &texts.slug {
            docs::check_sibling_slug(conn, page, parent, locale, slug).await?;
        }
        let mut written = Self::write_import(conn, owner, locale, &texts, &source).await?;
        if !made.is_empty() {
            written.detail = made;
        }
        Ok(written)
    }

    /// Writes a file's texts as the working copy unless the file is what the last import read,
    /// or someone saved the working copy since.
    async fn write_import(
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        texts: &DraftTexts,
        source: &str,
    ) -> ApiResult<Written> {
        let hash = hex::encode(Sha256::digest(source.as_bytes()));
        let done = |outcome, detail: &str| Written {
            outcome,
            detail: detail.to_owned(),
            target: None,
            revision: None,
        };
        let working = working_copy(conn, owner, locale).await?;
        let outcome = match &working {
            Some(working) => {
                let mark = sqlx::query!(
                    r#"SELECT import_hash, imported_at IS NOT DISTINCT FROM updated_at AS "ours!"
                       FROM catalog.content_revisions WHERE id = $1"#,
                    working.id
                )
                .fetch_one(&mut *conn)
                .await?;
                if working.state == "submitted" {
                    return Ok(done(
                        ImportOutcome::EditedSince,
                        "the working copy waits for review",
                    ));
                }
                if !mark.ours {
                    return Ok(done(
                        ImportOutcome::EditedSince,
                        "the working copy was saved after the last import",
                    ));
                }
                if mark.import_hash.as_deref() == Some(hash.as_str()) {
                    return Ok(done(ImportOutcome::Unchanged, ""));
                }
                ImportOutcome::Updated
            }
            None => {
                // Published since it was imported: the file is still what readers get.
                let published = match published_copy(conn, owner, locale).await? {
                    Some(row) => {
                        sqlx::query_scalar!(
                            "SELECT import_hash FROM catalog.content_revisions WHERE id = $1",
                            row.id
                        )
                        .fetch_one(&mut *conn)
                        .await?
                    }
                    None => None,
                };
                if published.as_deref() == Some(hash.as_str()) {
                    return Ok(done(ImportOutcome::Unchanged, ""));
                }
                ImportOutcome::Created
            }
        };
        let row = Self::write_working(conn, owner, locale, texts, None).await?;
        sqlx::query!(
            "UPDATE catalog.content_revisions SET imported_at = updated_at, import_hash = $2
             WHERE id = $1",
            row.id,
            hash
        )
        .execute(conn)
        .await?;
        Ok(Written {
            outcome,
            detail: String::new(),
            target: Some(owner.target(locale)),
            revision: Some(row.id),
        })
    }
}

enum Job {
    Course,
    Section {
        path: Vec<String>,
    },
    Lesson {
        course: String,
        stem: String,
        locale: Locale,
    },
    Doc {
        sections: Vec<String>,
        stem: String,
        locale: Locale,
    },
}
