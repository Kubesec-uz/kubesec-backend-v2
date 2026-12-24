//! Visual lessons (step 21, D-250 to D-252): the document of a lesson that is data, and the check
//! every saved document passes.
//!
//! One document holds the scene (groups, nodes and links on a grid) and the steps that change it,
//! with the texts of all three languages. Text is text: there is no HTML field. A step's `text`
//! is the rich text of pages ([`PageNode`]); its `code` keeps line breaks and indentation.
//!
//! [`check`] reads what an editor sent as loose JSON: it cleans the texts, checks the document
//! against `api/visual-lesson.schema.json` (embedded) and then the rules a schema cannot state,
//! and answers either the typed document or every problem it found, each with the JSON pointer
//! of the value in the request body (`/data/scene/links/0/from`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use jsonschema::error::ValidationErrorKind;
use platform::error::InvalidField;
use platform::i18n::Locale;
use platform::text::Msg;
use saphyr::{LoadableYamlNode as _, Mapping, Scalar, Yaml, YamlEmitter};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::domain::is_safe_href;
use crate::pages::{PageInline, PageNode};
use crate::texts;

/// The document format (JSON Schema draft-07), as served to the admin editor.
pub const SCHEMA_JSON: &str = include_str!("../../../api/visual-lesson.schema.json");
/// Largest document, as JSON, in bytes.
pub const DATA_MAX_BYTES: usize = 256 * 1024;
/// Longest import source, in characters.
pub const SOURCE_MAX_CHARS: usize = 400_000;
/// Most pointers of missing texts listed per language.
const MISSING_MAX: usize = 50;
/// The pointer of the document in a request body.
const ROOT: &str = "/data";

#[expect(
    clippy::expect_used,
    reason = "the schema is embedded at build time; tests::the_schema_is_json reads it"
)]
static SCHEMA: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(SCHEMA_JSON).expect("the embedded schema is JSON"));

#[expect(
    clippy::expect_used,
    reason = "the schema is embedded at build time; every checking test compiles it"
)]
static VALIDATOR: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    jsonschema::draft7::new(&SCHEMA).expect("the embedded schema is a valid draft-07 schema")
});

/// The document format as JSON.
pub fn schema() -> &'static Value {
    &SCHEMA
}

/// A text in Uzbek and, when translated, in Russian and English.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Localized {
    /// Uzbek: the source.
    pub uz: String,
    /// Russian.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ru: Option<String>,
    /// English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub en: Option<String>,
}

/// Rich text (paragraphs and lists, as the `richText` block of pages) per language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LocalizedRich {
    /// Uzbek: the source.
    pub uz: Vec<PageNode>,
    /// Russian.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ru: Option<Vec<PageNode>>,
    /// English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub en: Option<Vec<PageNode>>,
}

/// Something written per language.
trait PerLanguage {
    fn has(&self, locale: Locale) -> bool;
}

impl PerLanguage for Localized {
    fn has(&self, locale: Locale) -> bool {
        match locale {
            Locale::Uz => true,
            Locale::Ru => self.ru.is_some(),
            Locale::En => self.en.is_some(),
        }
    }
}

impl PerLanguage for LocalizedRich {
    fn has(&self, locale: Locale) -> bool {
        match locale {
            Locale::Uz => true,
            Locale::Ru => self.ru.is_some(),
            Locale::En => self.en.is_some(),
        }
    }
}

impl Localized {
    /// The text in `locale`, else in Uzbek.
    pub fn pick(&self, locale: Locale) -> &str {
        let wanted = match locale {
            Locale::Uz => None,
            Locale::Ru => self.ru.as_deref(),
            Locale::En => self.en.as_deref(),
        };
        wanted.unwrap_or(&self.uz)
    }
}

impl LocalizedRich {
    /// The nodes in `locale`, else in Uzbek.
    pub fn pick(&self, locale: Locale) -> &[PageNode] {
        let wanted = match locale {
            Locale::Uz => None,
            Locale::Ru => self.ru.as_deref(),
            Locale::En => self.en.as_deref(),
        };
        wanted.unwrap_or(&self.uz)
    }
}

platform::string_enum! {
    /// What a group of the scene stands for.
    pub enum GroupKind {
        /// A namespace.
        Namespace = "namespace",
        /// A machine of the cluster.
        Node = "node",
        /// A cluster.
        Cluster = "cluster",
        /// A zone: a network, a data centre, "outside".
        Zone = "zone",
    }
}

platform::string_enum! {
    /// What a node of the scene stands for; the renderer picks the icon by it.
    pub enum NodeKind {
        /// A pod.
        Pod = "pod",
        /// A Service.
        Service = "service",
        /// A namespace drawn as one thing.
        Namespace = "namespace",
        /// A machine of the cluster.
        Node = "node",
        /// The internet.
        Internet = "internet",
        /// A person.
        User = "user",
        /// A file.
        File = "file",
        /// A process.
        Process = "process",
        /// A database.
        Database = "database",
        /// The cluster's DNS.
        Dns = "dns",
        /// An ingress.
        Ingress = "ingress",
        /// A policy.
        Policy = "policy",
        /// A Secret.
        Secret = "secret",
        /// A ConfigMap.
        Configmap = "configmap",
        /// A ServiceAccount.
        Serviceaccount = "serviceaccount",
        /// A Role.
        Role = "role",
        /// A volume.
        Volume = "volume",
    }
}

platform::string_enum! {
    /// How a link is drawn at a step.
    pub enum LinkState {
        /// Allowed.
        Ok = "ok",
        /// Blocked.
        Blocked = "blocked",
        /// Works, and should not.
        Warning = "warning",
        /// Not drawn.
        Hidden = "hidden",
    }
}

platform::string_enum! {
    /// How a node is drawn at a step.
    pub enum NodeState {
        /// As it is.
        Normal = "normal",
        /// Marked: the step is about it.
        Highlight = "highlight",
        /// Faded.
        Dim = "dim",
        /// Not drawn.
        Hidden = "hidden",
    }
}

platform::string_enum! {
    /// Language of a step's code, for highlighting.
    pub enum CodeLanguage {
        /// Bash.
        Bash = "bash",
        /// POSIX shell.
        Sh = "sh",
        /// YAML.
        Yaml = "yaml",
        /// JSON.
        Json = "json",
        /// HCL (OpenTofu).
        Hcl = "hcl",
        /// Dockerfile.
        Dockerfile = "dockerfile",
        /// Go.
        Go = "go",
        /// Python.
        Python = "python",
        /// Rust.
        Rust = "rust",
        /// SQL.
        Sql = "sql",
        /// INI.
        Ini = "ini",
        /// TOML.
        Toml = "toml",
        /// A diff.
        Diff = "diff",
        /// Plain text.
        Text = "text",
    }
}

