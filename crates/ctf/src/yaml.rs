//! Challenges as YAML (D-232): one challenge per document, checked against
//! `api/ctf-challenge.schema.json` (embedded) like a lab template, with the line and column of
//! every error. An export never has a flag: a static flag is written as its keyed hash, a regex
//! pattern as its sealed text, a dynamic flag as nothing, so a file imports back only on a server
//! with the same keys.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use labs::app::TemplateError;
use labs::validate::Positions;
use platform::error::ApiError;
use platform::i18n::Locale;
use saphyr::{Mapping, Scalar, Yaml, YamlEmitter};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::domain::{
    Category, ChallengeDifficulty, ChallengeKind, FlagKind, RichNode, Scoring, clean_description,
};
use crate::flags;

/// The challenge format (JSON Schema draft-07), as served to the admin editor.
pub const SCHEMA_JSON: &str = include_str!("../../../api/ctf-challenge.schema.json");

/// Longest challenge source, in characters.
pub const MAX_SOURCE_CHARS: usize = 200_000;

#[expect(
    clippy::expect_used,
    reason = "the schema is embedded at build time; tests::the_schema_is_json reads it"
)]
static SCHEMA: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(SCHEMA_JSON).expect("the embedded schema is JSON"));

#[expect(
    clippy::expect_used,
    reason = "the schema is embedded at build time; every parsing test compiles it"
)]
static VALIDATOR: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    jsonschema::draft7::new(&SCHEMA).expect("the embedded schema is a valid draft-07 schema")
});

/// The challenge format as JSON.
pub fn schema() -> &'static Value {
    &SCHEMA
}

/// A challenge file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChallengeFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    pub slug: String,
    pub kind: ChallengeKind,
    pub category: Category,
    pub difficulty: ChallengeDifficulty,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub title: String,
    #[serde(default)]
    pub description: Vec<RichNode>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, FileTranslation>,
    pub scoring: Scoring,
    pub points: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_points: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decay: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<FileFlag>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<FileHint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<FileAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileTranslation {
    pub title: String,
    #[serde(default)]
    pub description: Vec<RichNode>,
}

/// The flag of a file: its plain `value` (imports only), or the stored `hash` / `sealed` form.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileFlag {
    pub kind: FlagKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case_sensitive: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<bool>,
}

impl std::fmt::Debug for FileFlag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileFlag")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileHint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    pub cost: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlock_after_minutes: Option<i32>,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_ru: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_en: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileAttachment {
    pub name: String,
    pub sha256: String,
}

/// A challenge file that passed the schema and the rules, with the positions of its nodes for
/// errors found later (the lab template, the slug in use).
#[derive(Debug, Clone)]
pub(crate) struct Parsed {
    pub file: ChallengeFile,
    pub positions: Positions,
}

fn plain(message: String) -> TemplateError {
    TemplateError {
        line: None,
        column: None,
        path: None,
        message,
    }
}

/// The first sentence of a schema error: jsonschema repeats the whole value after it.
fn short(message: &str) -> String {
    let mut text: String = message.chars().take(300).collect();
    if text.len() < message.len() {
        text.push('…');
    }
    text
}

/// Reads and checks a challenge's YAML.
pub(crate) fn parse(source: &str) -> Result<Parsed, Vec<TemplateError>> {
    if source.chars().count() > MAX_SOURCE_CHARS {
        return Err(vec![plain(format!(
            "the challenge is longer than {MAX_SOURCE_CHARS} characters"
        ))]);
    }
    let (json, positions) = labs::validate::yaml_with_positions(source)?;
    let mut errors: Vec<TemplateError> = VALIDATOR
        .iter_errors(&json)
        .map(|error| {
            let pointer = error.instance_path().as_str().to_owned();
            positions.error(&pointer, short(&error.to_string()))
        })
        .collect();
    if !errors.is_empty() {
        errors.sort_by_key(|error| (error.line, error.column));
        return Err(errors);
    }
    let mut file: ChallengeFile =
        serde_json::from_value(json).map_err(|error| vec![plain(short(&error.to_string()))])?;
    rules(&mut file, &positions, &mut errors);
    if errors.is_empty() {
        Ok(Parsed { file, positions })
    } else {
        errors.sort_by_key(|error| (error.line, error.column));
        Err(errors)
    }
}

