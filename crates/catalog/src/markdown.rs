//! Lessons and docs pages as Markdown with YAML front matter (step 21, D-247): one file per
//! item and language, read by the importer and written by the export.
//!
//! The dialect is this module's own, small enough that every block has exactly one spelling, so
//! that [`render`] then [`parse`] gives back the same blocks:
//!
//! - `## Heading {#anchor}` and `### Heading {#anchor}`;
//! - paragraphs (one line each, or several lines joined by a space), `- ` and `1. ` lists, with
//!   `**bold**`, `_italic_`, `` `code` `` and `[text](href)`; paragraphs and lists that follow
//!   each other are one `richText` block, a `::break` line starts a new one;
//! - code fences with the language and `title="file"`; a fence named `terminal` (with
//!   `prompt="#"`) is a terminal block: a line that starts with the prompt is a command, `> `
//!   continues it, other lines are output, and a line with only `\` parts two outputs;
//! - `> [!NOTE] Title`, `> [!WARNING]`, `> [!SECURITY]` callouts;
//! - pipe tables, with `: caption` on the line after;
//! - `![alt](media:<uuid> "caption")`, `::lab{id=… label="…"}`, `::visual{id=…}`,
//!   `::quiz{lesson=…}`, `::video{lecture=…}` or `::video{url="…"}`;
//! - `:::tabs`, `@tab Label`, blocks, `:::`.
//!
//! There is no HTML: `<b>` is the four characters. An unknown directive is an error with its
//! line. A backslash before a punctuation character makes it plain text.

use std::fmt::Write as _;

use platform::error::InvalidField;
use platform::i18n::Locale;
use saphyr::{LoadableYamlNode as _, Scalar, Yaml};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::app::content::{Source, ToolVersion};
use crate::blocks::{
    CalloutVariant, PageBlock, PageInline, PageNode, PageSpan, PageTab, TerminalLine,
    TerminalLineKind,
};
use crate::texts;

/// Longest file the importer reads, in bytes.
pub const SOURCE_MAX_BYTES: usize = 600 * 1024;

/// The front matter of a file. Unknown keys are refused.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct FrontMatter {
    /// `lesson` or `doc`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Lessons: the course's code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub course: Option<String>,
    /// Lessons: the module's place in the course, from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<i32>,
    /// Docs pages: the Uzbek path of the section the page is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// Lessons: the lesson's slug in its course. Docs pages: the page's slug in this language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// Docs pages in Russian or English: the Uzbek slug of the page this file translates (when
    /// `slug` is the language's own).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// Language of the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<Locale>,
    /// Title.
    pub title: String,
    /// Summary.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// Lessons: short name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_title: Option<String>,
    /// Docs pages: navigation name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Length, such as `12m`, `90s` or `1h30m`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    /// Level 1 to 3.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    /// Goals.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub goals: Vec<String>,
    /// Prerequisites in words.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prerequisites_text: Vec<String>,
    /// Slugs of the lessons of the same course to take first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prerequisites: Vec<String>,
    /// Sources.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    /// Lab template ids.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub related_labs: Vec<String>,
    /// `YYYY-MM-DD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_checked: Option<String>,
    /// Tools and versions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_versions: Vec<ToolVersion>,
}

/// The order of the front matter's keys, as an author reads them.
const KEY_ORDER: [&str; 20] = [
    "kind",
    "course",
    "module",
    "section",
    "slug",
    "page",
    "locale",
    "title",
    "summary",
    "shortTitle",
    "label",
    "duration",
    "level",
    "goals",
    "prerequisitesText",
    "prerequisites",
    "sources",
    "relatedLabs",
    "lastChecked",
    "toolVersions",
];

/// `12m`, `90s`, `1h30m` or a number of seconds, as seconds.
pub fn parse_duration(text: &str) -> Option<i32> {
    let text = text.trim();
    if let Ok(seconds) = text.parse::<i32>() {
        return (0..=86_400).contains(&seconds).then_some(seconds);
    }
    let mut total: i32 = 0;
    let mut digits = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let unit = match c {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        let n: i32 = digits.parse().ok()?;
        digits.clear();
        total = total.checked_add(n.checked_mul(unit)?)?;
    }
    (digits.is_empty() && !text.is_empty() && (0..=86_400).contains(&total)).then_some(total)
}

/// Seconds as the front matter writes them: whole minutes as `12m`, else `90s`.
pub fn format_duration(seconds: i32) -> String {
    if seconds % 60 == 0 {
        format!("{}m", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}

/// A file that was read: its front matter and its blocks, not yet checked
/// ([`clean_content`](crate::blocks::clean_content) does that).
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    /// The front matter.
    pub front: FrontMatter,
    /// The blocks as the JSON an editor would send.
    pub blocks: Vec<Value>,
}

fn problem(message: platform::text::Msg) -> Vec<InvalidField> {
    vec![InvalidField::new("/source", "markdown", message)]
}

fn bad_line(line: usize) -> Vec<InvalidField> {
    problem(texts::md_bad_line(line))
}

pub(crate) fn yaml_json(node: &Yaml<'_>) -> Result<Value, String> {
    Ok(match node {
        Yaml::Value(Scalar::Null) => Value::Null,
        Yaml::Value(Scalar::Boolean(b)) => Value::Bool(*b),
        Yaml::Value(Scalar::Integer(i)) => json!(i),
        Yaml::Value(Scalar::FloatingPoint(f)) => Value::String(f.to_string()),
        Yaml::Value(Scalar::String(s)) => Value::String(s.to_string()),
        Yaml::Representation(text, _, _) => Value::String(text.to_string()),
        Yaml::Sequence(items) => {
            Value::Array(items.iter().map(yaml_json).collect::<Result<_, _>>()?)
        }
        Yaml::Mapping(entries) => {
            let mut object = Map::new();
            for (key, value) in entries {
                let Yaml::Value(Scalar::String(name)) = key else {
                    return Err("keys must be plain text".to_owned());
                };
                object.insert(name.to_string(), yaml_json(value)?);
            }
            Value::Object(object)
        }
        Yaml::Tagged(_, inner) => yaml_json(inner)?,
        Yaml::Alias(_) => return Err("anchors and aliases are not supported".to_owned()),
        Yaml::BadValue => return Err("a value YAML cannot read".to_owned()),
    })
}

fn front_matter(source: &str) -> Result<FrontMatter, Vec<InvalidField>> {
    let invalid = |detail: String| problem(texts::md_front_matter_invalid(detail));
    let documents = Yaml::load_from_str(source).map_err(|error| invalid(error.to_string()))?;
    let [document] = documents.as_slice() else {
        return Err(invalid("one YAML document is expected".to_owned()));
    };
    let value = yaml_json(document).map_err(invalid)?;
    let mut front: FrontMatter =
        serde_json::from_value(value).map_err(|error| invalid(error.to_string()))?;
    if let Some(duration) = &front.duration
        && parse_duration(duration).is_none()
    {
        return Err(invalid(format!("duration {duration:?} is not like 12m")));
    }
    front.title = front.title.trim().to_owned();
    Ok(front)
}

/// Reads a file. The problems are for the field `/source`; those of the Markdown body carry
/// the line number in their text.
pub fn parse(source: &str) -> Result<Document, Vec<InvalidField>> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let lines: Vec<&str> = source
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    if lines.first().map(|line| line.trim_end()) != Some("---") {
        return Err(problem(texts::md_front_matter_missing()));
    }
    let end = lines
        .iter()
        .skip(1)
        .position(|line| line.trim_end() == "---")
        .map(|i| i + 1)
        .ok_or_else(|| problem(texts::md_front_matter_missing()))?;
    let front = front_matter(&lines[1..end].join("\n"))?;
    let body: Vec<(usize, &str)> = lines
        .iter()
        .enumerate()
        .skip(end + 1)
        .map(|(i, line)| (i + 1, *line))
        .collect();
    let blocks = parse_blocks(&body)?;
    let blocks = blocks
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<_, _>>()
        .map_err(|error| problem(texts::md_front_matter_invalid(error.to_string())))?;
    Ok(Document { front, blocks })
}