/// Where a statement of the lesson was checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VisualSource {
    /// Name of the page (1 to 200 characters).
    pub title: String,
    /// Its `https://` address.
    pub url: String,
}

/// A tool the lesson was checked with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VisualToolVersion {
    /// Tool, such as `kubernetes` (1 to 60 characters).
    pub tool: String,
    /// Version (1 to 60 characters).
    pub version: String,
}

/// The grid of a scene. `x` grows to the right from 0, `y` downwards from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    /// Columns (4 to 24).
    pub cols: u8,
    /// Rows (4 to 24).
    pub rows: u8,
}

/// A rectangle of cells drawn under the nodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneGroup {
    /// Id, unique among the groups, nodes and links of the scene.
    pub id: String,
    /// What it stands for.
    pub kind: GroupKind,
    /// Its name in the picture.
    pub label: Localized,
    /// Left column.
    pub x: u8,
    /// Top row.
    pub y: u8,
    /// Width in cells.
    pub w: u8,
    /// Height in cells.
    pub h: u8,
}

/// A thing of the picture, in one cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneNode {
    /// Id, unique among the groups, nodes and links of the scene.
    pub id: String,
    /// What it stands for.
    pub kind: NodeKind,
    /// Its name in the picture.
    pub label: Localized,
    /// Column.
    pub x: u8,
    /// Row.
    pub y: u8,
    /// Id of the group it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// An arrow from one node to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneLink {
    /// Id, unique among the groups, nodes and links of the scene.
    pub id: String,
    /// Id of the node it starts from.
    pub from: String,
    /// Id of the node it ends at.
    pub to: String,
    /// Text on the arrow, such as a port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<Localized>,
}

/// The picture: what is drawn at every step, in one state or another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    /// The grid.
    pub grid: Grid,
    /// Groups (at most 12).
    #[serde(default)]
    pub groups: Vec<SceneGroup>,
    /// Nodes (1 to 40).
    pub nodes: Vec<SceneNode>,
    /// Links (at most 80).
    #[serde(default)]
    pub links: Vec<SceneLink>,
}

/// Code shown at a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StepCode {
    /// Language, for highlighting.
    pub language: CodeLanguage,
    /// The code (1 to 20 000 characters); line breaks and indentation are kept.
    pub text: String,
}

/// One step of a visual lesson, with its texts in every language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VisualStep {
    /// Id, unique among the steps.
    pub id: String,
    /// The step's name on its button (1 to 40 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<Localized>,
    /// Title (1 to 200 characters).
    pub title: Localized,
    /// The explanation: paragraphs and lists (1 to 20 nodes per language).
    pub text: LocalizedRich,
    /// What the picture shows at this step, for screen readers (1 to 600 characters). Required
    /// in every language the step has.
    pub description: Localized,
    /// Short points under the text (at most 8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Localized>,
    /// Code shown at the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<StepCode>,
    /// The state of links at this step, by link id. A link that is not named is `hidden`.
    #[serde(default)]
    pub links: BTreeMap<String, LinkState>,
    /// The state of nodes at this step, by node id. A node that is not named is `normal`.
    #[serde(default)]
    pub nodes: BTreeMap<String, NodeState>,
    /// Ids of the groups with a policy wall drawn around them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub walls: Vec<String>,
}

/// The document of a visual lesson: everything of it in all three languages (D-250).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisualData {
    /// Title (1 to 200 characters).
    pub title: Localized,
    /// What the lesson is about (1 to 600 characters).
    pub summary: Localized,
    /// Minutes a learner needs (1 to 240).
    pub duration: u16,
    /// Level 1 to 3.
    pub level: u8,
    /// What the learner knows afterwards (at most 8).
    #[serde(default)]
    pub goals: Vec<Localized>,
    /// Where the statements were checked (at most 30).
    #[serde(default)]
    pub sources: Vec<VisualSource>,
    /// The day the statements were last checked (`2026-12-23`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked: Option<String>,
    /// Tools the lesson was checked with (at most 20).
    #[serde(default)]
    pub tool_versions: Vec<VisualToolVersion>,
    /// Id of the lab template offered on the last step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lab_template: Option<String>,
    /// The picture.
    pub scene: Scene,
    /// The steps in order (2 to 20).
    pub steps: Vec<VisualStep>,
}

/// Whether a document has a language, and what it lacks when it does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LanguagePresence {
    /// True when every text of the document exists in the language: readers asking for it get
    /// it. Otherwise they get the Uzbek lesson.
    pub present: bool,
    /// JSON pointers into the document (`/steps/2/title`) of the texts that lack the language;
    /// the first 50.
    pub missing: Vec<String>,
}

/// The languages of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct VisualLanguages {
    /// Uzbek: always present.
    pub uz: LanguagePresence,
    /// Russian.
    pub ru: LanguagePresence,
    /// English.
    pub en: LanguagePresence,
}

impl VisualLanguages {
    /// Whether the document has `locale`.
    pub fn has(&self, locale: Locale) -> bool {
        match locale {
            Locale::Uz => self.uz.present,
            Locale::Ru => self.ru.present,
            Locale::En => self.en.present,
        }
    }
}

impl VisualData {
    /// Calls `visit` with every per-language text of the document and its JSON pointer inside
    /// the document.
    fn each_text<'a>(&'a self, visit: &mut dyn FnMut(String, &'a dyn PerLanguage)) {
        visit("/title".to_owned(), &self.title);
        visit("/summary".to_owned(), &self.summary);
        for (i, goal) in self.goals.iter().enumerate() {
            visit(format!("/goals/{i}"), goal);
        }
        for (i, group) in self.scene.groups.iter().enumerate() {
            visit(format!("/scene/groups/{i}/label"), &group.label);
        }
        for (i, node) in self.scene.nodes.iter().enumerate() {
            visit(format!("/scene/nodes/{i}/label"), &node.label);
        }
        for (i, link) in self.scene.links.iter().enumerate() {
            if let Some(label) = &link.label {
                visit(format!("/scene/links/{i}/label"), label);
            }
        }
        for (i, step) in self.steps.iter().enumerate() {
            if let Some(short) = &step.short {
                visit(format!("/steps/{i}/short"), short);
            }
            visit(format!("/steps/{i}/title"), &step.title);
            visit(format!("/steps/{i}/text"), &step.text);
            visit(format!("/steps/{i}/description"), &step.description);
            for (p, point) in step.points.iter().enumerate() {
                visit(format!("/steps/{i}/points/{p}"), point);
            }
        }
    }