/// A description as it may be stored, its errors at their nodes.
fn description(
    pointer: &str,
    nodes: &mut Vec<RichNode>,
    positions: &Positions,
    errors: &mut Vec<TemplateError>,
) {
    match clean_description(pointer, std::mem::take(nodes)) {
        Ok(clean) => *nodes = clean,
        Err(ApiError::Validation(fields)) => errors.extend(
            fields
                .iter()
                .map(|field| positions.error(&field.field, field.message.render(Locale::En))),
        ),
        Err(other) => errors.push(positions.error(pointer, other.to_string())),
    }
}

/// The rules a schema cannot state.
fn rules(file: &mut ChallengeFile, positions: &Positions, errors: &mut Vec<TemplateError>) {
    description("/description", &mut file.description, positions, errors);
    for (locale, translation) in &mut file.translations {
        description(
            &format!("/translations/{locale}/description"),
            &mut translation.description,
            positions,
            errors,
        );
    }
    if file.min_points.is_some_and(|min| min > file.points) {
        errors.push(positions.error("/min_points", "min_points must not be above points"));
    }
    match (file.kind, &file.template) {
        (ChallengeKind::Instance, None) => {
            errors.push(positions.error("/kind", "an instance challenge needs `template`"));
        }
        (ChallengeKind::Static, Some(_)) => {
            errors.push(positions.error("/template", "a static challenge has no `template`"));
        }
        _ => {}
    }
    let Some(flag) = &file.flag else { return };
    let given = [
        flag.value.is_some(),
        flag.hash.is_some(),
        flag.sealed.is_some(),
    ]
    .iter()
    .filter(|given| **given)
    .count();
    match flag.kind {
        FlagKind::Static => {
            if given != 1 || flag.sealed.is_some() {
                errors.push(positions.error(
                    "/flag",
                    "a static flag has exactly one of `value` and `hash`",
                ));
            }
        }
        FlagKind::Regex => {
            if given != 1 || flag.hash.is_some() {
                errors.push(positions.error(
                    "/flag",
                    "a regex flag has exactly one of `value` and `sealed`",
                ));
            }
            if let Some(pattern) = &flag.value
                && let Err(reason) =
                    flags::compile_regex(pattern, flag.case_sensitive.unwrap_or(true))
            {
                errors.push(positions.error("/flag/value", format!("invalid pattern: {reason}")));
            }
        }
        FlagKind::Dynamic => {
            if given != 0 {
                errors.push(positions.error(
                    "/flag",
                    "a dynamic flag has no value: it is computed for each participant",
                ));
            }
            if file.kind != ChallengeKind::Instance {
                errors.push(
                    positions.error("/flag/kind", "a dynamic flag needs an instance challenge"),
                );
            }
        }
    }
    if (flag.hash.is_some() || flag.sealed.is_some()) && file.id.is_none() {
        errors.push(positions.error(
            "/flag",
            "`hash` and `sealed` belong to one challenge id: the file needs its `id`",
        ));
    }
}

fn text(value: &str) -> Yaml<'static> {
    Yaml::Value(Scalar::String(value.to_owned().into()))
}

/// JSON as a YAML node.
fn node(value: &Value) -> Yaml<'static> {
    match value {
        Value::Null => Yaml::Value(Scalar::Null),
        Value::Bool(b) => Yaml::Value(Scalar::Boolean(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Yaml::Value(Scalar::Integer(i)),
            None => text(&n.to_string()),
        },
        Value::String(s) => text(s),
        Value::Array(items) => Yaml::Sequence(items.iter().map(node).collect()),
        Value::Object(fields) => {
            let mut mapping = Mapping::new();
            for (key, value) in fields {
                mapping.insert(text(key), node(value));
            }
            Yaml::Mapping(mapping)
        }
    }
}

/// The order of a file's keys, as an author reads them.
const KEY_ORDER: [&str; 18] = [
    "id",
    "slug",
    "kind",
    "category",
    "difficulty",
    "author",
    "tags",
    "title",
    "description",
    "translations",
    "scoring",
    "points",
    "min_points",
    "decay",
    "flag",
    "template",
    "hints",
    "attachments",
];

