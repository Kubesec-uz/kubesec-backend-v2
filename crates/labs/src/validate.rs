//! The template validator (step 13, W2, D-140, D-141): YAML parsed with positions, checked against
//! `api/lab-template.schema.json` (embedded), read into [`LabTemplate`], then the rules of
//! `docs/step13-contract.md` ("Templates") that a schema cannot state. Every error carries the line
//! and column of the YAML node it is about.
//!
//! YAML is read as YAML 1.2 (saphyr): `yes` and `on` are strings, duplicate keys are errors, and
//! aliases expand within saphyr's budget of 100 000 nodes (its guard against "billion laughs").

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use saphyr::{LoadableYamlNode as _, MarkedYaml, Scalar, YamlData};
use serde_json::Value;

use crate::app::{TemplateError, TemplateValidation};
use crate::check::{AnswerMatch, CheckSpec, ProbeAction};
use crate::seed::{self, BUILTIN_NAMES, Builtins};
use crate::template::{EnvironmentKind, LabTemplate, SetupStep};

/// The template format (JSON Schema draft-07), as served to the admin editor.
pub const SCHEMA_JSON: &str = include_str!("../../../api/lab-template.schema.json");

/// Longest template source, in characters (as `labs.templates.source`).
pub const MAX_SOURCE_CHARS: usize = 200_000;

/// Most CPU one session may ask for, in millicores, until pools state their own (D-142).
pub const MAX_CPU_MILLIS: u64 = 4_000;
/// Most memory one session may ask for, in MiB (D-142).
pub const MAX_MEMORY_MIB: u64 = 8_192;
/// Least memory a session may ask for, in MiB: a machine with systemd needs about this (D-142).
pub const MIN_MEMORY_MIB: u64 = 128;

/// Largest compiled regular expression, in bytes (the `regex` crate's own guard).
const REGEX_SIZE_LIMIT: usize = 1 << 20;

#[expect(
    clippy::expect_used,
    reason = "the schema is embedded at build time; tests::the_schema_is_served_as_json reads it"
)]
static SCHEMA: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(SCHEMA_JSON).expect("the embedded schema is JSON"));

#[expect(
    clippy::expect_used,
    reason = "the schema is embedded at build time; every validation test compiles it"
)]
static VALIDATOR: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    jsonschema::draft7::new(&SCHEMA).expect("the embedded schema is a valid draft-07 schema")
});

/// The template format as JSON.
pub fn schema() -> &'static Value {
    &SCHEMA
}

/// Where each node of the YAML starts, by JSON Pointer: 1-based line and column.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Positions(HashMap<String, (u32, u32)>);

impl Positions {
    /// The position of the node at `pointer`, or of its nearest parent that has one.
    pub fn at(&self, pointer: &str) -> (Option<u32>, Option<u32>) {
        let mut pointer = pointer;
        loop {
            if let Some(&(line, column)) = self.0.get(pointer) {
                return (Some(line), Some(column));
            }
            match pointer.rfind('/') {
                Some(cut) => pointer = &pointer[..cut],
                None => return (None, None),
            }
        }
    }

    /// An error about the node at `pointer`.
    pub fn error(&self, pointer: &str, message: impl Into<String>) -> TemplateError {
        let (line, column) = self.at(pointer);
        TemplateError {
            line,
            column,
            path: Some(pointer.to_owned()),
            message: message.into(),
        }
    }
}

/// A template that passed every rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Validated {
    /// The template.
    pub template: LabTemplate,
    /// The template as JSON (`labs.templates.spec`).
    pub spec: Value,
    /// Manifest objects in `setup` (the editor's "2 ta obyekt").
    pub objects: u32,
    /// Where its nodes are, for errors found later (the version on save).
    pub positions: Positions,
}

/// Validates a template's YAML.
pub fn validate(source: &str) -> Result<Validated, Vec<TemplateError>> {
    if source.chars().count() > MAX_SOURCE_CHARS {
        return Err(vec![TemplateError {
            line: None,
            column: None,
            path: None,
            message: format!("the template is longer than {MAX_SOURCE_CHARS} characters"),
        }]);
    }
    let (json, positions) = parse(source)?;
    let mut errors: Vec<TemplateError> = VALIDATOR
        .iter_errors(&json)
        .map(|error| {
            let pointer = error.instance_path().as_str().to_owned();
            positions.error(&pointer, short(&error.to_string()))
        })
        .collect();
    if !errors.is_empty() {
        sort(&mut errors);
        return Err(errors);
    }
    let template: LabTemplate = serde_json::from_value(json.clone()).map_err(|error| {
        vec![TemplateError {
            line: None,
            column: None,
            path: None,
            message: short(&error.to_string()),
        }]
    })?;
    let objects = rules(&template, &json, &positions, &mut errors);
    if !errors.is_empty() {
        sort(&mut errors);
        return Err(errors);
    }
    Ok(Validated {
        template,
        spec: json,
        objects,
        positions,
    })
}