    /// Which languages the document has. A language counts when every text has it.
    pub fn languages(&self) -> VisualLanguages {
        let mut ru = Vec::new();
        let mut en = Vec::new();
        self.each_text(&mut |at, text| {
            if !text.has(Locale::Ru) {
                ru.push(at.clone());
            }
            if !text.has(Locale::En) {
                en.push(at);
            }
        });
        let presence = |mut missing: Vec<String>| LanguagePresence {
            present: missing.is_empty(),
            missing: {
                missing.truncate(MISSING_MAX);
                missing
            },
        };
        VisualLanguages {
            uz: presence(Vec::new()),
            ru: presence(ru),
            en: presence(en),
        }
    }

    /// The language a reader asking for `asked` gets: `asked` when the whole document has it,
    /// else Uzbek. One text never falls back alone.
    pub fn locale_for(&self, asked: Locale) -> Locale {
        if self.languages().has(asked) {
            asked
        } else {
            Locale::Uz
        }
    }

    /// The document in one language (`locale` should come from [`VisualData::locale_for`]).
    /// Every step names the state of every link and node.
    pub fn resolve(&self, locale: Locale) -> ResolvedVisual {
        let text = |l: &Localized| l.pick(locale).to_owned();
        ResolvedVisual {
            title: text(&self.title),
            summary: text(&self.summary),
            duration: self.duration,
            level: self.level,
            goals: self.goals.iter().map(text).collect(),
            sources: self.sources.clone(),
            last_checked: self.last_checked.clone(),
            tool_versions: self.tool_versions.clone(),
            scene: ResolvedScene {
                grid: self.scene.grid,
                groups: self
                    .scene
                    .groups
                    .iter()
                    .map(|group| ResolvedGroup {
                        id: group.id.clone(),
                        kind: group.kind,
                        label: text(&group.label),
                        x: group.x,
                        y: group.y,
                        w: group.w,
                        h: group.h,
                    })
                    .collect(),
                nodes: self
                    .scene
                    .nodes
                    .iter()
                    .map(|node| ResolvedNode {
                        id: node.id.clone(),
                        kind: node.kind,
                        label: text(&node.label),
                        x: node.x,
                        y: node.y,
                        group: node.group.clone(),
                    })
                    .collect(),
                links: self
                    .scene
                    .links
                    .iter()
                    .map(|link| ResolvedLink {
                        id: link.id.clone(),
                        from: link.from.clone(),
                        to: link.to.clone(),
                        label: link.label.as_ref().map(text),
                    })
                    .collect(),
            },
            steps: self
                .steps
                .iter()
                .map(|step| ResolvedStep {
                    id: step.id.clone(),
                    short: step.short.as_ref().map(text),
                    title: text(&step.title),
                    text: step.text.pick(locale).to_vec(),
                    description: text(&step.description),
                    points: step.points.iter().map(text).collect(),
                    code: step.code.clone(),
                    links: self
                        .scene
                        .links
                        .iter()
                        .map(|link| {
                            let state = step.links.get(&link.id).copied();
                            (link.id.clone(), state.unwrap_or(LinkState::Hidden))
                        })
                        .collect(),
                    nodes: self
                        .scene
                        .nodes
                        .iter()
                        .map(|node| {
                            let state = step.nodes.get(&node.id).copied();
                            (node.id.clone(), state.unwrap_or(NodeState::Normal))
                        })
                        .collect(),
                    walls: step.walls.clone(),
                })
                .collect(),
        }
    }
}

/// A group in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ResolvedGroup {
    /// Id.
    pub id: String,
    /// What it stands for.
    pub kind: GroupKind,
    /// Its name in the picture.
    pub label: String,
    /// Left column.
    pub x: u8,
    /// Top row.
    pub y: u8,
    /// Width in cells.
    pub w: u8,
    /// Height in cells.
    pub h: u8,
}

/// A node in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ResolvedNode {
    /// Id.
    pub id: String,
    /// What it stands for.
    pub kind: NodeKind,
    /// Its name in the picture.
    pub label: String,
    /// Column.
    pub x: u8,
    /// Row.
    pub y: u8,
    /// Id of the group it belongs to.
    pub group: Option<String>,
}

/// A link in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ResolvedLink {
    /// Id.
    pub id: String,
    /// Id of the node it starts from.
    pub from: String,
    /// Id of the node it ends at.
    pub to: String,
    /// Text on the arrow.
    pub label: Option<String>,
}

/// The picture in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ResolvedScene {
    /// The grid.
    pub grid: Grid,
    /// Groups.
    pub groups: Vec<ResolvedGroup>,
    /// Nodes.
    pub nodes: Vec<ResolvedNode>,
    /// Links.
    pub links: Vec<ResolvedLink>,
}

/// A step in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ResolvedStep {
    /// Id.
    pub id: String,
    /// The step's name on its button; `null`: use its number.
    pub short: Option<String>,
    /// Title.
    pub title: String,
    /// The explanation: paragraphs and lists.
    pub text: Vec<PageNode>,
    /// What the picture shows at this step, for screen readers.
    pub description: String,
    /// Short points under the text.
    pub points: Vec<String>,
    /// Code shown at the step.
    pub code: Option<StepCode>,
    /// The state of every link of the scene at this step, by link id.
    pub links: BTreeMap<String, LinkState>,
    /// The state of every node of the scene at this step, by node id.
    pub nodes: BTreeMap<String, NodeState>,
    /// Ids of the groups with a policy wall drawn around them.
    pub walls: Vec<String>,
}

/// A document in one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedVisual {
    /// Title.
    pub title: String,
    /// What the lesson is about.
    pub summary: String,
    /// Minutes a learner needs.
    pub duration: u16,
    /// Level 1 to 3.
    pub level: u8,
    /// What the learner knows afterwards.
    pub goals: Vec<String>,
    /// Where the statements were checked.
    pub sources: Vec<VisualSource>,
    /// The day the statements were last checked.
    pub last_checked: Option<String>,
    /// Tools the lesson was checked with.
    pub tool_versions: Vec<VisualToolVersion>,
    /// The picture.
    pub scene: ResolvedScene,
    /// The steps in order.
    pub steps: Vec<ResolvedStep>,
}