/// The attributes of a directive or a fence: `key=value key="value with spaces"`.
fn attributes(text: &str) -> Option<Vec<(String, String)>> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] != '=' && !chars[i].is_whitespace() {
            i += 1;
        }
        let key: String = chars[start..i].iter().collect();
        if key.is_empty() || chars.get(i) != Some(&'=') {
            return None;
        }
        i += 1;
        let mut value = String::new();
        if chars.get(i) == Some(&'"') {
            i += 1;
            loop {
                match chars.get(i)? {
                    '\\' => {
                        value.push(*chars.get(i + 1)?);
                        i += 2;
                    }
                    '"' => {
                        i += 1;
                        break;
                    }
                    c => {
                        value.push(*c);
                        i += 1;
                    }
                }
            }
        } else {
            while i < chars.len() && !chars[i].is_whitespace() {
                value.push(chars[i]);
                i += 1;
            }
        }
        found.push((key, value));
    }
    Some(found)
}

fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn take(attrs: &mut Vec<(String, String)>, key: &str) -> Option<String> {
    let at = attrs.iter().position(|(k, _)| k == key)?;
    Some(attrs.remove(at).1)
}

fn fence_length(line: &str) -> usize {
    line.chars().take_while(|c| *c == '`').count()
}

/// True for the line that opens a code fence: three or more backticks and no backtick after
/// them (a paragraph may start with inline code written with three).
fn is_fence(line: &str) -> bool {
    let length = fence_length(line);
    length >= 3 && !line[length..].contains('`')
}

fn is_ordered_item(line: &str) -> Option<&str> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    (digits > 0)
        .then(|| line[digits..].strip_prefix(". "))
        .flatten()
}

/// What kind of block a line starts, for the paragraph reader to know where to stop.
fn starts_block(line: &str) -> bool {
    line.starts_with("## ")
        || line.starts_with("### ")
        || is_fence(line)
        || line.starts_with("- ")
        || is_ordered_item(line).is_some()
        || line.starts_with('>')
        || line.starts_with('|')
        || line.starts_with("![")
        || line.starts_with("::")
        || line.starts_with("@tab")
}

fn table_cells(line: &str) -> Option<Vec<String>> {
    let inner = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            // `\|` is a pipe inside the cell; every other escape is the cell's own.
            '\\' => match chars.next() {
                Some('|') => cell.push('|'),
                Some(next) => {
                    cell.push('\\');
                    cell.push(next);
                }
                None => cell.push('\\'),
            },
            '|' => cells.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    cells.push(cell);
    Some(cells.into_iter().map(|c| c.trim().to_owned()).collect())
}