/// [`validate`] as the API's answer.
pub fn validation(source: &str) -> TemplateValidation {
    match validate(source) {
        Ok(valid) => TemplateValidation {
            valid: true,
            errors: Vec::new(),
            objects: Some(valid.objects),
        },
        Err(errors) => TemplateValidation {
            valid: false,
            errors,
            objects: None,
        },
    }
}

fn sort(errors: &mut [TemplateError]) {
    errors.sort_by_key(|e| (e.line.unwrap_or(0), e.column.unwrap_or(0)));
}

/// At most 300 characters of a message (schema messages quote the offending value).
fn short(message: &str) -> String {
    match message.char_indices().nth(300) {
        Some((cut, _)) => format!("{}…", &message[..cut]),
        None => message.to_owned(),
    }
}

// --- YAML -----------------------------------------------------------------------------------------

/// The YAML as JSON, with the position of every node.
fn parse(source: &str) -> Result<(Value, Positions), Vec<TemplateError>> {
    let documents = MarkedYaml::load_from_str(source).map_err(|error| {
        let marker = error.marker();
        vec![TemplateError {
            line: u32::try_from(marker.line()).ok(),
            column: u32::try_from(marker.col() + 1).ok(),
            path: None,
            message: format!("YAML: {}", error.info()),
        }]
    })?;
    let mut documents = documents.into_iter();
    let Some(document) = documents.next() else {
        return Err(vec![TemplateError {
            line: Some(1),
            column: Some(1),
            path: None,
            message: "the template is empty".to_owned(),
        }]);
    };
    if let Some(extra) = documents.next() {
        return Err(vec![located(
            &extra,
            "",
            "a template is one YAML document (remove the second `---`)",
        )]);
    }
    let mut positions = Positions::default();
    let json = to_json(&document, String::new(), &mut positions)?;
    Ok((json, positions))
}

fn located(node: &MarkedYaml<'_>, pointer: &str, message: &str) -> TemplateError {
    TemplateError {
        line: u32::try_from(node.span.start.line()).ok(),
        column: u32::try_from(node.span.start.col() + 1).ok(),
        path: Some(pointer.to_owned()),
        message: message.to_owned(),
    }
}