// --- checking -------------------------------------------------------------------------------------

/// Checks a document an editor sent: cleans the texts (control characters go, a line break or tab
/// becomes a space; code keeps its lines), then the schema, then the rules a schema cannot state
/// (D-252). The problems carry JSON pointers into the request body (`/data/steps/0/title/uz`).
pub fn check(data: &Value) -> Result<VisualData, Vec<InvalidField>> {
    let mut data = data.clone();
    clean_value(&mut data, &mut Vec::new());
    let size = serde_json::to_vec(&data).map_or(usize::MAX, |bytes| bytes.len());
    if size > DATA_MAX_BYTES {
        return Err(vec![InvalidField::new(
            ROOT,
            "length",
            texts::visual_too_large(DATA_MAX_BYTES / 1024),
        )]);
    }
    let problems = schema_problems(&data);
    if !problems.is_empty() {
        return Err(problems);
    }
    let data: VisualData = serde_json::from_value(data).map_err(|error| {
        // The schema and the types say the same thing; a difference is a bug here, and the
        // editor still gets an answer it can show.
        tracing::error!(%error, "visual lesson: the schema passed a document the types refuse");
        vec![InvalidField::new(
            ROOT,
            "invalid",
            platform::texts::invalid_value(),
        )]
    })?;
    let mut rules = Rules::default();
    rules.check(&data);
    if rules.problems.is_empty() {
        Ok(data)
    } else {
        Err(rules.problems)
    }
}

/// A key of an object or an index of a list, on the way to a value.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Key(String),
    Index,
}

/// How the text at `path` is cleaned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextKind {
    /// Line breaks and tabs become spaces; no space around it.
    Plain,
    /// A piece of a paragraph: as plain, but the spaces at its ends stay (they separate it from
    /// its neighbours).
    Inline,
    /// Code: line breaks and indentation stay.
    Code,
}

fn text_kind(path: &[Step]) -> TextKind {
    let key = |i: usize| match path.get(i) {
        Some(Step::Key(key)) => key.as_str(),
        _ => "",
    };
    if key(0) != "steps" {
        return TextKind::Plain;
    }
    // steps / <i> / code / text
    if key(2) == "code" && key(3) == "text" && path.len() == 4 {
        return TextKind::Code;
    }
    // steps / <i> / text / <language> / … : the pieces of paragraphs and list items. `href` and
    // `kind` are not pieces of text.
    if key(2) == "text" && path.len() > 4 {
        return match path.last() {
            Some(Step::Key(last)) if last != "text" => TextKind::Plain,
            _ => TextKind::Inline,
        };
    }
    TextKind::Plain
}

fn clean_text(text: &str, kind: TextKind) -> String {
    match kind {
        TextKind::Code => {
            let kept: String = text
                .replace("\r\n", "\n")
                .chars()
                .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
                .collect();
            kept.trim_start_matches('\n').trim_end().to_owned()
        }
        TextKind::Plain | TextKind::Inline => {
            let folded: String = text
                .chars()
                .filter_map(|c| match c {
                    '\n' | '\t' => Some(' '),
                    c if c.is_control() => None,
                    c => Some(c),
                })
                .collect();
            if kind == TextKind::Plain {
                folded.trim().to_owned()
            } else {
                folded
            }
        }
    }
}