struct Reader<'a> {
    lines: &'a [(usize, &'a str)],
    at: usize,
    blocks: Vec<PageBlock>,
    /// Paragraphs and lists of the `richText` block being read.
    nodes: Vec<PageNode>,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<(usize, &'a str)> {
        self.lines.get(self.at).copied()
    }

    fn flush(&mut self) {
        if !self.nodes.is_empty() {
            self.blocks.push(PageBlock::RichText {
                nodes: std::mem::take(&mut self.nodes),
            });
        }
    }

    fn push(&mut self, block: PageBlock) {
        self.flush();
        self.blocks.push(block);
    }

    /// The paragraphs and lists that start here, up to a line that is neither.
    fn nodes_until(&mut self, stop: impl Fn(&str) -> bool) {
        while let Some((_, line)) = self.peek() {
            if line.trim().is_empty() {
                self.at += 1;
                continue;
            }
            if let Some(first) = line.strip_prefix("- ") {
                let mut items = vec![parse_inline(first)];
                self.at += 1;
                while let Some(item) = self.peek().and_then(|(_, l)| l.strip_prefix("- ")) {
                    items.push(parse_inline(item));
                    self.at += 1;
                }
                self.nodes.push(PageNode::Ul { items });
            } else if let Some(first) = is_ordered_item(line) {
                let mut items = vec![parse_inline(first)];
                self.at += 1;
                while let Some(item) = self.peek().and_then(|(_, l)| is_ordered_item(l)) {
                    items.push(parse_inline(item));
                    self.at += 1;
                }
                self.nodes.push(PageNode::Ol { items });
            } else if stop(line) {
                return;
            } else {
                let mut text = line.trim().to_owned();
                self.at += 1;
                while let Some((_, more)) = self.peek() {
                    if more.trim().is_empty() || starts_block(more) {
                        break;
                    }
                    text.push(' ');
                    text.push_str(more.trim());
                    self.at += 1;
                }
                self.nodes.push(PageNode::P {
                    content: parse_inline(&text),
                });
            }
        }
    }

    fn fence(&mut self, number: usize, line: &str) -> Result<(), Vec<InvalidField>> {
        let length = fence_length(line);
        let info = line[length..].trim();
        let (language, rest) = info.split_once(char::is_whitespace).unwrap_or((info, ""));
        let mut attrs = attributes(rest).ok_or_else(|| bad_line(number))?;
        self.at += 1;
        let mut body: Vec<&str> = Vec::new();
        loop {
            let Some((_, line)) = self.peek() else {
                return Err(problem(texts::md_unclosed(number)));
            };
            self.at += 1;
            if fence_length(line) >= length && line.trim_end().chars().all(|c| c == '`') {
                break;
            }
            body.push(line);
        }
        let block = if language == "terminal" {
            let prompt = take(&mut attrs, "prompt");
            PageBlock::Terminal {
                lines: terminal_lines(&body, prompt.as_deref().unwrap_or("$")),
                prompt,
            }
        } else {
            PageBlock::Code {
                language: if language.is_empty() {
                    "text".to_owned()
                } else {
                    language.to_owned()
                },
                text: body.join("\n"),
                filename: take(&mut attrs, "title"),
            }
        };
        if !attrs.is_empty() {
            return Err(bad_line(number));
        }
        self.push(block);
        Ok(())
    }

    fn callout(&mut self, number: usize, line: &str) -> Result<(), Vec<InvalidField>> {
        let head = line[1..].trim_start();
        let rest = head.strip_prefix("[!").ok_or_else(|| bad_line(number))?;
        let (name, title) = rest.split_once(']').ok_or_else(|| bad_line(number))?;
        let variant = match name {
            "NOTE" => CalloutVariant::Note,
            "WARNING" => CalloutVariant::Warning,
            "SECURITY" => CalloutVariant::Security,
            _ => return Err(bad_line(number)),
        };
        self.at += 1;
        let mut inner: Vec<(usize, &str)> = Vec::new();
        while let Some((n, line)) = self.peek() {
            let Some(text) = line.strip_prefix('>') else {
                break;
            };
            inner.push((n, text.strip_prefix(' ').unwrap_or(text)));
            self.at += 1;
        }
        let mut body = Reader {
            lines: &inner,
            at: 0,
            blocks: Vec::new(),
            nodes: Vec::new(),
        };
        body.nodes_until(|_| false);
        let title = title.trim();
        self.push(PageBlock::Callout {
            variant,
            title: (!title.is_empty()).then(|| unescape(title)),
            nodes: body.nodes,
        });
        Ok(())
    }

    fn table(&mut self, number: usize, line: &str) -> Result<(), Vec<InvalidField>> {
        let header = table_cells(line).ok_or_else(|| bad_line(number))?;
        self.at += 1;
        let rule = self.peek().and_then(|(_, l)| table_cells(l));
        if !rule.is_some_and(|cells| {
            cells.len() == header.len() && cells.iter().all(|c| c.trim_matches('-').is_empty())
        }) {
            return Err(bad_line(number + 1));
        }
        self.at += 1;
        let mut rows = Vec::new();
        while let Some((n, line)) = self.peek() {
            if !line.starts_with('|') {
                break;
            }
            let cells = table_cells(line).ok_or_else(|| bad_line(n))?;
            rows.push(cells.iter().map(|c| parse_inline(c)).collect());
            self.at += 1;
        }
        let caption = self
            .peek()
            .and_then(|(_, l)| l.strip_prefix(": "))
            .map(|caption| unescape(caption.trim()));
        if caption.is_some() {
            self.at += 1;
        }
        self.push(PageBlock::Table {
            header: header.iter().map(|c| parse_inline(c)).collect(),
            rows,
            caption,
        });
        Ok(())
    }

    fn image(&mut self, number: usize, line: &str) -> Result<(), Vec<InvalidField>> {
        let bad = || bad_line(number);
        let rest = line.trim_end().strip_prefix("![").ok_or_else(bad)?;
        let close = find_unescaped(rest, "](").ok_or_else(bad)?;
        let alt = unescape(&rest[..close]);
        let target = rest[close + 2..].strip_suffix(')').ok_or_else(bad)?;
        let (address, caption) = match target.split_once(' ') {
            Some((address, caption)) => {
                let caption = caption.trim();
                let inner = caption
                    .strip_prefix('"')
                    .and_then(|c| c.strip_suffix('"'))
                    .ok_or_else(bad)?;
                (
                    address,
                    Some(inner.replace("\\\"", "\"").replace("\\\\", "\\")),
                )
            }
            None => (target, None),
        };
        let media_id = address
            .strip_prefix("media:")
            .and_then(|id| Uuid::parse_str(id).ok())
            .ok_or_else(bad)?;
        self.at += 1;
        self.push(PageBlock::Image {
            media_id,
            media_url: None,
            alt,
            caption,
        });
        Ok(())
    }

    fn tabs(&mut self, number: usize) -> Result<(), Vec<InvalidField>> {
        self.at += 1;
        let mut depth = 1;
        let mut tabs: Vec<(String, Vec<(usize, &str)>)> = Vec::new();
        loop {
            let Some((n, line)) = self.peek() else {
                return Err(problem(texts::md_unclosed(number)));
            };
            self.at += 1;
            let trimmed = line.trim_end();
            if trimmed == ":::" {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            } else if trimmed.starts_with(":::") {
                depth += 1;
            }
            if depth == 1
                && trimmed != ":::"
                && let Some(label) = trimmed.strip_prefix("@tab")
            {
                tabs.push((label.trim().to_owned(), Vec::new()));
                continue;
            }
            match tabs.last_mut() {
                Some((_, lines)) => lines.push((n, line)),
                None if line.trim().is_empty() => {}
                None => return Err(bad_line(n)),
            }
        }
        let tabs = tabs
            .into_iter()
            .map(|(label, lines)| {
                Ok(PageTab {
                    label,
                    blocks: parse_blocks(&lines)?,
                })
            })
            .collect::<Result<_, Vec<InvalidField>>>()?;
        self.push(PageBlock::Tabs { tabs });
        Ok(())
    }

    fn directive(&mut self, number: usize, line: &str) -> Result<(), Vec<InvalidField>> {
        let bad = || bad_line(number);
        let text = line.trim_end();
        if text == "::break" {
            self.at += 1;
            self.flush();
            return Ok(());
        }
        let rest = &text[2..];
        let (name, attrs) = match rest.split_once('{') {
            Some((name, attrs)) => (name, attrs.strip_suffix('}').ok_or_else(bad)?),
            None => (rest, ""),
        };
        let mut attrs = attributes(attrs).ok_or_else(bad)?;
        let id = |value: Option<String>| value.and_then(|v| Uuid::parse_str(&v).ok());
        let block = match name {
            "lab" => PageBlock::LabLink {
                template_id: take(&mut attrs, "id").ok_or_else(bad)?,
                label: take(&mut attrs, "label"),
                title: None,
            },
            "visual" => PageBlock::Visual {
                visual_id: id(take(&mut attrs, "id")).ok_or_else(bad)?,
                slug: None,
                title: None,
            },
            "quiz" => PageBlock::Quiz {
                lesson_id: id(take(&mut attrs, "lesson")).ok_or_else(bad)?,
                title: None,
                slug: None,
            },
            "video" => {
                let lecture = take(&mut attrs, "lecture");
                let lecture_id = id(lecture.clone());
                if lecture.is_some() && lecture_id.is_none() {
                    return Err(bad());
                }
                PageBlock::Video {
                    lecture_id,
                    url: take(&mut attrs, "url"),
                    embed_url: None,
                }
            }
            other => {
                let name = other.trim_start_matches(':').to_owned();
                return Err(problem(texts::md_unknown_directive(number, name)));
            }
        };
        if !attrs.is_empty() {
            return Err(bad());
        }
        self.at += 1;
        self.push(block);
        Ok(())
    }
}