/// JSON Pointer escaping of one segment (RFC 6901).
fn segment(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn to_json(
    node: &MarkedYaml<'_>,
    pointer: String,
    positions: &mut Positions,
) -> Result<Value, Vec<TemplateError>> {
    let line = u32::try_from(node.span.start.line()).unwrap_or(u32::MAX);
    let column = u32::try_from(node.span.start.col() + 1).unwrap_or(u32::MAX);
    positions.0.insert(pointer.clone(), (line, column));
    Ok(match &node.data {
        YamlData::Value(scalar) => scalar_json(scalar)
            .ok_or_else(|| vec![located(node, &pointer, "a number that JSON cannot hold")])?,
        YamlData::Representation(text, _, _) => Value::String(text.to_string()),
        YamlData::Sequence(items) => Value::Array(
            items
                .iter()
                .enumerate()
                .map(|(i, item)| to_json(item, format!("{pointer}/{i}"), positions))
                .collect::<Result<_, _>>()?,
        ),
        YamlData::Mapping(entries) => {
            let mut object = serde_json::Map::new();
            for (key, value) in entries {
                let name = match &key.data {
                    YamlData::Value(Scalar::String(text)) => text.to_string(),
                    YamlData::Value(scalar) => match scalar_json(scalar) {
                        Some(Value::String(text)) => text,
                        Some(other) => other.to_string(),
                        None => return Err(vec![located(key, &pointer, "an unusable key")]),
                    },
                    YamlData::Representation(text, _, _) => text.to_string(),
                    _ => return Err(vec![located(key, &pointer, "keys must be plain text")]),
                };
                let child = format!("{pointer}/{}", segment(&name));
                let converted = to_json(value, child, positions)?;
                object.insert(name, converted);
            }
            Value::Object(object)
        }
        YamlData::Tagged(_, inner) => to_json(inner, pointer, positions)?,
        YamlData::Alias(_) => {
            return Err(vec![located(
                node,
                &pointer,
                "anchors and aliases are not supported in templates",
            )]);
        }
        YamlData::BadValue => {
            return Err(vec![located(node, &pointer, "a value YAML cannot read")]);
        }
    })
}

fn scalar_json(scalar: &Scalar<'_>) -> Option<Value> {
    Some(match scalar {
        Scalar::Null => Value::Null,
        Scalar::Boolean(b) => Value::Bool(*b),
        Scalar::Integer(i) => Value::from(*i),
        Scalar::FloatingPoint(f) => Value::Number(serde_json::Number::from_f64(f.into_inner())?),
        Scalar::String(text) => Value::String(text.to_string()),
    })
}

// --- rules ----------------------------------------------------------------------------------------

/// The contract's rules; returns the number of manifest objects in `setup`.
fn rules(
    template: &LabTemplate,
    json: &Value,
    positions: &Positions,
    errors: &mut Vec<TemplateError>,
) -> u32 {
    ids(template, positions, errors);
    let total = template.max_points();
    if template.pass_points > total {
        errors.push(positions.error(
            "/pass_points",
            format!(
                "pass_points ({}) is more than the sum of the checks' points ({total})",
                template.pass_points
            ),
        ));
    }
    if let Err((name, error)) = seed::check(&template.seed) {
        errors.push(positions.error(&format!("/seed/{}", segment(&name)), error.to_string()));
    }
    let known: BTreeSet<&str> = template
        .seed
        .keys()
        .map(String::as_str)
        .chain(BUILTIN_NAMES)
        .collect();
    for part in ["setup", "checks"] {
        if let Some(value) = json.get(part) {
            placeholders(value, &format!("/{part}"), &known, positions, errors);
        }
    }
    regexes(template, positions, errors);
    kinds(template, positions, errors);
    resources(template, positions, errors);
    manifests(template, positions, errors)
}

fn ids(template: &LabTemplate, positions: &Positions, errors: &mut Vec<TemplateError>) {
    let mut checks = BTreeMap::new();
    for (i, check) in template.checks.iter().enumerate() {
        if checks.insert(check.id.as_str(), i).is_some() {
            errors.push(positions.error(
                &format!("/checks/{i}/id"),
                format!("check id `{}` is used twice", check.id),
            ));
        }
    }
    let mut tasks = BTreeSet::new();
    let mut used = BTreeSet::new();
    for (i, task) in template.tasks.iter().enumerate() {
        if !tasks.insert(task.id.as_str()) {
            errors.push(positions.error(
                &format!("/tasks/{i}/id"),
                format!("task id `{}` is used twice", task.id),
            ));
        }
        for (j, id) in task.checks.iter().enumerate() {
            if !checks.contains_key(id.as_str()) {
                errors.push(positions.error(
                    &format!("/tasks/{i}/checks/{j}"),
                    format!("there is no check `{id}`"),
                ));
            }
            used.insert(id.as_str());
        }
    }
    for (id, i) in &checks {
        if !used.contains(id) {
            errors.push(positions.error(
                &format!("/checks/{i}/id"),
                format!("check `{id}` is in no task"),
            ));
        }
    }
}

/// Every `{name}` in a string under `value` is a seed or a built-in.
fn placeholders(
    value: &Value,
    pointer: &str,
    known: &BTreeSet<&str>,
    positions: &Positions,
    errors: &mut Vec<TemplateError>,
) {
    match value {
        Value::String(text) => {
            for name in seed::placeholders(text) {
                if !known.contains(name) {
                    errors.push(positions.error(
                        pointer,
                        format!(
                            "{{{name}}} is not a seed of this template, nor registry or session \
                             (write {{{{{name}}}}} for the text {{{name}}})"
                        ),
                    ));
                }
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                placeholders(item, &format!("{pointer}/{i}"), known, positions, errors);
            }
        }
        Value::Object(object) => {
            for (key, item) in object {
                let child = format!("{pointer}/{}", segment(key));
                placeholders(item, &child, known, positions, errors);
            }
        }
        _ => {}
    }
}

/// Values used in place of placeholders where a filled text must be checked.
fn sample(text: &str) -> String {
    let names: BTreeMap<String, String> = seed::placeholders(text)
        .into_iter()
        .map(|name| (name.to_owned(), "x".to_owned()))
        .collect();
    let builtins = Builtins::new("registry.invalid", uuid::Uuid::nil());
    seed::fill(text, &names, &builtins).unwrap_or_else(|_| text.to_owned())
}

/// Compiles a regular expression as the checker will.
pub fn compile(pattern: &str) -> Result<regex::Regex, regex::Error> {
    regex::RegexBuilder::new(pattern)
        .size_limit(REGEX_SIZE_LIMIT)
        .build()
}

fn regexes(template: &LabTemplate, positions: &Positions, errors: &mut Vec<TemplateError>) {
    let mut found: Vec<(String, String)> = Vec::new();
    for (i, check) in template.checks.iter().enumerate() {
        let at = |field: &str| format!("/checks/{i}/{field}");
        match &check.spec {
            CheckSpec::K8sResource { expect, .. } => {
                for (j, field) in expect.fields.iter().enumerate() {
                    if let Some(pattern) = &field.matches {
                        found.push((at(&format!("expect/fields/{j}/matches")), pattern.clone()));
                    }
                }
            }
            CheckSpec::BehaviourProbe {
                message_matches: Some(pattern),
                ..
            } => found.push((at("message_matches"), pattern.clone())),
            CheckSpec::Http { expect, .. } => {
                if let Some(pattern) = &expect.body_matches {
                    found.push((at("expect/body_matches"), pattern.clone()));
                }
            }
            CheckSpec::Dns { expect, .. } => {
                if let Some(pattern) = &expect.address_matches {
                    found.push((at("expect/address_matches"), pattern.clone()));
                }
            }
            CheckSpec::File { expect, .. } => {
                if let Some(pattern) = &expect.content_matches {
                    found.push((at("expect/content_matches"), pattern.clone()));
                }
            }
            CheckSpec::Answer {
                expect,
                compare: AnswerMatch::Regex,
                ..
            } => found.push((at("expect"), expect.clone())),
            CheckSpec::ScriptTest { cases, .. } => {
                for (j, case) in cases.iter().enumerate() {
                    if let Some(pattern) = &case.expect.stdout_matches {
                        found.push((
                            at(&format!("cases/{j}/expect/stdout_matches")),
                            pattern.clone(),
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    for (pointer, pattern) in found {
        if let Err(error) = compile(&sample(&pattern)) {
            let message = match error {
                regex::Error::Syntax(text) => format!(
                    "the regular expression does not compile (Rust regex syntax, no look-around): {}",
                    short(&text)
                ),
                other => format!("the regular expression does not compile: {other}"),
            };
            errors.push(positions.error(&pointer, message));
        }
    }
}

fn kinds(template: &LabTemplate, positions: &Positions, errors: &mut Vec<TemplateError>) {
    let kind = template.kind;
    for (i, step) in template.setup.iter().enumerate() {
        let only = match step {
            SetupStep::Apply { .. } | SetupStep::Wait { .. } => Some(EnvironmentKind::K8s),
            SetupStep::WriteLog { .. }
            | SetupStep::StartService(_)
            | SetupStep::StopService(_)
            | SetupStep::EnableService(_)
            | SetupStep::DisableService(_) => Some(EnvironmentKind::Linux),
            SetupStep::WriteFile { .. } | SetupStep::Run { .. } => None,
        };
        if let Some(only) = only.filter(|only| *only != kind) {
            errors.push(positions.error(
                &format!("/setup/{i}"),
                format!("this setup step is for `{only}` labs only, not `{kind}`"),
            ));
        }
    }
    for (i, check) in template.checks.iter().enumerate() {
        let only = match &check.spec {
            CheckSpec::K8sResource { .. } | CheckSpec::Policy { .. } => Some(EnvironmentKind::K8s),
            CheckSpec::BehaviourProbe {
                action: ProbeAction::Create,
                ..
            } => Some(EnvironmentKind::K8s),
            CheckSpec::Service { .. } => Some(EnvironmentKind::Linux),
            _ => None,
        };
        if let Some(only) = only.filter(|only| *only != kind) {
            errors.push(positions.error(
                &format!("/checks/{i}/type"),
                format!("this check is for `{only}` labs only, not `{kind}`"),
            ));
        }
        let target = match &check.spec {
            CheckSpec::BehaviourProbe {
                action: ProbeAction::Connect,
                target: Some(target),
                ..
            } => Some(target),
            _ => None,
        };
        if let Some(target) = target
            && target
                .rsplit_once(':')
                .is_none_or(|(host, port)| host.is_empty() || port.parse::<u16>().is_err())
        {
            errors.push(positions.error(
                &format!("/checks/{i}/target"),
                "a connect probe's target is `host:port`",
            ));
        }
        let from = match &check.spec {
            CheckSpec::BehaviourProbe { from, .. }
            | CheckSpec::Http { from, .. }
            | CheckSpec::Tcp { from, .. }
            | CheckSpec::Dns { from, .. } => from.as_ref(),
            _ => None,
        };
        if let Some(from) = from
            && kind == EnvironmentKind::K8s
            && from
                .split_once('/')
                .is_none_or(|(ns, pod)| ns.is_empty() || pod.is_empty() || pod.contains('/'))
        {
            errors.push(positions.error(&format!("/checks/{i}/from"), "`from` is `namespace/pod`"));
        }
    }
}

/// CPU in millicores (`"500m"`, `"1"`, `"1.5"`).
pub fn cpu_millis(text: &str) -> Option<u64> {
    if let Some(millis) = text.strip_suffix('m') {
        return millis.parse().ok();
    }
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let whole: u64 = whole.parse().ok()?;
    let fraction = format!("{fraction:0<3}");
    let fraction: u64 = fraction.get(..3)?.parse().ok()?;
    Some(whole * 1000 + fraction)
}

/// Memory in MiB (`"512Mi"`, `"1Gi"`).
pub fn memory_mib(text: &str) -> Option<u64> {
    if let Some(mib) = text.strip_suffix("Mi") {
        return mib.parse().ok();
    }
    text.strip_suffix("Gi")?
        .parse::<u64>()
        .ok()
        .map(|gib| gib * 1024)
}

fn resources(template: &LabTemplate, positions: &Positions, errors: &mut Vec<TemplateError>) {
    let resources = &template.resources;
    match cpu_millis(&resources.cpu) {
        Some(millis) if (100..=MAX_CPU_MILLIS).contains(&millis) => {}
        _ => errors.push(positions.error(
            "/resources/cpu",
            format!("cpu must be from 100m to {MAX_CPU_MILLIS}m"),
        )),
    }
    match memory_mib(&resources.memory) {
        Some(mib) if (MIN_MEMORY_MIB..=MAX_MEMORY_MIB).contains(&mib) => {}
        _ => errors.push(positions.error(
            "/resources/memory",
            format!("memory must be from {MIN_MEMORY_MIB}Mi to {MAX_MEMORY_MIB}Mi"),
        )),
    }
}

/// Counts the objects of the `apply` manifests; each must be YAML once its placeholders are
/// filled.
fn manifests(
    template: &LabTemplate,
    positions: &Positions,
    errors: &mut Vec<TemplateError>,
) -> u32 {
    let mut objects = 0u32;
    for (i, step) in template.setup.iter().enumerate() {
        let SetupStep::Apply { manifest, .. } = step else {
            continue;
        };
        match saphyr::Yaml::load_from_str(&sample(manifest)) {
            Ok(documents) => {
                let count = documents
                    .iter()
                    .filter(|document| document.is_mapping())
                    .count();
                objects = objects.saturating_add(u32::try_from(count).unwrap_or(u32::MAX));
            }
            Err(error) => errors.push(positions.error(
                &format!("/setup/{i}/apply/manifest"),
                format!(
                    "the manifest is not YAML once filled in (line {} of the manifest): {}",
                    error.marker().line(),
                    error.info()
                ),
            )),
        }
    }
    objects
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_lab(name: &str) -> &'static str {
        match name {
            "logs-find-crash" => include_str!("../../../labs/logs-find-crash.yaml"),
            "pss-fix-privileged" => include_str!("../../../labs/pss-fix-privileged.yaml"),
            "netpol-default-deny" => include_str!("../../../labs/netpol-default-deny.yaml"),
            _ => unreachable!(),
        }
    }

    #[test]
    fn the_seed_labs_are_valid() {
        for (name, objects) in [
            ("logs-find-crash", 0),
            ("pss-fix-privileged", 1),
            ("netpol-default-deny", 4),
        ] {
            let valid = validate(seed_lab(name)).unwrap_or_else(|e| panic!("{name}: {e:#?}"));
            assert_eq!(valid.template.id, name);
            assert_eq!(valid.objects, objects, "{name}");
        }
    }

    fn errors(source: &str) -> Vec<TemplateError> {
        validate(source).expect_err("invalid")
    }

    const BASE: &str = "id: x-lab\nversion: 1\ntitle: X\nkind: linux\n\
                        resources: { cpu: \"1\", memory: 1Gi, ttl_minutes: 30 }\n";

    #[test]
    fn yaml_errors_have_positions() {
        let found = errors("id: a\n  bad: [\n");
        assert_eq!(found.len(), 1);
        assert!(found[0].line.is_some() && found[0].message.starts_with("YAML"));

        let found = errors("a: 1\na: 2\n");
        assert!(found[0].message.contains("duplicated"), "{found:?}");

        let found = errors("a: 1\n---\nb: 2\n");
        assert_eq!(found[0].line, Some(3), "{found:?}");
    }

    #[test]
    fn schema_errors_point_at_the_field() {
        let source = format!(
            "{BASE}tasks:\n  - id: t1\n    text: x\n    checks: [a]\nchecks:\n  - id: a\n    type: answer\n    prompt: P\n    expect: x\n    points: 10\n    colour: red\npass_points: 10\n"
        );
        let found = errors(&source);
        assert!(
            found
                .iter()
                .any(|e| e.path.as_deref() == Some("/checks/0") && e.line == Some(11)),
            "{found:#?}"
        );

        let found = errors(&BASE.replace("kind: linux", "kind: windows"));
        assert!(
            found.iter().any(|e| e.path.as_deref() == Some("/kind")
                && e.line == Some(4)
                && e.column == Some(7)),
            "{found:#?}"
        );
    }

    #[test]
    fn the_contract_rules_are_checked() {
        let source = format!(
            "{BASE}seed:\n  code: \"{{rand:40}}\"\nsetup:\n  - apply: {{ manifest: \"kind: Pod\" }}\n  - write_log: {{ unit: a, line: \"{{nope}} {{{{nope}}}}\" }}\n\
             tasks:\n  - id: t1\n    text: x\n    checks: [a, ghost]\n  - id: t1\n    text: y\n    checks: [a]\n\
             checks:\n  - {{ id: a, type: answer, prompt: P, expect: \"(\", match: regex, points: 10 }}\n  - {{ id: a, type: service, unit: u, expect: {{ active: true }}, points: 5 }}\n  - {{ id: lonely, type: tcp, host: h, port: 1, expect: {{ open: true }}, points: 5 }}\n\
             pass_points: 50\n"
        );
        let found = errors(&source);
        let messages: Vec<String> = found
            .iter()
            .map(|e| {
                format!(
                    "{}:{} {}",
                    e.line.unwrap_or(0),
                    e.path.clone().unwrap_or_default(),
                    e.message
                )
            })
            .collect();
        let has = |needle: &str| {
            assert!(
                messages.iter().any(|m| m.contains(needle)),
                "{needle} not in {messages:#?}"
            );
        };
        has("check id `a` is used twice");
        has("task id `t1` is used twice");
        has("there is no check `ghost`");
        has("check `lonely` is in no task");
        has("pass_points (50) is more than");
        has("/seed/code");
        has("{nope} is not a seed");
        has("does not compile");
        has("for `k8s` labs only");
        assert_eq!(
            messages.iter().filter(|m| m.contains("{nope}")).count(),
            1,
            "{{{{nope}}}} is text"
        );
    }

    #[test]
    fn resources_and_quantities() {
        assert_eq!(cpu_millis("500m"), Some(500));
        assert_eq!(cpu_millis("1.5"), Some(1500));
        assert_eq!(cpu_millis("2"), Some(2000));
        assert_eq!(memory_mib("1Gi"), Some(1024));
        assert_eq!(memory_mib("512Mi"), Some(512));
        let source = format!(
            "{}tasks: [{{ id: t, text: x, checks: [a] }}]\nchecks: [{{ id: a, type: answer, prompt: P, expect: x, points: 1 }}]\npass_points: 1\n",
            BASE.replace("cpu: \"1\"", "cpu: \"16\"")
                .replace("1Gi", "64Gi")
        );
        let found = errors(&source);
        assert_eq!(found.len(), 2, "{found:#?}");
    }

    #[test]
    fn the_schema_is_served_as_json() {
        assert_eq!(
            schema()["$schema"],
            "http://json-schema.org/draft-07/schema#"
        );
        let valid = validation(seed_lab("logs-find-crash"));
        assert!(valid.valid && valid.errors.is_empty());
        assert!(!validation("id: 1").valid);
    }
}