fn clean_value(value: &mut Value, path: &mut Vec<Step>) {
    match value {
        Value::String(text) => *text = clean_text(text, text_kind(path)),
        Value::Array(items) => {
            path.push(Step::Index);
            for item in items {
                clean_value(item, path);
            }
            path.pop();
        }
        Value::Object(fields) => {
            for (key, field) in fields {
                path.push(Step::Key(key.clone()));
                clean_value(field, path);
                path.pop();
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// A key as a JSON pointer segment (RFC 6901).
fn segment(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// What the schema refuses, as field problems.
fn schema_problems(data: &Value) -> Vec<InvalidField> {
    let mut problems = Vec::new();
    for error in VALIDATOR.iter_errors(data) {
        let at = format!("{ROOT}{}", error.instance_path().as_str());
        let last = at.rsplit('/').next().unwrap_or_default();
        let mut add = |at: &str, code: &str, message: Msg| {
            problems.push(InvalidField::new(at, code, message));
        };
        match error.kind() {
            ValidationErrorKind::Required { property } => {
                let name = property.as_str().unwrap_or_default();
                add(
                    &format!("{at}/{}", segment(name)),
                    "required",
                    texts::page_field_required(),
                );
            }
            ValidationErrorKind::AdditionalProperties { unexpected } => {
                for name in unexpected {
                    add(
                        &format!("{at}/{}", segment(name)),
                        "unknown",
                        texts::page_unknown_field(),
                    );
                }
            }
            ValidationErrorKind::FalseSchema => add(&at, "unknown", texts::page_unknown_field()),
            ValidationErrorKind::Type { .. } => add(&at, "type", texts::page_wrong_type()),
            ValidationErrorKind::MinLength { .. } => {
                add(&at, "length", platform::texts::not_empty());
            }
            ValidationErrorKind::MaxLength { limit } => {
                add(&at, "length", platform::texts::at_most_chars(*limit));
            }
            ValidationErrorKind::MinItems { limit } => {
                add(&at, "length", texts::visual_at_least_items(*limit));
            }
            ValidationErrorKind::MaxItems { limit } => {
                add(&at, "length", platform::texts::at_most_items(*limit));
            }
            ValidationErrorKind::Minimum { limit } => {
                add(&at, "range", texts::visual_at_least(limit.to_string()));
            }
            ValidationErrorKind::Maximum { limit } => {
                add(&at, "range", texts::visual_at_most(limit.to_string()));
            }
            ValidationErrorKind::Enum { .. } => {
                add(&at, "unknown", platform::texts::invalid_value());
            }
            ValidationErrorKind::Pattern { .. } => match last {
                "url" => add(&at, "href", texts::visual_source_https()),
                "lastChecked" => add(&at, "date", texts::visual_date_format()),
                "labTemplate" => add(&at, "format", platform::texts::invalid_value()),
                _ => add(&at, "format", texts::visual_id_format()),
            },
            _ => add(&at, "invalid", platform::texts::invalid_value()),
        }
    }
    problems.sort_by(|a, b| a.field.cmp(&b.field));
    problems.dedup_by(|a, b| a.field == b.field && a.code == b.code);
    problems
}

/// The rules a schema cannot state.
#[derive(Debug, Default)]
struct Rules {
    problems: Vec<InvalidField>,
}

impl Rules {
    fn add(&mut self, at: String, code: &str, message: Msg) {
        self.problems.push(InvalidField::new(at, code, message));
    }

    fn unknown(&mut self, at: String, id: &str) {
        self.add(
            at,
            "reference",
            texts::visual_unknown_reference(id.to_owned()),
        );
    }

    fn check(&mut self, data: &VisualData) {
        if let Some(day) = &data.last_checked
            && !is_day(day)
        {
            self.add(
                format!("{ROOT}/lastChecked"),
                "date",
                texts::visual_date_format(),
            );
        }
        let scene = &data.scene;
        // One space of ids for the scene, so that an id names one thing of the picture.
        let mut seen: HashSet<&str> = HashSet::new();
        let ids = scene
            .groups
            .iter()
            .enumerate()
            .map(|(i, group)| (format!("{ROOT}/scene/groups/{i}/id"), group.id.as_str()))
            .chain(
                scene
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(i, node)| (format!("{ROOT}/scene/nodes/{i}/id"), node.id.as_str())),
            )
            .chain(
                scene
                    .links
                    .iter()
                    .enumerate()
                    .map(|(i, link)| (format!("{ROOT}/scene/links/{i}/id"), link.id.as_str())),
            );
        for (at, id) in ids {
            if !seen.insert(id) {
                self.add(at, "duplicate", texts::visual_duplicate_id());
            }
        }
        let groups: HashSet<&str> = scene.groups.iter().map(|g| g.id.as_str()).collect();
        let nodes: HashSet<&str> = scene.nodes.iter().map(|n| n.id.as_str()).collect();
        let links: HashSet<&str> = scene.links.iter().map(|l| l.id.as_str()).collect();
        self.scene(scene, &groups, &nodes);

        let mut steps: HashSet<&str> = HashSet::new();
        for (i, step) in data.steps.iter().enumerate() {
            let at = format!("{ROOT}/steps/{i}");
            if !steps.insert(&step.id) {
                self.add(
                    format!("{at}/id"),
                    "duplicate",
                    texts::visual_duplicate_id(),
                );
            }
            for id in step.links.keys().filter(|id| !links.contains(id.as_str())) {
                self.unknown(format!("{at}/links/{}", segment(id)), id);
            }
            for id in step.nodes.keys().filter(|id| !nodes.contains(id.as_str())) {
                self.unknown(format!("{at}/nodes/{}", segment(id)), id);
            }
            let mut walls: BTreeSet<&str> = BTreeSet::new();
            for (w, id) in step.walls.iter().enumerate() {
                if !groups.contains(id.as_str()) {
                    self.unknown(format!("{at}/walls/{w}"), id);
                } else if !walls.insert(id) {
                    self.add(
                        format!("{at}/walls/{w}"),
                        "duplicate",
                        texts::visual_duplicate_id(),
                    );
                }
            }
            self.step_texts(step, &at);
        }
    }

    /// Places and references inside the scene.
    fn scene(&mut self, scene: &Scene, groups: &HashSet<&str>, nodes: &HashSet<&str>) {
        let grid = scene.grid;
        let outside = || texts::visual_outside_grid(i64::from(grid.cols), i64::from(grid.rows));
        for (i, group) in scene.groups.iter().enumerate() {
            let at = format!("{ROOT}/scene/groups/{i}");
            if group.x >= grid.cols {
                self.add(format!("{at}/x"), "range", outside());
            } else if u16::from(group.x) + u16::from(group.w) > u16::from(grid.cols) {
                self.add(format!("{at}/w"), "range", outside());
            }
            if group.y >= grid.rows {
                self.add(format!("{at}/y"), "range", outside());
            } else if u16::from(group.y) + u16::from(group.h) > u16::from(grid.rows) {
                self.add(format!("{at}/h"), "range", outside());
            }
        }
        let mut cells: HashMap<(u8, u8), usize> = HashMap::new();
        for (i, node) in scene.nodes.iter().enumerate() {
            let at = format!("{ROOT}/scene/nodes/{i}");
            if node.x >= grid.cols {
                self.add(format!("{at}/x"), "range", outside());
            }
            if node.y >= grid.rows {
                self.add(format!("{at}/y"), "range", outside());
            }
            if cells.insert((node.x, node.y), i).is_some() {
                self.add(format!("{at}/x"), "overlap", texts::visual_cell_taken());
            }
            if let Some(group) = &node.group
                && !groups.contains(group.as_str())
            {
                self.unknown(format!("{at}/group"), group);
            }
        }
        for (i, link) in scene.links.iter().enumerate() {
            let at = format!("{ROOT}/scene/links/{i}");
            for (field, id) in [("from", &link.from), ("to", &link.to)] {
                if !nodes.contains(id.as_str()) {
                    self.unknown(format!("{at}/{field}"), id);
                }
            }
            if link.from == link.to {
                self.add(format!("{at}/to"), "loop", texts::visual_link_loop());
            }
        }
    }

    /// The description of the picture in every language the step has, and safe links.
    fn step_texts(&mut self, step: &VisualStep, at: &str) {
        for locale in [Locale::Ru, Locale::En] {
            let written = step.title.has(locale)
                || step.text.has(locale)
                || step.short.as_ref().is_some_and(|short| short.has(locale))
                || step.points.iter().any(|point| point.has(locale));
            if written && !step.description.has(locale) {
                self.add(
                    format!("{at}/description/{locale}"),
                    "required",
                    texts::visual_description_required(),
                );
            }
        }
        let languages = [
            ("uz", Some(&step.text.uz)),
            ("ru", step.text.ru.as_ref()),
            ("en", step.text.en.as_ref()),
        ];
        for (language, nodes) in languages {
            let Some(nodes) = nodes else { continue };
            for (n, node) in nodes.iter().enumerate() {
                let at = format!("{at}/text/{language}/{n}");
                match node {
                    PageNode::P { content } => self.hrefs(content, &format!("{at}/content")),
                    PageNode::Ul { items } | PageNode::Ol { items } => {
                        for (i, item) in items.iter().enumerate() {
                            self.hrefs(item, &format!("{at}/items/{i}"));
                        }
                    }
                }
            }
        }
    }

    fn hrefs(&mut self, pieces: &[PageInline], at: &str) {
        for (i, piece) in pieces.iter().enumerate() {
            let PageInline::Span(span) = piece else {
                continue;
            };
            if span.href.as_deref().is_some_and(|href| !is_safe_href(href)) {
                self.add(format!("{at}/{i}/href"), "href", texts::href_format());
            }
        }
    }
}

/// True for a day of the calendar written as `2026-12-23`.
fn is_day(text: &str) -> bool {
    let mut parts = text.split('-').map(str::parse::<u16>);
    let (Some(Ok(year)), Some(Ok(month)), Some(Ok(day)), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let month = u8::try_from(month)
        .ok()
        .and_then(|month| time::Month::try_from(month).ok());
    match (month, u8::try_from(day)) {
        (Some(month), Ok(day)) => {
            time::Date::from_calendar_date(i32::from(year), month, day).is_ok()
        }
        _ => false,
    }
}

// --- files ----------------------------------------------------------------------------------------

/// A visual lesson as a file: what the export writes and the import reads (YAML or JSON).
#[derive(Debug, Clone, PartialEq)]
pub struct VisualFile {
    /// Slug of the visual lesson.
    pub slug: String,
    /// The document, not checked yet.
    pub data: Value,
}

/// Why a file is not a visual lesson.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// Not YAML or JSON; the parser's message.
    Unreadable(String),
    /// Not a mapping with `slug` and `data` only.
    Shape,
}

/// Reads a file. YAML is read as YAML 1.2 (saphyr): `yes` and `on` are strings and a duplicate
/// key is an error; JSON is YAML too. The document inside is not checked here ([`check`]).
pub fn parse_file(source: &str) -> Result<VisualFile, FileError> {
    if source.chars().count() > SOURCE_MAX_CHARS {
        return Err(FileError::Unreadable(format!(
            "longer than {SOURCE_MAX_CHARS} characters"
        )));
    }
    let documents = Yaml::load_from_str(source).map_err(|error| {
        let marker = error.marker();
        FileError::Unreadable(format!(
            "{} (line {}, column {})",
            error.info(),
            marker.line(),
            marker.col() + 1
        ))
    })?;
    let [document] = documents.as_slice() else {
        return Err(FileError::Unreadable(
            "the file must hold one YAML document".to_owned(),
        ));
    };
    let Value::Object(mut fields) = yaml_json(document)? else {
        return Err(FileError::Shape);
    };
    let slug = fields.remove("slug");
    let data = fields.remove("data");
    match (slug, data, fields.is_empty()) {
        (Some(Value::String(slug)), Some(data @ Value::Object(_)), true) => {
            Ok(VisualFile { slug, data })
        }
        _ => Err(FileError::Shape),
    }
}

fn scalar_json(scalar: &Scalar<'_>) -> Result<Value, FileError> {
    Ok(match scalar {
        Scalar::Null => Value::Null,
        Scalar::Boolean(flag) => Value::Bool(*flag),
        Scalar::Integer(number) => Value::from(*number),
        Scalar::FloatingPoint(number) => serde_json::Number::from_f64(number.into_inner())
            .map(Value::Number)
            .ok_or_else(|| FileError::Unreadable("a number that JSON cannot hold".to_owned()))?,
        Scalar::String(text) => Value::String(text.to_string()),
    })
}

fn yaml_json(node: &Yaml<'_>) -> Result<Value, FileError> {
    Ok(match node {
        Yaml::Value(scalar) => scalar_json(scalar)?,
        Yaml::Representation(text, _, _) => Value::String(text.to_string()),
        Yaml::Sequence(items) => {
            Value::Array(items.iter().map(yaml_json).collect::<Result<_, _>>()?)
        }
        Yaml::Mapping(entries) => {
            let mut object = serde_json::Map::new();
            for (key, value) in entries {
                let name = match key {
                    Yaml::Value(Scalar::String(text)) => text.to_string(),
                    Yaml::Value(scalar) => match scalar_json(scalar)? {
                        Value::String(text) => text,
                        other => other.to_string(),
                    },
                    Yaml::Representation(text, _, _) => text.to_string(),
                    _ => return Err(FileError::Unreadable("keys must be plain text".to_owned())),
                };
                object.insert(name, yaml_json(value)?);
            }
            Value::Object(object)
        }
        Yaml::Tagged(_, inner) => yaml_json(inner)?,
        Yaml::Alias(_) | Yaml::BadValue => {
            return Err(FileError::Unreadable(
                "a value that cannot be read (an alias without its anchor?)".to_owned(),
            ));
        }
    })
}

/// The order of a file's keys, as an author reads them; a key that is not listed comes after
/// these, in alphabetical order (the ids in a step's `links` and `nodes`).
const KEY_ORDER: [&str; 46] = [
    "slug",
    "data",
    "id",
    "kind",
    "short",
    "title",
    "summary",
    "duration",
    "level",
    "goals",
    "sources",
    "lastChecked",
    "toolVersions",
    "labTemplate",
    "scene",
    "steps",
    "grid",
    "cols",
    "rows",
    "groups",
    "label",
    "x",
    "y",
    "w",
    "h",
    "group",
    "from",
    "to",
    "language",
    "text",
    "description",
    "points",
    "code",
    "nodes",
    "links",
    "walls",
    "uz",
    "ru",
    "en",
    "tool",
    "version",
    "url",
    "content",
    "items",
    "bold",
    "italic",
];

fn yaml_text(value: &str) -> Yaml<'static> {
    Yaml::Value(Scalar::String(value.to_owned().into()))
}

/// JSON as a YAML node, its keys in [`KEY_ORDER`]. `ids` is true inside a step's `links` and
/// `nodes`, whose keys are ids of the scene and stay in alphabetical order.
fn yaml_node(value: &Value, ids: bool) -> Yaml<'static> {
    match value {
        Value::Null => Yaml::Value(Scalar::Null),
        Value::Bool(flag) => Yaml::Value(Scalar::Boolean(*flag)),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => Yaml::Value(Scalar::Integer(integer)),
            None => yaml_text(&number.to_string()),
        },
        Value::String(text) => yaml_text(text),
        Value::Array(items) => Yaml::Sequence(items.iter().map(|i| yaml_node(i, false)).collect()),
        Value::Object(fields) => {
            let mut keys: Vec<&String> = fields.keys().collect();
            if !ids {
                keys.sort_by_key(|key| {
                    let place = KEY_ORDER.iter().position(|known| known == key);
                    (place.unwrap_or(KEY_ORDER.len()), key.as_str())
                });
            }
            let mut mapping = Mapping::new();
            for key in keys {
                // A step's maps are flat; a scene's `nodes` and `links` are lists, never maps.
                let inner = matches!(key.as_str(), "nodes" | "links") && fields[key].is_object();
                mapping.insert(yaml_text(key), yaml_node(&fields[key], inner));
            }
            Yaml::Mapping(mapping)
        }
    }
}

/// A visual lesson as a YAML file.
pub fn emit_yaml(slug: &str, data: &VisualData) -> anyhow::Result<String> {
    let file = serde_json::json!({ "slug": slug, "data": data });
    let mut out = String::new();
    let mut emitter = YamlEmitter::new(&mut out);
    emitter.multiline(true);
    emitter
        .dump(&yaml_node(&file, false))
        .map_err(|error| anyhow::anyhow!("YAML: {error}"))?;
    out.push('\n');
    // One document: the marker of its start says nothing.
    Ok(out.strip_prefix("---\n").map(str::to_owned).unwrap_or(out))
}

/// A visual lesson as a JSON file.
pub fn emit_json(slug: &str, data: &VisualData) -> anyhow::Result<String> {
    let mut out = serde_json::to_string_pretty(&serde_json::json!({ "slug": slug, "data": data }))?;
    out.push('\n');
    Ok(out)
}

/// True for a slug a visual lesson can have (the check of `catalog.visual_lessons.slug`).
pub fn is_visual_slug(slug: &str) -> bool {
    let mut bytes = slug.bytes();
    (2..=60).contains(&slug.len())
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use serde_json::json;

    use super::*;

    const NETWORK_POLICY: &str = include_str!("../../../content/visual/network-policy.yaml");

    fn text(uz: &str) -> Value {
        json!({ "uz": uz })
    }

    fn step(id: &str) -> Value {
        json!({
            "id": id,
            "title": text("Qadam"),
            "text": { "uz": [{ "kind": "p", "content": ["Matn."] }] },
            "description": text("Rasmda ikki pod bor."),
            "links": { "a-b": "ok" },
            "nodes": { "a": "highlight" },
        })
    }

    fn document() -> Value {
        json!({
            "title": text("Sarlavha"),
            "summary": text("Qisqacha."),
            "duration": 5,
            "level": 1,
            "scene": {
                "grid": { "cols": 8, "rows": 4 },
                "groups": [
                    { "id": "ns", "kind": "namespace", "label": text("ns: demo"),
                      "x": 0, "y": 0, "w": 6, "h": 4 }
                ],
                "nodes": [
                    { "id": "a", "kind": "pod", "label": text("a"), "x": 1, "y": 1, "group": "ns" },
                    { "id": "b", "kind": "pod", "label": text("b"), "x": 4, "y": 1, "group": "ns" }
                ],
                "links": [{ "id": "a-b", "from": "a", "to": "b" }]
            },
            "steps": [step("one"), step("two")]
        })
    }

    fn problems(data: &Value) -> Vec<(String, String)> {
        match check(data) {
            Ok(_) => Vec::new(),
            Err(problems) => problems.into_iter().map(|p| (p.field, p.code)).collect(),
        }
    }

    fn problem(at: &str, code: &str) -> (String, String) {
        (at.to_owned(), code.to_owned())
    }

    #[test]
    fn the_schema_is_json() {
        assert_eq!(schema()["title"], "KubeSec visual lesson");
        assert!(VALIDATOR.is_valid(&document()));
    }

    #[test]
    fn a_small_document_passes_and_is_cleaned() {
        let mut data = document();
        data["title"]["uz"] = json!("  Sar\u{7}lavha\n ");
        data["steps"][0]["code"] = json!({ "language": "yaml", "text": "\na:\r\n  b: 1\n\n" });
        data["steps"][0]["text"]["uz"][0]["content"] =
            json!(["Bir ", { "text": "ikki", "bold": true }]);
        let checked = check(&data).unwrap();
        assert_eq!(checked.title.uz, "Sarlavha");
        assert_eq!(checked.steps[0].code.as_ref().unwrap().text, "a:\n  b: 1");
        let PageNode::P { content } = &checked.steps[0].text.uz[0] else {
            panic!("a paragraph");
        };
        assert_eq!(
            content[0],
            PageInline::Text("Bir ".to_owned()),
            "the space stays"
        );
    }

    #[test]
    fn the_schema_refuses_with_pointers() {
        let mut data = document();
        data["style"] = json!("x");
        data["scene"]["nodes"][0]["html"] = json!("<b>");
        data["level"] = json!(4);
        data["steps"][0]["title"] = json!({ "uz": "" });
        data["steps"][1]["links"]["a-b"] = json!("open");
        data["scene"]["links"][0]["id"] = json!("A B");
        data["sources"] = json!([{ "title": "t", "url": "http://example.com" }]);
        data["steps"][0]["text"]["uz"][0]["items"] = json!([["x"]]);
        let found = problems(&data);
        for expected in [
            problem("/data/style", "unknown"),
            problem("/data/scene/nodes/0/html", "unknown"),
            problem("/data/level", "range"),
            problem("/data/steps/0/title/uz", "length"),
            problem("/data/steps/1/links/a-b", "unknown"),
            problem("/data/scene/links/0/id", "format"),
            problem("/data/sources/0/url", "href"),
            problem("/data/steps/0/text/uz/0/items", "unknown"),
        ] {
            assert!(found.contains(&expected), "{expected:?} in {found:?}");
        }
        let mut one_step = document();
        one_step["steps"].as_array_mut().unwrap().pop();
        one_step["scene"].as_object_mut().unwrap().remove("grid");
        assert_eq!(
            problems(&one_step),
            [
                problem("/data/scene/grid", "required"),
                problem("/data/steps", "length")
            ]
        );
    }

    #[test]
    fn the_rules_refuse_with_pointers() {
        let mut data = document();
        data["scene"]["links"][0]["to"] = json!("ghost");
        data["scene"]["nodes"][1]["id"] = json!("a");
        data["scene"]["nodes"][1]["x"] = json!(8);
        data["scene"]["nodes"][0]["group"] = json!("nowhere");
        data["scene"]["groups"][0]["h"] = json!(5);
        data["steps"][0]["links"] = json!({ "b-a": "blocked" });
        data["steps"][0]["nodes"] = json!({ "c": "dim" });
        data["steps"][0]["walls"] = json!(["ns", "ns", "zone"]);
        data["steps"][1]["id"] = json!("one");
        data["steps"][1]["title"]["ru"] = json!("Шаг");
        data["steps"][1]["text"]["uz"][0]["content"] =
            json!([{ "text": "bosing", "href": "javascript:alert(1)" }]);
        data["lastChecked"] = json!("2026-02-30");
        let found = problems(&data);
        let expected = [
            problem("/data/lastChecked", "date"),
            problem("/data/scene/nodes/1/id", "duplicate"),
            problem("/data/scene/groups/0/h", "range"),
            problem("/data/scene/nodes/0/group", "reference"),
            problem("/data/scene/nodes/1/x", "range"),
            problem("/data/scene/links/0/to", "reference"),
            problem("/data/steps/0/links/b-a", "reference"),
            problem("/data/steps/0/nodes/c", "reference"),
            problem("/data/steps/0/walls/1", "duplicate"),
            problem("/data/steps/0/walls/2", "reference"),
            problem("/data/steps/1/id", "duplicate"),
            problem("/data/steps/1/description/ru", "required"),
            problem("/data/steps/1/text/uz/0/content/0/href", "href"),
        ];
        assert_eq!(found, expected);

        let mut same_cell = document();
        same_cell["scene"]["nodes"][1]["x"] = json!(1);
        same_cell["scene"]["links"][0]["to"] = json!("a");
        assert_eq!(
            problems(&same_cell),
            [
                problem("/data/scene/nodes/1/x", "overlap"),
                problem("/data/scene/links/0/to", "loop")
            ]
        );
    }

    #[test]
    fn a_language_is_present_when_every_text_has_it() {
        let mut data = document();
        for at in [
            "/title",
            "/summary",
            "/scene/groups/0/label",
            "/scene/nodes/0/label",
            "/scene/nodes/1/label",
            "/steps/0/title",
            "/steps/0/description",
            "/steps/1/title",
            "/steps/1/description",
        ] {
            data.pointer_mut(at).unwrap()["ru"] = json!("по-русски");
        }
        for step in 0..2 {
            data["steps"][step]["text"]["ru"] = json!([{ "kind": "p", "content": ["Текст."] }]);
        }
        let checked = check(&data).unwrap();
        let languages = checked.languages();
        assert!(languages.uz.present && languages.ru.present && !languages.en.present);
        assert_eq!(languages.en.missing.len(), 11);
        assert_eq!(checked.locale_for(Locale::Ru), Locale::Ru);
        assert_eq!(checked.locale_for(Locale::En), Locale::Uz);
        let russian = checked.resolve(Locale::Ru);
        assert_eq!(russian.title, "по-русски");
        assert_eq!(russian.steps[0].links["a-b"], LinkState::Ok);
        assert_eq!(russian.steps[0].nodes["a"], NodeState::Highlight);
        assert_eq!(
            russian.steps[0].nodes["b"],
            NodeState::Normal,
            "the default"
        );

        // One label without Russian: the whole lesson is Uzbek again.
        data["scene"]["nodes"][1]["label"] = text("b");
        let checked = check(&data).unwrap();
        assert_eq!(checked.languages().ru.missing, ["/scene/nodes/1/label"]);
        assert_eq!(checked.locale_for(Locale::Ru), Locale::Uz);
    }

    #[test]
    fn a_file_is_written_and_read_back_the_same() {
        let mut data = document();
        data["steps"][0]["code"] = json!({ "language": "yaml", "text": "a:\n  b: \"yes\"\n# c" });
        data["steps"][0]["points"] = json!([text("on"), text("1.0")]);
        let checked = check(&data).unwrap();
        for source in [
            emit_yaml("demo", &checked).unwrap(),
            emit_json("demo", &checked).unwrap(),
        ] {
            let file = parse_file(&source).unwrap_or_else(|error| panic!("{error:?}\n{source}"));
            assert_eq!(file.slug, "demo");
            assert_eq!(check(&file.data).unwrap(), checked, "{source}");
        }
        let yaml = emit_yaml("demo", &checked).unwrap();
        assert!(
            yaml.starts_with("slug: demo\ndata:\n  title:\n    uz: Sarlavha\n"),
            "{yaml}"
        );

        assert_eq!(parse_file("- a\n- b\n"), Err(FileError::Shape));
        assert_eq!(parse_file("slug: demo\n"), Err(FileError::Shape));
        assert_eq!(
            parse_file("slug: demo\ndata: {}\nextra: 1\n"),
            Err(FileError::Shape)
        );
        assert!(matches!(
            parse_file("slug: demo\nslug: again\n"),
            Err(FileError::Unreadable(_))
        ));
    }

    /// The NetworkPolicy lesson of the design board, as the importer will read it.
    #[test]
    fn the_network_policy_lesson_is_valid_in_three_languages() {
        let file = parse_file(NETWORK_POLICY).unwrap();
        assert_eq!(file.slug, "network-policy");
        let data = check(&file.data).unwrap_or_else(|problems| {
            panic!(
                "{:#?}",
                problems
                    .iter()
                    .map(|p| format!("{} {}", p.field, p.code))
                    .collect::<Vec<_>>()
            )
        });
        let languages = data.languages();
        assert!(languages.ru.present, "{:?}", languages.ru.missing);
        assert!(languages.en.present, "{:?}", languages.en.missing);
        assert_eq!(data.steps.len(), 6);
        assert!(!data.sources.is_empty());
        assert!(
            data.sources
                .iter()
                .all(|s| s.url.starts_with("https://kubernetes.io/"))
        );
        // Every manifest a step shows is YAML of a NetworkPolicy in team-a.
        let mut manifests = 0;
        for step in &data.steps {
            let code = step.code.as_ref().expect("code at every step");
            if code.language != CodeLanguage::Yaml {
                continue;
            }
            let documents = Yaml::load_from_str(&code.text)
                .unwrap_or_else(|error| panic!("step {}: {error}", step.id));
            for document in &documents {
                if let Value::Object(manifest) = yaml_json(document).unwrap() {
                    assert_eq!(
                        manifest["apiVersion"], "networking.k8s.io/v1",
                        "{}",
                        step.id
                    );
                    assert_eq!(manifest["kind"], "NetworkPolicy", "{}", step.id);
                    assert_eq!(manifest["metadata"]["namespace"], "team-a", "{}", step.id);
                    manifests += 1;
                }
            }
        }
        assert_eq!(manifests, 6, "the six policies the last step names");
        // Cleaning changes nothing of the file: what is committed is what is stored.
        assert_eq!(serde_json::to_value(&data).unwrap(), {
            let stored: VisualData = serde_json::from_value(file.data.clone()).unwrap();
            serde_json::to_value(stored).unwrap()
        });
    }
}