fn parse_blocks(lines: &[(usize, &str)]) -> Result<Vec<PageBlock>, Vec<InvalidField>> {
    let mut reader = Reader {
        lines,
        at: 0,
        blocks: Vec::new(),
        nodes: Vec::new(),
    };
    while let Some((number, line)) = reader.peek() {
        if line.trim().is_empty() {
            reader.at += 1;
        } else if let Some(text) = line
            .strip_prefix("### ")
            .map(|t| (3, t))
            .or_else(|| line.strip_prefix("## ").map(|t| (2, t)))
        {
            let (level, text) = text;
            let text = text.trim();
            let (text, id) = match text.rfind(" {#") {
                Some(at) if text.ends_with('}') => (
                    text[..at].trim_end(),
                    Some(text[at + 3..text.len() - 1].to_owned()),
                ),
                _ => (text, None),
            };
            reader.at += 1;
            reader.push(PageBlock::Heading {
                level,
                text: text.to_owned(),
                id,
            });
        } else if is_fence(line) {
            reader.fence(number, line)?;
        } else if line.starts_with('>') {
            reader.callout(number, line)?;
        } else if line.starts_with('|') {
            reader.table(number, line)?;
        } else if line.starts_with("![") {
            reader.image(number, line)?;
        } else if line.trim_end() == ":::tabs" {
            reader.tabs(number)?;
        } else if line.starts_with(":::") {
            let name = line.trim().trim_start_matches(':').to_owned();
            return Err(problem(texts::md_unknown_directive(number, name)));
        } else if line.starts_with("::") {
            reader.directive(number, line)?;
        } else if line.starts_with("@tab") {
            return Err(bad_line(number));
        } else {
            reader.nodes_until(|line| {
                starts_block(line) && !line.starts_with("- ") && is_ordered_item(line).is_none()
            });
        }
    }
    reader.flush();
    Ok(reader.blocks)
}

fn terminal_lines(body: &[&str], prompt: &str) -> Vec<TerminalLine> {
    let command_start = format!("{prompt} ");
    let mut lines: Vec<TerminalLine> = Vec::new();
    // True when the next output line starts a new output, not another line of the last one.
    let mut parted = true;
    for line in body {
        if let Some(text) = line
            .strip_prefix(&command_start)
            .or_else(|| (*line == prompt).then_some(""))
        {
            lines.push(TerminalLine {
                kind: TerminalLineKind::Command,
                text: text.to_owned(),
            });
            parted = true;
        } else if let (Some(more), Some(last)) = (
            line.strip_prefix("> ")
                .or_else(|| (*line == ">").then_some("")),
            lines
                .last_mut()
                .filter(|l| l.kind == TerminalLineKind::Command && parted),
        ) {
            last.text.push('\n');
            last.text.push_str(more);
        } else if *line == "\\" {
            parted = true;
        } else {
            let text = line.strip_prefix('\\').unwrap_or(line);
            match lines
                .last_mut()
                .filter(|l| l.kind == TerminalLineKind::Output && !parted)
            {
                Some(last) => {
                    last.text.push('\n');
                    last.text.push_str(text);
                }
                None => lines.push(TerminalLine {
                    kind: TerminalLineKind::Output,
                    text: text.to_owned(),
                }),
            }
            parted = false;
            continue;
        }
        if lines
            .last()
            .is_some_and(|l| l.kind == TerminalLineKind::Command)
        {
            // A `> ` line continues the command; an output line after it starts an output.
            parted = true;
        }
    }
    lines
}