/// A challenge file as YAML.
pub(crate) fn emit(file: &ChallengeFile) -> anyhow::Result<String> {
    let Value::Object(fields) = serde_json::to_value(file)? else {
        anyhow::bail!("a challenge file is a mapping");
    };
    let mut mapping = Mapping::new();
    for key in KEY_ORDER {
        if let Some(value) = fields.get(key) {
            mapping.insert(text(key), node(value));
        }
    }
    let mut out = String::new();
    let mut emitter = YamlEmitter::new(&mut out);
    emitter.multiline(true);
    emitter
        .dump(&Yaml::Mapping(mapping))
        .map_err(|error| anyhow::anyhow!("YAML: {error}"))?;
    out.push('\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
slug: web-login
kind: static
category: web
difficulty: easy
author: "[ISM]"
tags: [sqli, "auth: basics"]
title: "[MATN]"
description:
  - kind: p
    content:
      - "[MATN] "
      - { text: "havola", href: "https://kubesec.uz", bold: true }
  - kind: ul
    items:
      - ["bir"]
      - [{ text: "ikki", code: true }]
translations:
  ru:
    title: "[MATN ru]"
scoring: dynamic
points: 500
min_points: 100
decay: 10
flag: { kind: static, value: "KUBESEC{x}", case_sensitive: false }
hints:
  - { cost: 50, unlock_after_minutes: 30, body: "[MASLAHAT]", body_en: "[HINT]" }
"#;

    #[test]
    fn the_schema_is_json() {
        assert_eq!(schema()["title"], "KubeSec CTF challenge");
        assert!(VALIDATOR.is_valid(&serde_json::json!({
            "slug": "a", "kind": "static", "category": "misc", "difficulty": "easy",
            "title": "t", "scoring": "static", "points": 1
        })));
    }

    #[test]
    fn a_file_is_read_and_written_back_the_same() {
        let parsed = parse(SAMPLE).unwrap();
        assert_eq!(parsed.file.slug, "web-login");
        assert_eq!(parsed.file.tags, ["sqli", "auth: basics"]);
        assert_eq!(parsed.file.hints[0].unlock_after_minutes, Some(30));
        assert_eq!(parsed.file.translations["ru"].title, "[MATN ru]");
        let yaml = emit(&parsed.file).unwrap();
        assert!(yaml.find("slug:").unwrap() < yaml.find("title:").unwrap());
        let again = parse(&yaml).unwrap_or_else(|errors| panic!("{errors:#?}\n{yaml}"));
        assert_eq!(again.file, parsed.file);
    }

    #[test]
    fn texts_that_look_like_other_types_survive_the_round_trip() {
        let mut file = parse(SAMPLE).unwrap().file;
        file.title = "true".to_owned();
        file.author = "123".to_owned();
        file.tags = vec![
            "null".to_owned(),
            "- x".to_owned(),
            "a: b".to_owned(),
            "~".to_owned(),
        ];
        file.hints[0].body = "line one\nline two: # not a comment\n  indented".to_owned();
        let yaml = emit(&file).unwrap();
        let again = parse(&yaml).unwrap_or_else(|errors| panic!("{errors:#?}\n{yaml}"));
        assert_eq!(again.file, file, "{yaml}");
    }

    fn messages(source: &str) -> Vec<String> {
        parse(source)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| format!("{}:{}", e.path.unwrap_or_default(), e.message))
            .collect()
    }

    #[test]
    fn errors_name_their_node_and_line() {
        let errors = parse(&SAMPLE.replace("category: web", "category: cooking")).unwrap_err();
        assert_eq!(errors[0].path.as_deref(), Some("/category"));
        assert_eq!(errors[0].line, Some(4));
        let has = |source: &str, needle: &str| {
            let found = messages(source);
            assert!(
                found.iter().any(|m| m.contains(needle)),
                "{needle}: {found:#?}"
            );
        };
        has(
            &SAMPLE.replace("slug: web-login", "slug: Web Login"),
            "/slug",
        );
        has(&format!("{SAMPLE}extra: 1\n"), "extra");
        has(
            &SAMPLE.replace("https://kubesec.uz", "javascript:alert(1)"),
            "/description/0/content/1/href",
        );
        has(
            &SAMPLE.replace("kind: ul", "kind: iframe"),
            "/description/1",
        );
        has(
            &SAMPLE.replace("min_points: 100", "min_points: 900"),
            "/min_points",
        );
        has(
            &SAMPLE.replace("kind: static\ncategory", "kind: instance\ncategory"),
            "needs `template`",
        );
        has(
            &SAMPLE.replace("value: \"KUBESEC{x}\"", "value: x, hash: y"),
            "/flag",
        );
        has(
            &SAMPLE.replace("kind: static, value: \"KUBESEC{x}\"", "kind: dynamic"),
            "needs an instance challenge",
        );
        has(
            &SAMPLE.replace(
                "kind: static, value: \"KUBESEC{x}\"",
                "kind: regex, value: \"(\"",
            ),
            "invalid pattern",
        );
        let hash = "a".repeat(64);
        has(
            &SAMPLE.replace("value: \"KUBESEC{x}\"", &format!("hash: {hash}")),
            "needs its `id`",
        );
        has("slug: [", "YAML");
        has(&format!("{SAMPLE}---\nslug: b\n"), "one YAML document");
    }
}
