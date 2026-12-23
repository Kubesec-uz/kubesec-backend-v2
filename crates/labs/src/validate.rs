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
use crate::check::{self, AnswerMatch, CheckSpec, MACHINE, OUTSIDE, ProbeAction};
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

/// One YAML document as JSON, read by the same rules as a template (YAML 1.2, no duplicate keys):
/// for other YAML files of `labs/`, such as the catalogue's end-to-end test specs.
pub fn yaml(source: &str) -> Result<Value, Vec<TemplateError>> {
    parse(source).map(|(json, _)| json)
}

/// One YAML document as JSON with the position of every node, read by the same rules as a
/// template: for other YAML formats validated against a schema (the ctf module's challenges).
pub fn yaml_with_positions(source: &str) -> Result<(Value, Positions), Vec<TemplateError>> {
    parse(source)
}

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
    outside(template, positions, errors);
    resources(template, positions, errors);
    catalogue(template, positions, errors);
    manifests(template, positions, errors)
}

/// The catalogue block's rules a schema cannot state (D-181): a lab is not its own prerequisite,
/// and a playground has no place in the catalogue. Each lab chooses its environment kind, whatever
/// its track (D-186). Whether the prerequisites exist is a property of `labs/` as a whole
/// (`tests/catalogue.rs`).
fn catalogue(template: &LabTemplate, positions: &Positions, errors: &mut Vec<TemplateError>) {
    let Some(catalogue) = &template.catalogue else {
        return;
    };
    if let Some(i) = catalogue
        .prerequisites
        .iter()
        .position(|id| *id == template.id)
    {
        errors.push(positions.error(
            &format!("/catalogue/prerequisites/{i}"),
            "a lab is not its own prerequisite",
        ));
    }
    if template.playground {
        errors.push(positions.error(
            "/catalogue",
            "a playground is not a catalogue lab: remove `catalogue` or `playground`",
        ));
    }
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
            CheckSpec::ProbeScript { expect, .. } => {
                if let Some(pattern) = &expect.stdout_matches {
                    found.push((at("expect/stdout_matches"), pattern.clone()));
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

/// The learner's home, where a `k8s` lab's `write_file` may write (D-177).
const LEARNER_HOME: &str = "/home/student/";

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
        // A `k8s` lab's files go into the learner's shell container, which runs as the learner
        // without root and can write only its home (D-177).
        if let (EnvironmentKind::K8s, SetupStep::WriteFile { path, owner, .. }) = (kind, step) {
            if !path.starts_with(LEARNER_HOME) {
                errors.push(positions.error(
                    &format!("/setup/{i}/write_file/path"),
                    format!("in a `k8s` lab, files go under {LEARNER_HOME} (the learner's shell can write nowhere else)"),
                ));
            }
            if owner.is_some() {
                errors.push(positions.error(
                    &format!("/setup/{i}/write_file/owner"),
                    "`owner` is for `linux` labs only: in a `k8s` lab the file is the learner's".to_owned(),
                ));
            }
        }
    }
    for (i, check) in template.checks.iter().enumerate() {
        let only = match &check.spec {
            CheckSpec::K8sResource { .. }
            | CheckSpec::Policy { .. }
            | CheckSpec::ProbeScript { .. } => Some(EnvironmentKind::K8s),
            CheckSpec::BehaviourProbe {
                action: ProbeAction::Create | ProbeAction::Access,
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
        // A `k8s` lab's script is the learner's, in their shell's home; the sandbox writes it at
        // the same path (D-187).
        if let (EnvironmentKind::K8s, CheckSpec::ScriptTest { path, .. }) = (kind, &check.spec)
            && !path.starts_with(LEARNER_HOME)
        {
            errors.push(positions.error(
                &format!("/checks/{i}/path"),
                format!("in a `k8s` lab, the learner's script is under {LEARNER_HOME}"),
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
        if let CheckSpec::BehaviourProbe {
            action: ProbeAction::Access,
            target: Some(target),
            ..
        } = &check.spec
            && target.split_whitespace().count() != 2
        {
            errors.push(positions.error(
                &format!("/checks/{i}/target"),
                "an access probe's target is a verb and a resource, as `kubectl auth can-i` takes \
                 them (`list pods`, `get secrets/db-password`)",
            ));
        }
        let from = match &check.spec {
            CheckSpec::BehaviourProbe { from, .. }
            | CheckSpec::Http { from, .. }
            | CheckSpec::Tcp { from, .. }
            | CheckSpec::Dns { from, .. } => from.as_ref(),
            _ => None,
        };
        let Some(from) = from else { continue };
        let at = format!("/checks/{i}/from");
        match kind {
            EnvironmentKind::K8s if from == OUTSIDE => errors.push(positions.error(
                &at,
                "`from: outside` is for `linux` labs; a `k8s` check starts in a probe pod \
                 (`namespace/pod`)",
            )),
            EnvironmentKind::K8s
                if from.split_once('/').is_none_or(|(ns, pod)| {
                    ns.is_empty() || pod.is_empty() || pod.contains('/')
                }) =>
            {
                errors.push(positions.error(&at, "`from` is `namespace/pod`"));
            }
            EnvironmentKind::Linux if from != OUTSIDE || !check.spec.is_outside() => {
                errors.push(positions.error(
                    &at,
                    "in a `linux` lab, `from` is `outside`, on `http` and `tcp` checks only \
                     (without it the check runs in the machine)",
                ));
            }
            _ => {}
        }
    }
}

/// Outside checks name the machine, by a port written as a number (D-168).
fn outside(template: &LabTemplate, positions: &Positions, errors: &mut Vec<TemplateError>) {
    for (i, check) in template.checks.iter().enumerate() {
        if !check.spec.is_outside() {
            continue;
        }
        match &check.spec {
            CheckSpec::Http { url, .. } => {
                if let Err(message) = check::outside_url(url) {
                    errors.push(positions.error(&format!("/checks/{i}/url"), message));
                }
            }
            CheckSpec::Tcp { host, .. } if host != MACHINE => errors.push(positions.error(
                &format!("/checks/{i}/host"),
                format!("an outside check names the machine as `{MACHINE}`, not `{host}`"),
            )),
            _ => {}
        }
    }
    linux_points(template, positions, errors);
}

/// A `linux` learner is root in their machine and can make every check that runs there pass
/// (D-166). So a `linux` lab reaches `pass_points` with checks that hold against root
/// ([`CheckSpec::holds_against_root`]), and the rest cannot make up for one of those that failed
/// (D-168).
fn linux_points(template: &LabTemplate, positions: &Positions, errors: &mut Vec<TemplateError>) {
    let pass = template.pass_points;
    if template.kind != EnvironmentKind::Linux || pass == 0 {
        return;
    }
    let (sound, inside): (Vec<_>, Vec<_>) = template
        .checks
        .iter()
        .partition(|check| check.spec.holds_against_root(&template.seed));
    let sound_points: u32 = sound.iter().map(|check| check.points).sum();
    if sound_points < pass {
        errors.push(positions.error(
            "/pass_points",
            format!(
                "a `linux` lab reaches pass_points ({pass}) with checks the learner's root cannot \
                 fake, and these give {sound_points}: `answer` checks whose `expect` uses a seed \
                 drawn per session, and `http` or `tcp` checks `from: outside`. Checks that run in \
                 the machine (service, file, …) only support them"
            ),
        ));
        return;
    }
    let inside_points: u32 = inside.iter().map(|check| check.points).sum();
    // `pass` is at most `sound_points` here: at most 50 checks of 1 000 points (the schema).
    let best = best_below(sound.iter().map(|check| check.points), pass);
    if best.saturating_add(inside_points) >= pass {
        errors.push(positions.error(
            "/pass_points",
            format!(
                "checks that run in the machine give {inside_points} points, and the learner's \
                 root can make them pass: with them, outside checks worth only {best} would reach \
                 pass_points ({pass}). Keep the checks in the machine under {} points in all, or \
                 raise pass_points",
                pass - best
            ),
        ));
    }
}

/// The largest sum of some of `points` that is below `limit` (0 when none is).
fn best_below(points: impl Iterator<Item = u32>, limit: u32) -> u32 {
    let limit = limit as usize;
    let mut reachable = vec![false; limit];
    if let Some(zero) = reachable.first_mut() {
        *zero = true;
    }
    for value in points {
        let value = value as usize;
        if value == 0 || value >= limit {
            continue;
        }
        for sum in (value..limit).rev() {
            if reachable[sum - value] {
                reachable[sum] = true;
            }
        }
    }
    reachable
        .iter()
        .rposition(|&yes| yes)
        .map_or(0, |sum| u32::try_from(sum).unwrap_or(0))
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

    /// A valid `k8s` lab with one answer check, and `extra` before `tasks`.
    fn k8s_lab(extra: &str) -> String {
        format!(
            "id: k-lab\nversion: 1\ntitle: K\nkind: k8s\n\
             resources: {{ cpu: \"1\", memory: 1Gi, ttl_minutes: 30 }}\n{extra}\
             tasks:\n  - {{ id: t1, text: x, checks: [a] }}\n\
             checks:\n  - {{ id: a, type: answer, prompt: P, expect: x, points: 10 }}\n\
             pass_points: 10\n"
        )
    }

    #[test]
    fn the_catalogue_block_is_checked() {
        let ready = "catalogue:\n  track: k8s-basics\n  difficulty: easy\n  estimated_minutes: 10\n  \
                     tags: [pods]\n  prerequisites: [other-lab]\n  status: ready\n";
        let valid = validate(&k8s_lab(ready)).unwrap();
        let catalogue = valid.template.catalogue.unwrap();
        assert_eq!(catalogue.track, crate::template::Track::K8sBasics);
        assert_eq!(catalogue.prerequisites, ["other-lab"]);

        let messages = |source: &str| -> Vec<String> {
            errors(source).into_iter().map(|e| e.message).collect()
        };
        // A draft says why; a ready lab has no reason.
        let draft = ready.replace("status: ready", "status: draft");
        assert!(!messages(&k8s_lab(&draft)).is_empty());
        assert!(validate(&k8s_lab(&format!("{draft}  draft_reason: not tested\n"))).is_ok());
        assert!(!messages(&k8s_lab(&format!("{ready}  draft_reason: x\n"))).is_empty());
        // A lab chooses its kind, whatever its track (D-186).
        assert!(validate(&k8s_lab(&ready.replace("k8s-basics", "linux-basics"))).is_ok());
        // Not its own prerequisite.
        let found = messages(&k8s_lab(&ready.replace("other-lab", "k-lab")));
        assert!(
            found.iter().any(|m| m.contains("its own prerequisite")),
            "{found:?}"
        );
        // Unknown tracks and fields are refused by the schema.
        assert!(!messages(&k8s_lab(&ready.replace("k8s-basics", "cooking"))).is_empty());
        assert!(!messages(&k8s_lab(&format!("{ready}  colour: red\n"))).is_empty());
    }

    #[test]
    fn scripts_in_a_k8s_lab_run_in_its_sandbox_pod() {
        let check = |spec: &str| {
            k8s_lab("").replace(
                "  - { id: a, type: answer, prompt: P, expect: x, points: 10 }",
                &format!("  - {{ id: a, points: 10, {spec} }}"),
            )
        };
        let probe = "type: probe_script, script: \"git clone -q git://git.git/{repo}.git r\", \
                     expect: { stdout_matches: \"^ok\" }";
        assert!(validate(&check(probe)).is_err(), "{{repo}} is not a seed");
        let seeded = check(probe).replace("tasks:", "seed: { repo: \"app-{hex:4}\" }\ntasks:");
        assert!(validate(&seeded).is_ok());
        let linux = seeded.replace("kind: k8s", "kind: linux");
        let found = errors(&linux);
        assert!(
            found
                .iter()
                .any(|e| e.message.contains("for `k8s` labs only")),
            "{found:?}"
        );
        assert!(
            validate(&check(
                "type: probe_script, script: x, expect: { stdout_matches: \"(\" }"
            ))
            .is_err(),
            "a bad regex"
        );
        let script = |path: &str| {
            check(&format!(
                "type: script_test, path: {path}, cases: [{{ args: [\"1\"], expect: {{ stdout: \"1\" }} }}]"
            ))
        };
        assert!(validate(&script("/home/student/sum.sh")).is_ok());
        let found = errors(&script("/usr/local/bin/sum.sh"));
        assert!(
            found
                .iter()
                .any(|e| e.path.as_deref() == Some("/checks/0/path")),
            "{found:?}"
        );
    }

    #[test]
    fn an_access_probe_names_a_subject_and_a_verb_and_resource() {
        let probe = |fields: &str| {
            k8s_lab("").replace(
                "  - { id: a, type: answer, prompt: P, expect: x, points: 10 }",
                &format!("  - {{ id: a, type: behaviour_probe, action: access, expect: denied, points: 10, {fields} }}"),
            )
        };
        assert!(
            validate(&probe(
                "target: list secrets, subject: \"system:serviceaccount:app:reader\", namespace: app"
            ))
            .is_ok()
        );
        assert!(
            validate(&probe("target: list secrets")).is_err(),
            "no subject"
        );
        let found = errors(&probe("target: secrets, subject: alice"));
        assert!(
            found
                .iter()
                .any(|e| e.message.contains("a verb and a resource")),
            "{found:?}"
        );
        let linux =
            probe("target: list secrets, subject: alice").replace("kind: k8s", "kind: linux");
        assert!(validate(&linux).is_err(), "k8s only");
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
    fn k8s_files_are_the_learners_and_in_their_home() {
        let source = format!(
            "{}setup:\n  - write_file: {{ path: /etc/motd, content: x }}\n  - write_file: {{ path: /home/student/a.yaml, content: x, owner: root }}\n  - write_file: {{ path: /home/student/b.yaml, content: x, mode: \"0600\" }}\n\
             tasks: [{{ id: t, text: x, checks: [a] }}]\nchecks: [{{ id: a, type: answer, prompt: P, expect: x, points: 1 }}]\npass_points: 1\n",
            BASE.replace("kind: linux", "kind: k8s")
        );
        let found = errors(&source);
        let paths: Vec<_> = found.iter().filter_map(|e| e.path.clone()).collect();
        assert_eq!(
            paths,
            ["/setup/0/write_file/path", "/setup/1/write_file/owner"],
            "{found:#?}"
        );
        // The same steps are fine in a `linux` lab (whose other rules this sample breaks).
        let linux = errors(&source.replace("kind: k8s", "kind: linux"));
        assert!(
            linux
                .iter()
                .all(|e| !e.path.clone().unwrap_or_default().starts_with("/setup")),
            "{linux:#?}"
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
            "{}seed: {{ x: \"{{rand:4}}\" }}\ntasks: [{{ id: t, text: x, checks: [a] }}]\nchecks: [{{ id: a, type: answer, prompt: P, expect: \"{{x}}\", points: 1 }}]\npass_points: 1\n",
            BASE.replace("cpu: \"1\"", "cpu: \"16\"")
                .replace("1Gi", "64Gi")
        );
        let found = errors(&source);
        assert_eq!(found.len(), 2, "{found:#?}");
    }

    /// A `linux` template with `checks` (YAML flow lines) and `pass_points`, each check in a task.
    fn linux(seed: &str, checks: &[&str], pass: u32) -> String {
        let ids: Vec<String> = checks
            .iter()
            .map(|check| {
                let id = check.split("id: ").nth(1).unwrap_or("");
                id[..id.find(',').unwrap_or(id.len())].to_owned()
            })
            .collect();
        format!(
            "{BASE}seed: {{ {seed} }}\ntasks: [{{ id: t, text: x, checks: [{}] }}]\nchecks:\n{}\npass_points: {pass}\n",
            ids.join(", "),
            checks
                .iter()
                .map(|check| format!("  - {{ {check} }}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    }

    const ANSWER: &str = "id: a, type: answer, prompt: P, expect: \"{code}\", points: 40";
    const OUTSIDE_HTTP: &str = "id: h, type: http, from: outside, url: \"http://machine:8080/health\", \
                                expect: { status: 200 }, points: 50";
    const SERVICE: &str = "id: s, type: service, unit: u, expect: { active: true }, points: 10";

    fn messages(source: &str) -> Vec<String> {
        match validate(source) {
            Ok(_) => Vec::new(),
            Err(found) => found
                .into_iter()
                .map(|e| format!("{} {}", e.path.unwrap_or_default(), e.message))
                .collect(),
        }
    }

    #[test]
    fn a_linux_lab_passes_on_checks_root_cannot_fake() {
        let seed = "code: \"{rand:5}\"";
        assert_eq!(
            messages(&linux(seed, &[ANSWER, OUTSIDE_HTTP, SERVICE], 90)),
            Vec::<String>::new()
        );
        let valid = validate(&linux(seed, &[ANSWER, OUTSIDE_HTTP, SERVICE], 90)).unwrap();
        assert_eq!(valid.template.outside_ports(), [8080]);

        // The service check is needed to pass: root could fake it.
        let found = messages(&linux(seed, &[ANSWER, OUTSIDE_HTTP, SERVICE], 100));
        assert!(
            found.len() == 1 && found[0].contains("these give 90"),
            "{found:#?}"
        );
        // The same seed without a generator is shareable: the answer does not count.
        let found = messages(&linux(
            "code: \"ERR-1\"",
            &[ANSWER, OUTSIDE_HTTP, SERVICE],
            90,
        ));
        assert!(found[0].contains("these give 50"), "{found:#?}");
        // At 70, the outside http check (50) and a faked service check (30) would pass without
        // the answer.
        let heavy = SERVICE.replace("points: 10", "points: 30");
        let found = messages(&linux(seed, &[ANSWER, OUTSIDE_HTTP, &heavy], 70));
        assert!(
            found.len() == 1
                && found[0].contains("give 30 points")
                && found[0].contains("outside checks worth only 50")
                && found[0].contains("under 20 points"),
            "{found:#?}"
        );
        // A check of the machine from inside it counts as in the machine.
        let inside = "id: h, type: http, url: \"http://localhost:8080/health\", \
                      expect: { status: 200 }, points: 50";
        let found = messages(&linux(seed, &[ANSWER, inside, SERVICE], 90));
        assert!(found[0].contains("these give 40"), "{found:#?}");
    }

    #[test]
    fn outside_checks_name_the_machine_by_a_literal_port() {
        let seed = "code: \"{rand:5}\", port: \"{int:8000-8999}\"";
        let has = |checks: &[&str], needle: &str| {
            let found = messages(&linux(seed, checks, 40));
            assert!(
                found.iter().any(|m| m.contains(needle)),
                "{needle} not in {found:#?}"
            );
        };
        has(
            &[
                ANSWER,
                &OUTSIDE_HTTP.replace("machine:8080", "localhost:8080"),
            ],
            "/checks/1/url an outside URL names the machine as `machine`, not `localhost:8080`",
        );
        has(
            &[ANSWER, &OUTSIDE_HTTP.replace("8080", "{port}")],
            "the port `{port}` is not a number",
        );
        has(
            &[ANSWER, &OUTSIDE_HTTP.replace("http://", "https://")],
            "plain HTTP",
        );
        has(
            &[
                ANSWER,
                "id: t, type: tcp, from: outside, host: localhost, port: 22, expect: { open: true }, points: 1",
            ],
            "/checks/1/host an outside check names the machine",
        );
        // The schema allows `outside` on http and tcp only.
        has(
            &[
                ANSWER,
                "id: d, type: dns, from: outside, name: x, expect: { resolves: true }, points: 1",
            ],
            "/checks/1/from ",
        );
        has(
            &[
                ANSWER,
                &OUTSIDE_HTTP.replace("from: outside", "from: team-a/test"),
            ],
            "`from` is `outside`",
        );
        let k8s = linux(seed, &[ANSWER, OUTSIDE_HTTP], 40).replace("kind: linux", "kind: k8s");
        let found = messages(&k8s);
        assert!(
            found
                .iter()
                .any(|m| m.contains("`from: outside` is for `linux` labs")),
            "{found:#?}"
        );
    }

    #[test]
    fn the_best_sum_below_a_limit() {
        assert_eq!(best_below([40, 50].into_iter(), 90), 50);
        assert_eq!(best_below([40, 50].into_iter(), 91), 90);
        assert_eq!(best_below([25, 25, 25, 25].into_iter(), 75), 50);
        assert_eq!(best_below([100].into_iter(), 90), 0);
        assert_eq!(best_below([0, 3].into_iter(), 1), 0);
        assert_eq!(best_below(std::iter::empty(), 0), 0);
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