/// The place of the first `needle` in `text` that no backslash escapes.
fn find_unescaped(text: &str, needle: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if text[i..].starts_with(needle) {
            return Some(i);
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(next) = chars.peek().copied()
            && next.is_ascii_punctuation()
        {
            out.push(next);
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Format {
    bold: bool,
    italic: bool,
    code: bool,
    href: Option<String>,
}

fn word_char(c: Option<&char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric())
}

/// The start of the next run of `c` that can close what `length` of them opened. Backticks
/// close with a run of the same length. Two stars close with the first two of a run (what is
/// left opens the next piece); one star closes with the first of an odd run (`***` ends an
/// italic before a bold begins). [`render_inline`] writes an italic with stars only where no
/// star can be inside it.
fn find_run(chars: &[char], from: usize, c: char, length: usize) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i] == '\\' && c != '`' {
            i += 2;
            continue;
        }
        if chars[i] == c {
            let run = chars[i..].iter().take_while(|x| **x == c).count();
            match (c, length) {
                ('*', 2) if run >= 2 => return Some(i),
                ('*', 1) if run % 2 == 1 => return Some(i),
                ('*', _) => {}
                _ if run == length => return Some(i),
                _ => {}
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

fn inline_into(chars: &[char], format: &Format, out: &mut Vec<(String, Format)>) {
    let mut text = String::new();
    let mut i = 0;
    let flush = |text: &mut String, out: &mut Vec<(String, Format)>| {
        if !text.is_empty() {
            out.push((std::mem::take(text), format.clone()));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' if chars.get(i + 1).is_some_and(char::is_ascii_punctuation) => {
                text.push(chars[i + 1]);
                i += 2;
                continue;
            }
            '`' => {
                let run = chars[i..].iter().take_while(|x| **x == '`').count();
                if let Some(end) = find_run(chars, i + run, '`', run) {
                    let mut inner: &[char] = &chars[i + run..end];
                    if inner.len() >= 2
                        && inner.first() == Some(&' ')
                        && inner.last() == Some(&' ')
                        && inner.iter().any(|x| *x != ' ')
                    {
                        inner = &inner[1..inner.len() - 1];
                    }
                    flush(&mut text, out);
                    out.push((
                        inner.iter().collect(),
                        Format {
                            code: true,
                            ..format.clone()
                        },
                    ));
                    i = end + run;
                    continue;
                }
            }
            '*' if chars.get(i + 1) == Some(&'*') => {
                if let Some(end) = find_run(chars, i + 2, '*', 2) {
                    flush(&mut text, out);
                    let inner = Format {
                        bold: true,
                        ..format.clone()
                    };
                    inline_into(&chars[i + 2..end], &inner, out);
                    i = end + 2;
                    continue;
                }
            }
            '*' => {
                if let Some(end) = find_run(chars, i + 1, '*', 1).filter(|end| *end > i + 1) {
                    flush(&mut text, out);
                    let inner = Format {
                        italic: true,
                        ..format.clone()
                    };
                    inline_into(&chars[i + 1..end], &inner, out);
                    i = end + 1;
                    continue;
                }
            }
            '_' if !word_char(i.checked_sub(1).and_then(|p| chars.get(p))) => {
                let mut from = i + 1;
                let mut close = None;
                while let Some(end) = find_run(chars, from, '_', 1) {
                    if !word_char(chars.get(end + 1)) && end > i + 1 {
                        close = Some(end);
                        break;
                    }
                    from = end + 1;
                }
                if let Some(end) = close {
                    flush(&mut text, out);
                    let inner = Format {
                        italic: true,
                        ..format.clone()
                    };
                    inline_into(&chars[i + 1..end], &inner, out);
                    i = end + 1;
                    continue;
                }
            }
            '[' => {
                let rest: String = chars[i + 1..].iter().collect();
                if let Some(label_end) = find_unescaped(&rest, "](")
                    && let Some(href_end) = find_unescaped(&rest[label_end + 2..], ")")
                {
                    let label: Vec<char> = rest[..label_end].chars().collect();
                    let href = unescape(&rest[label_end + 2..label_end + 2 + href_end]);
                    flush(&mut text, out);
                    let inner = Format {
                        href: Some(href),
                        ..format.clone()
                    };
                    inline_into(&label, &inner, out);
                    i += 1 + rest[..label_end + 2 + href_end + 1].chars().count();
                    continue;
                }
            }
            _ => {}
        }
        text.push(c);
        i += 1;
    }
    flush(&mut text, out);
}

fn parse_inline(text: &str) -> Vec<PageInline> {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut pieces: Vec<(String, Format)> = Vec::new();
    inline_into(&chars, &Format::default(), &mut pieces);
    let mut merged: Vec<(String, Format)> = Vec::new();
    for (text, format) in pieces {
        match merged.last_mut() {
            Some((last, f)) if *f == format => last.push_str(&text),
            _ => merged.push((text, format)),
        }
    }
    merged
        .into_iter()
        .map(|(text, format)| {
            if format == Format::default() {
                PageInline::Text(text)
            } else {
                PageInline::Span(PageSpan {
                    text,
                    bold: format.bold,
                    italic: format.italic,
                    code: format.code,
                    href: format.href,
                })
            }
        })
        .collect()
}

fn escape_text(text: &str, table: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']') || (table && c == '|') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// True when the piece is plain text whose character next to an italic neighbour is a letter
/// or digit: `_` would not read as italic there, so the neighbour is written with `*`.
fn word_at(piece: Option<&PageInline>, end: bool) -> bool {
    let Some(PageInline::Text(text)) = piece else {
        return false;
    };
    let c = if end {
        text.chars().next_back()
    } else {
        text.chars().next()
    };
    c.is_some_and(char::is_alphanumeric)
}

/// True for an italic piece that is neither bold nor a link: its marks are the outermost.
fn plain_italic(piece: Option<&PageInline>) -> bool {
    matches!(piece, Some(PageInline::Span(span)) if span.italic && !span.bold && span.href.is_none())
}

fn render_inline(pieces: &[PageInline], table: bool) -> String {
    let mut out = String::new();
    for (i, piece) in pieces.iter().enumerate() {
        let span = match piece {
            PageInline::Text(text) => {
                out.push_str(&escape_text(text, table));
                continue;
            }
            PageInline::Span(span) => span,
        };
        let mut text = if span.code {
            let longest = span
                .text
                .split(|c| c != '`')
                .map(str::len)
                .max()
                .unwrap_or(0);
            let fence = "`".repeat(longest + 1);
            let pad = span.text.starts_with('`')
                || span.text.ends_with('`')
                || (span.text.starts_with(' ') && span.text.ends_with(' '));
            let pad = if pad { " " } else { "" };
            let body = if table {
                span.text.replace('|', "\\|")
            } else {
                span.text.clone()
            };
            format!("{fence}{pad}{body}{pad}{fence}")
        } else {
            escape_text(&span.text, table)
        };
        if span.italic && plain_italic(Some(piece)) {
            // Italic pieces that follow each other (`_so `code` on_`) share one pair of marks:
            // `_so __`code`__ on_` would read as one italic with underscores in it.
            let first = (0..=i)
                .rev()
                .take_while(|at| plain_italic(pieces.get(*at)))
                .last()
                .unwrap_or(i);
            let last = (i..pieces.len())
                .take_while(|at| plain_italic(pieces.get(*at)))
                .last()
                .unwrap_or(i);
            let inside_word = word_at(first.checked_sub(1).and_then(|p| pieces.get(p)), true)
                || word_at(pieces.get(last + 1), false);
            let mark = if inside_word { "*" } else { "_" };
            let open = if i == first { mark } else { "" };
            let close = if i == last { mark } else { "" };
            text = format!("{open}{text}{close}");
        } else if span.italic {
            // Inside bold or a link the neighbours are `*` or brackets, never a letter.
            text = format!("_{text}_");
        }
        if span.bold {
            text = format!("**{text}**");
        }
        if let Some(href) = &span.href {
            let href = href.replace('\\', "\\\\").replace(')', "\\)");
            text = format!("[{text}]({href})");
        }
        out.push_str(&text);
    }
    out
}

/// A paragraph's line: what would start another block at its beginning is escaped.
fn paragraph_line(pieces: &[PageInline]) -> String {
    let line = render_inline(pieces, false);
    let escape = starts_block(&line)
        || line.starts_with('#')
        || line.starts_with(':')
        || line.starts_with('-')
        || line.starts_with('@');
    if escape && !line.starts_with('\\') && !line.starts_with('`') && !line.starts_with('[') {
        let mut chars = line.chars();
        match chars.next() {
            Some(first) if first.is_ascii_punctuation() => format!("\\{line}"),
            // `1. ` at the start of a paragraph: escape the dot.
            _ => line.replacen(". ", "\\. ", 1),
        }
    } else {
        line
    }
}

fn render_nodes(nodes: &[PageNode], prefix: &str, out: &mut String) {
    for (i, node) in nodes.iter().enumerate() {
        if i > 0 {
            let _ = writeln!(out, "{}", prefix.trim_end());
        }
        match node {
            PageNode::P { content } => {
                let _ = writeln!(out, "{prefix}{}", paragraph_line(content));
            }
            PageNode::Ul { items } => {
                for item in items {
                    let _ = writeln!(out, "{prefix}- {}", render_inline(item, false));
                }
            }
            PageNode::Ol { items } => {
                for (n, item) in items.iter().enumerate() {
                    let _ = writeln!(out, "{prefix}{}. {}", n + 1, render_inline(item, false));
                }
            }
        }
    }
}

fn fence_for(text: &str) -> String {
    let longest = text.lines().map(fence_length).max().unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
}

fn render_blocks(blocks: &[PageBlock], out: &mut String) {
    let mut previous_rich = false;
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let rich = matches!(block, PageBlock::RichText { .. });
        if rich && previous_rich {
            out.push_str("::break\n\n");
        }
        previous_rich = rich;
        match block {
            PageBlock::Heading { level, text, id } => {
                let marks = if *level == 3 { "###" } else { "##" };
                match id {
                    Some(id) => {
                        let _ = writeln!(out, "{marks} {text} {{#{id}}}");
                    }
                    None => {
                        let _ = writeln!(out, "{marks} {text}");
                    }
                }
            }
            PageBlock::RichText { nodes } => render_nodes(nodes, "", out),
            PageBlock::Code {
                language,
                text,
                filename,
            } => {
                let fence = fence_for(text);
                let title = filename
                    .as_ref()
                    .map(|name| format!(" title={}", quoted(name)))
                    .unwrap_or_default();
                let _ = writeln!(out, "{fence}{language}{title}\n{text}\n{fence}");
            }
            PageBlock::Terminal { lines, prompt } => {
                let sign = prompt.as_deref().unwrap_or("$");
                let mut body = String::new();
                let mut after_output = false;
                for line in lines {
                    match line.kind {
                        TerminalLineKind::Command => {
                            for (n, part) in line.text.split('\n').enumerate() {
                                let lead = if n == 0 { sign } else { ">" };
                                let _ = writeln!(body, "{lead} {part}");
                            }
                            after_output = false;
                        }
                        TerminalLineKind::Output => {
                            if after_output {
                                body.push_str("\\\n");
                            }
                            for part in line.text.split('\n') {
                                let escape = part.starts_with('\\')
                                    || part == sign
                                    || part.starts_with(&format!("{sign} "))
                                    || part == ">"
                                    || part.starts_with("> ");
                                let lead = if escape { "\\" } else { "" };
                                let _ = writeln!(body, "{lead}{part}");
                            }
                            after_output = true;
                        }
                    }
                }
                let fence = fence_for(&body);
                let attr = prompt
                    .as_ref()
                    .map(|p| format!(" prompt={}", quoted(p)))
                    .unwrap_or_default();
                let _ = writeln!(out, "{fence}terminal{attr}\n{body}{fence}");
            }
            PageBlock::Callout {
                variant,
                title,
                nodes,
            } => {
                let name = variant.as_str().to_ascii_uppercase();
                let title = title
                    .as_ref()
                    .map(|t| format!(" {}", escape_text(t, false)))
                    .unwrap_or_default();
                let _ = writeln!(out, "> [!{name}]{title}");
                render_nodes(nodes, "> ", out);
            }
            PageBlock::Table {
                header,
                rows,
                caption,
            } => {
                let row = |cells: &[Vec<PageInline>]| {
                    let cells: Vec<String> =
                        cells.iter().map(|cell| render_inline(cell, true)).collect();
                    format!("| {} |", cells.join(" | "))
                };
                let _ = writeln!(out, "{}", row(header));
                let _ = writeln!(out, "|{}", "---|".repeat(header.len()));
                for cells in rows {
                    let _ = writeln!(out, "{}", row(cells));
                }
                if let Some(caption) = caption {
                    let _ = writeln!(out, ": {}", escape_text(caption, false));
                }
            }
            PageBlock::Image {
                media_id,
                alt,
                caption,
                ..
            } => {
                let caption = caption
                    .as_ref()
                    .map(|c| format!(" {}", quoted(c)))
                    .unwrap_or_default();
                let _ = writeln!(
                    out,
                    "![{}](media:{media_id}{caption})",
                    escape_text(alt, false)
                );
            }
            PageBlock::Tabs { tabs } => {
                out.push_str(":::tabs\n");
                for tab in tabs {
                    let _ = writeln!(out, "@tab {}", tab.label);
                    render_blocks(&tab.blocks, out);
                }
                out.push_str(":::\n");
            }
            PageBlock::Quiz { lesson_id, .. } => {
                let _ = writeln!(out, "::quiz{{lesson={lesson_id}}}");
            }
            PageBlock::LabLink {
                template_id, label, ..
            } => {
                let label = label
                    .as_ref()
                    .map(|l| format!(" label={}", quoted(l)))
                    .unwrap_or_default();
                let _ = writeln!(out, "::lab{{id={template_id}{label}}}");
            }
            PageBlock::Visual { visual_id, .. } => {
                let _ = writeln!(out, "::visual{{id={visual_id}}}");
            }
            PageBlock::Video {
                lecture_id, url, ..
            } => match (lecture_id, url) {
                (Some(id), _) => {
                    let _ = writeln!(out, "::video{{lecture={id}}}");
                }
                (None, Some(url)) => {
                    let _ = writeln!(out, "::video{{url={}}}", quoted(url));
                }
                (None, None) => {}
            },
            // Blocks of editable pages have no place in a lesson or docs page.
            PageBlock::Hero { .. }
            | PageBlock::TeamMember { .. }
            | PageBlock::Cards { .. }
            | PageBlock::Stats { .. }
            | PageBlock::Cta { .. } => {}
        }
    }
}

/// A file: the front matter (JSON values, which YAML reads as they are), then the blocks.
pub fn render(front: &FrontMatter, blocks: &[PageBlock]) -> String {
    let mut out = String::from("---\n");
    if let Ok(Value::Object(fields)) = serde_json::to_value(front) {
        for key in KEY_ORDER {
            if let Some(value) = fields.get(key) {
                let _ = writeln!(out, "{key}: {value}");
            }
        }
    }
    out.push_str("---\n");
    render_blocks(blocks, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::{ContentRules, clean_content};

    fn rules() -> ContentRules {
        ContentRules {
            video_hosts: vec!["video.example.test".to_owned()],
        }
    }

    fn cleaned(blocks: &Value) -> Vec<PageBlock> {
        let blocks = blocks.as_array().cloned().unwrap_or_default();
        match clean_content("Sarlavha", "", &blocks, &rules()) {
            Ok(content) => content.blocks,
            Err(problems) => panic!("the blocks are valid: {problems:?}"),
        }
    }

    /// Blocks, written out and read back.
    fn round_trip(blocks: Value) {
        let before = cleaned(&blocks);
        let front = FrontMatter {
            title: "Sarlavha".to_owned(),
            ..FrontMatter::default()
        };
        let text = render(&front, &before);
        let document = match parse(&text) {
            Ok(document) => document,
            Err(problems) => panic!("{problems:?}\n{text}"),
        };
        let after = cleaned(&Value::Array(document.blocks));
        assert_eq!(json!(after), json!(before), "\n{text}");
        // And once more: the text itself is stable.
        assert_eq!(render(&front, &after), text);
    }

    /// Code inside an italic sentence: one pair of marks around the whole, as an author writes
    /// it, and the same pieces when read back.
    #[test]
    fn italic_pieces_that_follow_each_other_share_their_marks() {
        let source = "---\ntitle: \"T\"\n---\n_Chiqishdagi `AGE` qiymati boshqacha._\n";
        let document = parse(source).unwrap_or_else(|problems| panic!("{problems:?}"));
        let blocks = cleaned(&Value::Array(document.blocks));
        assert_eq!(
            json!(blocks),
            json!([{"type": "richText", "nodes": [{"kind": "p", "content": [
                {"text": "Chiqishdagi ", "italic": true},
                {"text": "AGE", "italic": true, "code": true},
                {"text": " qiymati boshqacha.", "italic": true}]}]}])
        );
        let front = FrontMatter {
            title: "T".to_owned(),
            ..FrontMatter::default()
        };
        assert_eq!(render(&front, &blocks), source);
    }

    #[test]
    fn every_block_type_survives_the_round_trip() {
        let media = Uuid::now_v7();
        let other = Uuid::now_v7();
        round_trip(json!([
            {"type": "heading", "level": 2, "text": "Kirish: # {belgi}", "id": "kirish"},
            {"type": "heading", "level": 3, "text": "Ikkinchi"}
        ]));
        round_trip(json!([
            {"type": "richText", "nodes": [
                {"kind": "p", "content": ["Oddiy ", {"text": "qalin", "bold": true}, " va ",
                    {"text": "ogʻma", "italic": true}, ", ", {"text": "kubectl get pods", "code": true},
                    ", ", {"text": "havola", "href": "https://kubernetes.io/docs/a_(b)"}, ". soʻz",
                    {"text": "ichida", "italic": true}, "gi ", {"text": "ogʻma", "italic": true},
                    {"text": "qalin", "bold": true}, {"text": "ikkalasi", "bold": true, "italic": true}, "."]},
                {"kind": "ul", "items": [["bir"], [{"text": "ikki", "bold": true, "italic": true}]]},
                {"kind": "ol", "items": [["birinchi"], ["ikkinchi"]]},
                {"kind": "p", "content": ["snake_case, 2 * 3, [qavs], a|b, `tirnoq`, \\ va <b>HTML</b>"]}]},
            {"type": "richText", "nodes": [
                {"kind": "p", "content": [{"text": "Chiqishdagi ", "italic": true},
                    {"text": "AGE", "italic": true, "code": true},
                    {"text": " qiymati boshqacha boʻladi.", "italic": true}]},
                {"kind": "p", "content": ["soʻz", {"text": "ich", "italic": true},
                    {"text": "kod", "italic": true, "code": true}, " va ",
                    {"text": "kod", "italic": true, "code": true},
                    {"text": " oxirida", "italic": true}]}]},
            {"type": "richText", "nodes": [
                {"kind": "p", "content": ["# sarlavha emas"]},
                {"kind": "p", "content": ["- roʻyxat emas"]},
                {"kind": "p", "content": ["1. bu ham"]},
                {"kind": "p", "content": ["> iqtibos emas"]},
                {"kind": "p", "content": ["::direktiva emas"]},
                {"kind": "p", "content": [{"text": "a`b``c", "code": true}, " ",
                    {"text": "kod", "code": true, "bold": true, "href": "/docs/x"}]}]}
        ]));
        round_trip(json!([
            {"type": "code", "language": "yaml", "filename": "policy \"a\".yaml",
             "text": "apiVersion: v1\nkind: Pod\n  spec:\n\tx: 1\n\n"},
            {"type": "code", "language": "text", "text": "```\nichki\n````"},
            {"type": "code", "language": "bash", "text": "  boshida boʻshliq"}
        ]));
        round_trip(json!([
            {"type": "terminal", "lines": [
                {"kind": "command", "text": "kubectl get pods"},
                {"kind": "output", "text": "NAME   READY\nweb    1/1"},
                {"kind": "output", "text": "$ buyruq emas\n> davom emas\n\\ teskari"},
                {"kind": "command", "text": "cat <<EOF\nbir\nEOF"},
                {"kind": "output", "text": ""},
                {"kind": "command", "text": ""}]},
            {"type": "terminal", "prompt": "#", "lines": [{"kind": "command", "text": "id"},
                {"kind": "output", "text": "uid=0(root)"}]}
        ]));
        round_trip(json!([
            {"type": "callout", "variant": "note", "nodes": [{"kind": "p", "content": ["Eslatma"]}]},
            {"type": "callout", "variant": "warning", "title": "Diqqat [!]", "nodes": [
                {"kind": "p", "content": ["Birinchi"]},
                {"kind": "ul", "items": [["a"], ["b"]]},
                {"kind": "p", "content": ["Ikkinchi"]}]},
            {"type": "callout", "variant": "security", "nodes": [
                {"kind": "p", "content": [{"text": "privileged: true", "code": true}]}]}
        ]));
        round_trip(json!([
            {"type": "table", "caption": "Jadval: 1",
             "header": [["Nomi"], [{"text": "Qiymat", "bold": true}]],
             "rows": [[["a|b"], [{"text": "x | y", "code": true}]], [[], ["oxirgi"]]]},
            {"type": "image", "mediaId": media, "alt": "Sxema [1]", "caption": "Izoh \"a\""},
            {"type": "image", "mediaId": media, "alt": "Izohsiz"}
        ]));
        round_trip(json!([
            {"type": "labLink", "templateId": "netpol-default-deny", "label": "Labni \"ochish\""},
            {"type": "labLink", "templateId": "pods"},
            {"type": "visual", "visualId": other},
            {"type": "quiz", "lessonId": other},
            {"type": "video", "lectureId": other},
            {"type": "video", "url": "https://video.example.test/embed/a?b=1"}
        ]));
        round_trip(json!([
            {"type": "tabs", "tabs": [
                {"label": "Linux", "blocks": [
                    {"type": "richText", "nodes": [{"kind": "p", "content": ["Matn"]}]},
                    {"type": "code", "language": "bash", "text": "apt install kubectl"}]},
                {"label": "macOS (brew)", "blocks": [
                    {"type": "heading", "level": 3, "text": "Oʻrnatish"},
                    {"type": "terminal", "lines": [{"kind": "command", "text": "brew install kubectl"}]}]}]},
            {"type": "richText", "nodes": [{"kind": "p", "content": ["Tablardan keyin"]}]}
        ]));
    }

    #[test]
    fn the_front_matter_is_read_and_written_back() {
        let source = "---\nkind: lesson\ncourse: KSB-101\nmodule: 2\nslug: network-policy-asoslari\n\
            locale: uz\ntitle: \"Network Policy: asoslar\"\nsummary: Qisqa\nduration: 12m\nlevel: 2\n\
            goals: [Bir, Ikki]\nsources:\n  - {title: \"Network Policies\", url: \"https://kubernetes.io/docs/concepts/services-networking/network-policies/\"}\n\
            relatedLabs: [netpol-default-deny]\nlastChecked: 2026-12-23\n\
            toolVersions: [{tool: kubectl, version: \"1.36.8\"}]\n---\n## Kirish {#kirish}\nMatn\nikki qatorda.\n";
        let document = parse(source).unwrap_or_else(|p| panic!("{p:?}"));
        let front = &document.front;
        assert_eq!(front.course.as_deref(), Some("KSB-101"));
        assert_eq!((front.module, front.level), (Some(2), Some(2)));
        assert_eq!(front.locale, Some(Locale::Uz));
        assert_eq!(front.title, "Network Policy: asoslar");
        assert_eq!(
            front.duration.as_deref().and_then(parse_duration),
            Some(720)
        );
        assert_eq!(front.last_checked.as_deref(), Some("2026-12-23"));
        assert_eq!(front.tool_versions[0].version, "1.36.8");
        assert_eq!(
            json!(document.blocks),
            json!([
                {"type": "heading", "level": 2, "text": "Kirish", "id": "kirish"},
                {"type": "richText", "nodes": [{"kind": "p", "content": ["Matn ikki qatorda."]}]}
            ])
        );
        let again = parse(&render(front, &cleaned(&json!(document.blocks))))
            .unwrap_or_else(|p| panic!("{p:?}"));
        assert_eq!(again.front, *front);
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("12m"), Some(720));
        assert_eq!(parse_duration("1h30m"), Some(5400));
        assert_eq!(parse_duration("90s"), Some(90));
        assert_eq!(parse_duration("45"), Some(45));
        for bad in ["", "m", "12x", "12m3", "99h"] {
            assert_eq!(parse_duration(bad), None, "{bad}");
        }
        assert_eq!(format_duration(720), "12m");
        assert_eq!(format_duration(90), "90s");
    }

    fn message(source: &str) -> String {
        match parse(source) {
            Ok(document) => panic!("refused: {document:?}"),
            Err(problems) => {
                assert_eq!(problems[0].field, "/source");
                problems[0].message.render(Locale::En)
            }
        }
    }

    #[test]
    fn errors_name_their_line() {
        let head = "---\ntitle: T\n---\n";
        assert!(message("## no front matter").contains("front matter"));
        assert!(message("---\ntitle: T\nextra: 1\n---\n").contains("extra"));
        assert!(message("---\ntitle: T\nduration: soon\n---\n").contains("12m"));
        assert_eq!(
            message(&format!("{head}Matn\n\n::youtube{{id=abc}}\n")),
            "Line 6: there is no directive “youtube”."
        );
        assert_eq!(
            message(&format!("{head}:::columns\n:::\n")),
            "Line 4: there is no directive “columns”."
        );
        assert_eq!(
            message(&format!("{head}```bash\nls\n")),
            "The block that starts at line 4 is not closed."
        );
        assert_eq!(
            message(&format!("{head}:::tabs\n@tab A\nx\n")),
            "The block that starts at line 4 is not closed."
        );
        assert_eq!(
            message(&format!("{head}::visual{{id=not-an-id}}\n")),
            "Line 4 could not be read."
        );
        assert_eq!(
            message(&format!("{head}| a | b |\n| c |\n")),
            "Line 5 could not be read."
        );
        assert_eq!(
            message(&format!("{head}:::tabs\nmatn\n@tab A\n:::\n")),
            "Line 5 could not be read."
        );
    }

    #[test]
    fn html_stays_text_and_nested_tabs_reach_the_check() {
        let source = "---\ntitle: T\n---\n<script>alert(1)</script> <b>x</b>\n";
        let document = parse(source).unwrap_or_else(|p| panic!("{p:?}"));
        assert_eq!(
            json!(document.blocks),
            json!([{"type": "richText", "nodes": [
                {"kind": "p", "content": ["<script>alert(1)</script> <b>x</b>"]}]}])
        );
        let nested = "---\ntitle: T\n---\n:::tabs\n@tab A\n:::tabs\n@tab B\nx\n@tab C\ny\n:::\n@tab D\nz\n:::\n";
        let document = parse(nested).unwrap_or_else(|p| panic!("{p:?}"));
        let Err(problems) = clean_content("T", "", &document.blocks, &rules()) else {
            panic!("nested tabs are refused")
        };
        assert_eq!(problems[0].field, "/blocks/0/tabs/0/blocks/0/type");
    }
}
