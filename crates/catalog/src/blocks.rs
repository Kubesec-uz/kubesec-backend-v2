//! The blocks every text of the site is made of (step 20, D-227; step 21, D-241), and the check
//! every saved text passes.
//!
//! A text is a list of blocks, each a JSON object tagged by `type`. Text is text: there is no
//! HTML field and nothing here is ever rendered as markup. Formatting is the "safe subset" of
//! [`PageSpan`]: bold, italic, inline code and links, inside paragraphs, lists, callouts and
//! table cells.
//!
//! There is one set of blocks and two places that take a part of it ([`BlockSet`]): the editable
//! pages (About) take the step 20 types, lessons and docs take the "reading" types.
//!
//! [`clean_page`] and [`clean_content`] read what an author sent as loose JSON and answer either
//! the typed text or every problem they found, each with the JSON pointer of the value
//! (`/blocks/2/href`). A field or block type they do not know is a problem, not something to
//! skip.

use std::collections::HashSet;

use platform::error::InvalidField;
use platform::text::Msg;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::{DocBlock, Inline, is_safe_href, slug_from};
use crate::texts;

/// Most blocks on a page.
pub const BLOCKS_MAX: usize = 200;
/// Longest page title.
pub const TITLE_MAX: usize = 200;
/// Longest meta description.
pub const DESCRIPTION_MAX: usize = 300;
/// Most nodes (paragraphs and lists) in one rich text block, and most items in one list.
const NODES_MAX: usize = 100;
/// Most pieces of text in one paragraph or list item.
const INLINES_MAX: usize = 200;
/// Longest piece of text.
const INLINE_MAX: usize = 2000;
/// Longest link target.
const HREF_MAX: usize = 2000;
/// Longest alternative text of an image.
const ALT_MAX: usize = 300;
/// Most blocks of a lesson or docs page, the blocks inside tabs included.
pub const CONTENT_BLOCKS_MAX: usize = 300;
/// Largest lesson or docs page in one language, as the JSON of its blocks.
pub const CONTENT_BYTES_MAX: usize = 400 * 1024;
/// Longest summary of a lesson or docs page.
pub const SUMMARY_MAX: usize = 600;
/// Longest code listing.
const CODE_MAX: usize = 20_000;
/// Longest line of a terminal block.
const TERMINAL_LINE_MAX: usize = 2000;
/// The languages a code block may name.
pub const CODE_LANGUAGES: [&str; 14] = [
    "bash",
    "sh",
    "yaml",
    "json",
    "hcl",
    "dockerfile",
    "go",
    "python",
    "rust",
    "sql",
    "ini",
    "toml",
    "diff",
    "text",
];

/// Which blocks a text may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockSet {
    /// An editable page (About): `hero`, `heading`, `richText`, `image`, `teamMember`, `cards`,
    /// `stats`, `cta`.
    Page,
    /// A lesson or docs page: `heading` (with its anchor), `richText`, `code`, `terminal`,
    /// `callout`, `image`, `table`, `tabs`, `quiz`, `labLink`, `visual`, `video`.
    Reading,
    /// Inside a tab: the reading blocks without `tabs`.
    Tab,
}

platform::string_enum! {
    /// What a callout says.
    pub enum CalloutVariant {
        /// Worth knowing.
        Note = "note",
        /// Something that goes wrong easily.
        Warning = "warning",
        /// A security matter.
        Security = "security",
    }
}

platform::string_enum! {
    /// What a line of a terminal block is.
    pub enum TerminalLineKind {
        /// Typed by the reader; shown after the prompt.
        Command = "command",
        /// Printed by the command.
        Output = "output",
    }
}

/// A line of a terminal block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TerminalLine {
    /// Command or output.
    pub kind: TerminalLineKind,
    /// The text (at most 2000 characters), spaces and line breaks kept.
    pub text: String,
}

/// One tab of a `tabs` block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageTab {
    /// What the tab is called (1 to 60 characters).
    pub label: String,
    /// The blocks under the tab: any reading block except `tabs`.
    #[schema(no_recursion)]
    pub blocks: Vec<PageBlock>,
}

/// A piece of text with formatting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageSpan {
    /// The text (1 to 2000 characters), shown as text.
    pub text: String,
    /// Bold.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    /// Italic.
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    /// Inline code.
    #[serde(default, skip_serializing_if = "is_false")]
    pub code: bool,
    /// Link target: `https://`, `http://`, `mailto:`, a path on the site or `#anchor`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

// serde's `skip_serializing_if` passes a reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// Text inside a paragraph or list item: plain, or with formatting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum PageInline {
    /// Plain text (1 to 2000 characters).
    Text(String),
    /// Text with formatting or a link.
    Span(PageSpan),
}

/// A paragraph or a list of a rich text block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PageNode {
    /// Paragraph.
    P {
        /// Its text (1 to 200 pieces).
        content: Vec<PageInline>,
    },
    /// Bulleted list.
    Ul {
        /// Items (1 to 100), each a line of text.
        items: Vec<Vec<PageInline>>,
    },
    /// Numbered list.
    Ol {
        /// Items (1 to 100), each a line of text.
        items: Vec<Vec<PageInline>>,
    },
}

/// A link of a team member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageLink {
    /// Link text (1 to 60 characters).
    pub label: String,
    /// Target, as [`PageSpan::href`].
    pub href: String,
}

/// One card of a `cards` block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageCard {
    /// Title (1 to 120 characters).
    pub title: String,
    /// Text (1 to 600 characters).
    pub text: String,
}

/// One number of a `stats` block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageStat {
    /// The number as shown, such as `50+` (1 to 20 characters).
    pub value: String,
    /// What it counts (1 to 80 characters).
    pub label: String,
}

/// A block of a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PageBlock {
    /// The top of the page.
    Hero {
        /// Small line above the title (at most 80 characters).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        eyebrow: Option<String>,
        /// Title (1 to 200 characters).
        title: String,
        /// Lead paragraph (at most 600 characters).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead: Option<String>,
    },
    /// A section heading.
    Heading {
        /// 2 or 3.
        #[schema(minimum = 2, maximum = 3)]
        level: u8,
        /// Text (1 to 200 characters).
        text: String,
        /// Anchor of the heading in a lesson or docs page (`^[a-z0-9][a-z0-9-]{0,79}$`, unique
        /// in the text). Made from the text when absent, and kept once set, so that links to the
        /// heading survive a change of its text. Editable pages have none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Paragraphs and lists.
    RichText {
        /// The nodes in order (1 to 100).
        nodes: Vec<PageNode>,
    },
    /// An uploaded image.
    #[serde(rename_all = "camelCase")]
    Image {
        /// Id of the upload (`POST /api/v1/admin/media`).
        media_id: Uuid,
        /// Where the image is served. Answers carry it; it is ignored when sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        media_url: Option<String>,
        /// Alternative text in the page's language (1 to 300 characters).
        alt: String,
        /// Caption (at most 300 characters).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
    },
    /// A person of the team.
    #[serde(rename_all = "camelCase")]
    TeamMember {
        /// Name (1 to 120 characters).
        name: String,
        /// Role (1 to 160 characters).
        role: String,
        /// About the person (at most 1000 characters).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bio: Option<String>,
        /// Id of the uploaded photo.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photo_media_id: Option<Uuid>,
        /// Where the photo is served. Answers carry it; it is ignored when sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photo_url: Option<String>,
        /// Alternative text of the photo (1 to 300 characters); required with a photo.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photo_alt: Option<String>,
        /// Links (at most 5).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        links: Vec<PageLink>,
    },
    /// A row of cards.
    Cards {
        /// Title above the cards (at most 200 characters).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// The cards (1 to 12).
        items: Vec<PageCard>,
    },
    /// A row of numbers.
    Stats {
        /// The numbers (1 to 6).
        items: Vec<PageStat>,
    },
    /// A code listing (lessons and docs).
    Code {
        /// One of `bash, sh, yaml, json, hcl, dockerfile, go, python, rust, sql, ini, toml, diff,
        /// text`.
        language: String,
        /// The code (1 to 20000 characters). Line breaks and indentation are kept as sent.
        text: String,
        /// File name shown above the listing (at most 120 characters).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filename: Option<String>,
    },
    /// What a terminal shows: commands and their output (lessons and docs).
    Terminal {
        /// The lines in order (1 to 200).
        lines: Vec<TerminalLine>,
        /// The prompt before a command (at most 20 characters; `$` when absent).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
    },
    /// A highlighted note (lessons and docs).
    Callout {
        /// `note`, `warning` or `security`.
        variant: CalloutVariant,
        /// Title (at most 120 characters).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// Paragraphs and lists, as in `richText` (1 to 100).
        nodes: Vec<PageNode>,
    },
    /// A table (lessons and docs).
    Table {
        /// The header cells (1 to 12).
        header: Vec<Vec<PageInline>>,
        /// The rows (1 to 200), each with as many cells as the header.
        rows: Vec<Vec<Vec<PageInline>>>,
        /// Caption (at most 300 characters).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
    },
    /// Blocks side by side under tabs, such as one command per operating system (lessons and
    /// docs).
    Tabs {
        /// The tabs (2 to 8).
        tabs: Vec<PageTab>,
    },
    /// A quiz of the same course (lessons and docs).
    #[serde(rename_all = "camelCase")]
    Quiz {
        /// Id of the quiz lesson.
        lesson_id: Uuid,
        /// The quiz's title. Answers to readers carry it; it is ignored when sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// The quiz lesson's slug. Answers to readers carry it; it is ignored when sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slug: Option<String>,
    },
    /// A link to a lab (lessons and docs).
    #[serde(rename_all = "camelCase")]
    LabLink {
        /// Id of the lab template.
        template_id: String,
        /// Text of the link (at most 120 characters); the lab's title when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// The lab's title. Answers to readers carry it; it is ignored when sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// A visual lesson shown inside the text (lessons and docs).
    #[serde(rename_all = "camelCase")]
    Visual {
        /// Id of the visual lesson.
        visual_id: Uuid,
        /// Its slug. Answers to readers carry it; it is ignored when sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slug: Option<String>,
        /// Its title. Answers to readers carry it; it is ignored when sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// A video: the recording of a live lesson, or a video at an allowed host (lessons and
    /// docs). Exactly one of `lectureId` and `url`.
    #[serde(rename_all = "camelCase")]
    Video {
        /// Id of a live lesson that has a recording.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lecture_id: Option<Uuid>,
        /// `https://` address at one of the server's allowed video hosts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        /// The address the player loads. Answers to readers carry it; it is ignored when sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        embed_url: Option<String>,
    },
    /// A call to action.
    #[serde(rename_all = "camelCase")]
    Cta {
        /// Title (1 to 200 characters).
        title: String,
        /// Text (at most 600 characters).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Text of the button (1 to 60 characters).
        button_label: String,
        /// Target of the button, as [`PageSpan::href`].
        href: String,
    },
}

/// Where an uploaded image is served (`GET /api/v1/media/{id}`), as a path on the API's origin.
pub fn media_url(id: Uuid) -> String {
    format!("/api/v1/media/{id}")
}

/// Writes the addresses of the images next to their ids (`mediaUrl`, `photoUrl`).
pub fn with_media_urls(mut blocks: Vec<PageBlock>) -> Vec<PageBlock> {
    for block in &mut blocks {
        match block {
            PageBlock::Image {
                media_id,
                media_url: url,
                ..
            } => *url = Some(media_url(*media_id)),
            PageBlock::TeamMember {
                photo_media_id,
                photo_url,
                ..
            } => *photo_url = photo_media_id.map(media_url),
            PageBlock::Tabs { tabs } => {
                for tab in tabs {
                    tab.blocks = with_media_urls(std::mem::take(&mut tab.blocks));
                }
            }
            _ => {}
        }
    }
    blocks
}

/// A page that passed [`clean_page`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanPage {
    /// Title.
    pub title: String,
    /// Meta description; may be empty.
    pub description: String,
    /// Blocks, without image addresses.
    pub blocks: Vec<PageBlock>,
    /// The images the blocks name, each with the JSON pointer of its id.
    pub media: Vec<(String, Uuid)>,
}

/// Checks a page an administrator sent: trims the texts, removes control characters, refuses
/// unknown fields and block types, unsafe links and texts of the wrong length. The problems carry
/// JSON pointers into the body (`/blocks/0/title`).
pub fn clean_page(
    title: &str,
    description: &str,
    blocks: &[Value],
) -> Result<CleanPage, Vec<InvalidField>> {
    let mut check = Check::default();
    let title = clean(title);
    if title.is_empty() || title.chars().count() > TITLE_MAX {
        check.length("/title", 1, TITLE_MAX);
    }
    let description = clean(description);
    if description.chars().count() > DESCRIPTION_MAX {
        check.too_long("/description", DESCRIPTION_MAX);
    }
    if blocks.len() > BLOCKS_MAX {
        check.add(
            "/blocks",
            "length",
            platform::texts::at_most_items(BLOCKS_MAX),
        );
    }
    let blocks: Vec<PageBlock> = blocks
        .iter()
        .take(BLOCKS_MAX)
        .enumerate()
        .filter_map(|(i, value)| check.block(value, &format!("/blocks/{i}"), BlockSet::Page))
        .collect();
    if !check.problems.is_empty() {
        return Err(check.problems);
    }
    Ok(CleanPage {
        title,
        description,
        blocks,
        media: check.media,
    })
}

/// A text as it is stored: no control characters (a line break or tab becomes a space), no
/// space around it.
fn clean(text: &str) -> String {
    clean_inline(text).trim().to_owned()
}

/// A piece of a paragraph: as [`clean`], but the spaces at its ends stay (they separate it from
/// its neighbours).
fn clean_inline(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\n' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// A key as a JSON pointer segment (RFC 6901).
fn segment(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[derive(Debug, Default)]
struct Check {
    problems: Vec<InvalidField>,
    media: Vec<(String, Uuid)>,
    /// Hosts a `video` block's `url` may name.
    video_hosts: Vec<String>,
    /// Blocks read so far, the ones inside tabs included.
    count: usize,
    /// Lessons and docs: pieces of text with the same formatting that follow each other become
    /// one, and a line of text has no space at its ends (what Markdown can say, D-247).
    normalize: bool,
}

type Object = Map<String, Value>;

impl Check {
    fn add(&mut self, at: &str, code: &str, message: Msg) {
        self.problems.push(InvalidField::new(at, code, message));
    }

    fn length(&mut self, at: &str, min: usize, max: usize) {
        self.add(at, "length", platform::texts::length_between(min, max));
    }

    fn too_long(&mut self, at: &str, max: usize) {
        self.add(at, "length", platform::texts::at_most_chars(max));
    }

    fn wrong_type(&mut self, at: &str) {
        self.add(at, "type", texts::page_wrong_type());
    }

    fn required(&mut self, at: &str) {
        self.add(at, "required", texts::page_field_required());
    }

    fn object<'a>(&mut self, value: &'a Value, at: &str) -> Option<&'a Object> {
        let object = value.as_object();
        if object.is_none() {
            self.wrong_type(at);
        }
        object
    }

    /// Refuses every key of `object` that is not in `known`.
    fn only(&mut self, object: &Object, at: &str, known: &[&str]) {
        for key in object.keys() {
            if !known.contains(&key.as_str()) {
                let at = format!("{at}/{}", segment(key));
                self.add(&at, "unknown", texts::page_unknown_field());
            }
        }
    }

    /// The string under `key`; `None` when it is absent or `null`.
    fn string<'a>(&mut self, object: &'a Object, at: &str, key: &str) -> Option<&'a str> {
        match object.get(key) {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text),
            Some(_) => {
                self.wrong_type(&format!("{at}/{key}"));
                None
            }
        }
    }

    /// The name under `key` that says what an object is (`type`, `kind`).
    fn tag<'a>(&mut self, object: &'a Object, at: &str, key: &str) -> Option<&'a str> {
        let at_key = format!("{at}/{key}");
        match object.get(key) {
            Some(Value::String(tag)) => Some(tag),
            None | Some(Value::Null) => {
                self.required(&at_key);
                None
            }
            Some(_) => {
                self.wrong_type(&at_key);
                None
            }
        }
    }

    /// A text of 1 to `max` characters.
    fn text(&mut self, object: &Object, at: &str, key: &str, max: usize) -> String {
        let at_key = format!("{at}/{key}");
        match object.get(key) {
            Some(Value::String(text)) => {
                let text = clean(text);
                if text.is_empty() || text.chars().count() > max {
                    self.length(&at_key, 1, max);
                }
                text
            }
            None | Some(Value::Null) => {
                self.required(&at_key);
                String::new()
            }
            Some(_) => {
                self.wrong_type(&at_key);
                String::new()
            }
        }
    }

    /// A text of at most `max` characters; absent, `null` and empty are all "none".
    fn optional(&mut self, object: &Object, at: &str, key: &str, max: usize) -> Option<String> {
        let text = clean(self.string(object, at, key)?);
        if text.chars().count() > max {
            self.too_long(&format!("{at}/{key}"), max);
        }
        (!text.is_empty()).then_some(text)
    }

    fn flag(&mut self, object: &Object, at: &str, key: &str) -> bool {
        match object.get(key) {
            None | Some(Value::Null) => false,
            Some(Value::Bool(flag)) => *flag,
            Some(_) => {
                self.wrong_type(&format!("{at}/{key}"));
                false
            }
        }
    }

    /// A link target; `None` when it is absent.
    fn href(&mut self, object: &Object, at: &str, key: &str) -> Option<String> {
        let href = self.string(object, at, key)?.trim();
        if href.chars().count() > HREF_MAX || !is_safe_href(href) {
            self.add(&format!("{at}/{key}"), "href", texts::href_format());
        }
        Some(href.to_owned())
    }

    fn required_href(&mut self, object: &Object, at: &str, key: &str) -> String {
        if matches!(object.get(key), None | Some(Value::Null)) {
            self.required(&format!("{at}/{key}"));
        }
        self.href(object, at, key).unwrap_or_default()
    }

    /// The id of an uploaded image; `None` when it is absent.
    fn media(&mut self, object: &Object, at: &str, key: &str) -> Option<Uuid> {
        let at_key = format!("{at}/{key}");
        let id = match Uuid::parse_str(self.string(object, at, key)?) {
            Ok(id) => id,
            Err(_) => {
                self.wrong_type(&at_key);
                return None;
            }
        };
        self.media.push((at_key, id));
        Some(id)
    }

    /// The list under `key` with `min` to `max` items; empty when it is not one.
    fn list<'a>(
        &mut self,
        object: &'a Object,
        at: &str,
        key: &str,
        (min, max): (usize, usize),
    ) -> &'a [Value] {
        let at_key = format!("{at}/{key}");
        let items: &[Value] = match object.get(key) {
            None | Some(Value::Null) => &[],
            Some(Value::Array(items)) => items,
            Some(_) => {
                self.wrong_type(&at_key);
                return &[];
            }
        };
        if items.len() < min {
            self.add(&at_key, "length", texts::page_at_least_one());
        }
        if items.len() > max {
            self.add(&at_key, "length", platform::texts::at_most_items(max));
            return &[];
        }
        items
    }

    fn block(&mut self, value: &Value, at: &str, set: BlockSet) -> Option<PageBlock> {
        let object = self.object(value, at)?;
        let kind = self.tag(object, at, "type")?;
        self.count += 1;
        let page = set == BlockSet::Page;
        let known = match kind {
            "heading" | "richText" | "image" => true,
            "hero" | "teamMember" | "cards" | "stats" | "cta" => page,
            "tabs" => set == BlockSet::Reading,
            "code" | "terminal" | "callout" | "table" | "quiz" | "labLink" | "visual" | "video" => {
                !page
            }
            _ => false,
        };
        if !known {
            // `tabs` inside a tab is a kind there is, in a place it may not be.
            let message = if kind == "tabs" && set == BlockSet::Tab {
                texts::content_nested_tabs()
            } else {
                texts::page_unknown_kind()
            };
            self.add(&format!("{at}/type"), "unknown", message);
            return None;
        }
        let block = match kind {
            "code" | "terminal" | "callout" | "table" | "tabs" | "quiz" | "labLink" | "visual"
            | "video" => self.reading_block(kind, object, at),
            "hero" => {
                self.only(object, at, &["type", "eyebrow", "title", "lead"]);
                PageBlock::Hero {
                    eyebrow: self.optional(object, at, "eyebrow", 80),
                    title: self.text(object, at, "title", 200),
                    lead: self.optional(object, at, "lead", 600),
                }
            }
            "heading" => {
                let fields: &[&str] = if page {
                    &["type", "level", "text"]
                } else {
                    &["type", "level", "text", "id"]
                };
                self.only(object, at, fields);
                let id = if page {
                    None
                } else {
                    self.string(object, at, "id")
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned)
                };
                if id.as_deref().is_some_and(|id| !is_anchor(id)) {
                    self.add(
                        &format!("{at}/id"),
                        "format",
                        texts::content_anchor_format(),
                    );
                }
                PageBlock::Heading {
                    level: self.heading_level(object, at),
                    text: self.text(object, at, "text", 200),
                    id,
                }
            }
            "richText" => {
                self.only(object, at, &["type", "nodes"]);
                let at_nodes = format!("{at}/nodes");
                let nodes = self.list(object, at, "nodes", (1, NODES_MAX));
                PageBlock::RichText {
                    nodes: nodes
                        .iter()
                        .enumerate()
                        .filter_map(|(i, node)| self.node(node, &format!("{at_nodes}/{i}")))
                        .collect(),
                }
            }
            "image" => {
                self.only(
                    object,
                    at,
                    &["type", "mediaId", "mediaUrl", "alt", "caption"],
                );
                let media_id = self.media(object, at, "mediaId");
                if matches!(object.get("mediaId"), None | Some(Value::Null)) {
                    self.required(&format!("{at}/mediaId"));
                }
                PageBlock::Image {
                    media_id: media_id.unwrap_or_default(),
                    media_url: None,
                    alt: self.text(object, at, "alt", ALT_MAX),
                    caption: self.optional(object, at, "caption", 300),
                }
            }
            "teamMember" => self.team_member(object, at),
            "cards" => {
                self.only(object, at, &["type", "title", "items"]);
                let at_items = format!("{at}/items");
                let items = self.list(object, at, "items", (1, 12));
                PageBlock::Cards {
                    title: self.optional(object, at, "title", 200),
                    items: items
                        .iter()
                        .enumerate()
                        .filter_map(|(i, item)| {
                            let at = format!("{at_items}/{i}");
                            let item = self.object(item, &at)?;
                            self.only(item, &at, &["title", "text"]);
                            Some(PageCard {
                                title: self.text(item, &at, "title", 120),
                                text: self.text(item, &at, "text", 600),
                            })
                        })
                        .collect(),
                }
            }
            "stats" => {
                self.only(object, at, &["type", "items"]);
                let at_items = format!("{at}/items");
                let items = self.list(object, at, "items", (1, 6));
                PageBlock::Stats {
                    items: items
                        .iter()
                        .enumerate()
                        .filter_map(|(i, item)| {
                            let at = format!("{at_items}/{i}");
                            let item = self.object(item, &at)?;
                            self.only(item, &at, &["value", "label"]);
                            Some(PageStat {
                                value: self.text(item, &at, "value", 20),
                                label: self.text(item, &at, "label", 80),
                            })
                        })
                        .collect(),
                }
            }
            "cta" => {
                self.only(
                    object,
                    at,
                    &["type", "title", "text", "buttonLabel", "href"],
                );
                PageBlock::Cta {
                    title: self.text(object, at, "title", 200),
                    text: self.optional(object, at, "text", 600),
                    button_label: self.text(object, at, "buttonLabel", 60),
                    href: self.required_href(object, at, "href"),
                }
            }
            _ => {
                self.add(&format!("{at}/type"), "unknown", texts::page_unknown_kind());
                return None;
            }
        };
        Some(block)
    }

    /// A block of the reading set that editable pages do not have.
    fn reading_block(&mut self, kind: &str, object: &Object, at: &str) -> PageBlock {
        match kind {
            "code" => {
                self.only(object, at, &["type", "language", "text", "filename"]);
                let language = self.text(object, at, "language", 20);
                if matches!(object.get("language"), Some(Value::String(_)))
                    && !CODE_LANGUAGES.contains(&language.as_str())
                {
                    let at = format!("{at}/language");
                    self.add(&at, "unknown", texts::content_code_language());
                }
                PageBlock::Code {
                    language,
                    text: self.code(object, at, "text", (1, CODE_MAX)),
                    filename: self.optional(object, at, "filename", 120),
                }
            }
            "terminal" => {
                self.only(object, at, &["type", "lines", "prompt"]);
                let at_lines = format!("{at}/lines");
                let lines = self.list(object, at, "lines", (1, 200));
                PageBlock::Terminal {
                    lines: lines
                        .iter()
                        .enumerate()
                        .filter_map(|(i, line)| {
                            let at = format!("{at_lines}/{i}");
                            let line = self.object(line, &at)?;
                            self.only(line, &at, &["kind", "text"]);
                            let kind = match self.tag(line, &at, "kind")? {
                                "command" => TerminalLineKind::Command,
                                "output" => TerminalLineKind::Output,
                                _ => {
                                    let at = format!("{at}/kind");
                                    self.add(&at, "unknown", texts::page_unknown_kind());
                                    return None;
                                }
                            };
                            Some(TerminalLine {
                                kind,
                                text: self.code(line, &at, "text", (0, TERMINAL_LINE_MAX)),
                            })
                        })
                        .collect(),
                    prompt: self.optional(object, at, "prompt", 20),
                }
            }
            "callout" => {
                self.only(object, at, &["type", "variant", "title", "nodes"]);
                let variant = match self.tag(object, at, "variant") {
                    Some("note") | None => CalloutVariant::Note,
                    Some("warning") => CalloutVariant::Warning,
                    Some("security") => CalloutVariant::Security,
                    Some(_) => {
                        let at = format!("{at}/variant");
                        self.add(&at, "unknown", texts::page_unknown_kind());
                        CalloutVariant::Note
                    }
                };
                let at_nodes = format!("{at}/nodes");
                let nodes = self.list(object, at, "nodes", (1, NODES_MAX));
                PageBlock::Callout {
                    variant,
                    title: self.optional(object, at, "title", 120),
                    nodes: nodes
                        .iter()
                        .enumerate()
                        .filter_map(|(i, node)| self.node(node, &format!("{at_nodes}/{i}")))
                        .collect(),
                }
            }
            "table" => self.table(object, at),
            "tabs" => {
                self.only(object, at, &["type", "tabs"]);
                let at_tabs = format!("{at}/tabs");
                let tabs = self.list(object, at, "tabs", (2, 8));
                if tabs.len() == 1 {
                    self.add(&at_tabs, "length", texts::content_tabs_count());
                }
                PageBlock::Tabs {
                    tabs: tabs
                        .iter()
                        .enumerate()
                        .filter_map(|(i, tab)| {
                            let at = format!("{at_tabs}/{i}");
                            let tab = self.object(tab, &at)?;
                            self.only(tab, &at, &["label", "blocks"]);
                            let at_blocks = format!("{at}/blocks");
                            let blocks = self.list(tab, &at, "blocks", (1, 50));
                            Some(PageTab {
                                label: self.text(tab, &at, "label", 60),
                                blocks: blocks
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, block)| {
                                        let at = format!("{at_blocks}/{i}");
                                        self.block(block, &at, BlockSet::Tab)
                                    })
                                    .collect(),
                            })
                        })
                        .collect(),
                }
            }
            "quiz" => {
                self.only(object, at, &["type", "lessonId", "title", "slug"]);
                PageBlock::Quiz {
                    lesson_id: self.id(object, at, "lessonId").unwrap_or_default(),
                    title: None,
                    slug: None,
                }
            }
            "labLink" => {
                self.only(object, at, &["type", "templateId", "label", "title"]);
                let template_id = self.text(object, at, "templateId", 80);
                if !template_id.is_empty() && !crate::domain::is_slug(&template_id) {
                    let at = format!("{at}/templateId");
                    self.add(&at, "format", texts::content_template_format());
                }
                PageBlock::LabLink {
                    template_id,
                    label: self.optional(object, at, "label", 120),
                    title: None,
                }
            }
            "visual" => {
                self.only(object, at, &["type", "visualId", "slug", "title"]);
                PageBlock::Visual {
                    visual_id: self.id(object, at, "visualId").unwrap_or_default(),
                    slug: None,
                    title: None,
                }
            }
            _ => {
                self.only(object, at, &["type", "lectureId", "url", "embedUrl"]);
                let present = |key| !matches!(object.get(key), None | Some(Value::Null));
                let (lecture, url) = (present("lectureId"), present("url"));
                if lecture == url {
                    self.add(at, "video", texts::content_video_one_source());
                }
                let lecture_id = if lecture {
                    self.id(object, at, "lectureId")
                } else {
                    None
                };
                let url = self
                    .string(object, at, "url")
                    .map(|url| url.trim().to_owned());
                if let Some(url) = &url
                    && !self.video_url_allowed(url)
                {
                    self.add(&format!("{at}/url"), "href", texts::content_video_host());
                }
                PageBlock::Video {
                    lecture_id,
                    url,
                    embed_url: None,
                }
            }
        }
    }

    fn video_url_allowed(&self, url: &str) -> bool {
        url.chars().count() <= HREF_MAX
            && video_host(url).is_some_and(|host| self.video_hosts.contains(&host))
    }

    fn table(&mut self, object: &Object, at: &str) -> PageBlock {
        self.only(object, at, &["type", "header", "rows", "caption"]);
        let at_header = format!("{at}/header");
        let header: Vec<Vec<PageInline>> = self
            .list(object, at, "header", (1, 12))
            .iter()
            .enumerate()
            .map(|(i, cell)| self.cell(cell, &format!("{at_header}/{i}")))
            .collect();
        let at_rows = format!("{at}/rows");
        let rows = self.list(object, at, "rows", (1, 200));
        let rows = rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let at = format!("{at_rows}/{i}");
                let Value::Array(cells) = row else {
                    self.wrong_type(&at);
                    return Vec::new();
                };
                if cells.len() != header.len() && !header.is_empty() {
                    self.add(&at, "length", texts::content_table_row(header.len()));
                    return Vec::new();
                }
                cells
                    .iter()
                    .enumerate()
                    .map(|(j, cell)| self.cell(cell, &format!("{at}/{j}")))
                    .collect()
            })
            .collect();
        PageBlock::Table {
            header,
            rows,
            caption: self.optional(object, at, "caption", 300),
        }
    }

    /// A table cell: as the text of a paragraph, and it may be empty.
    fn cell(&mut self, value: &Value, at: &str) -> Vec<PageInline> {
        match value {
            Value::Array(pieces) if pieces.is_empty() => Vec::new(),
            other => self.inlines(other, at),
        }
    }

    /// Code or terminal text of `min` to `max` characters: line breaks, tabs and spaces stay
    /// as they are; other control characters go.
    fn code(&mut self, object: &Object, at: &str, key: &str, (min, max): (usize, usize)) -> String {
        let at_key = format!("{at}/{key}");
        match object.get(key) {
            Some(Value::String(text)) => {
                let text = clean_code(text);
                let length = text.chars().count();
                if length < min || length > max {
                    if min == 0 {
                        self.too_long(&at_key, max);
                    } else {
                        self.length(&at_key, min, max);
                    }
                }
                text
            }
            None | Some(Value::Null) => {
                self.required(&at_key);
                String::new()
            }
            Some(_) => {
                self.wrong_type(&at_key);
                String::new()
            }
        }
    }

    /// A required id.
    fn id(&mut self, object: &Object, at: &str, key: &str) -> Option<Uuid> {
        let at_key = format!("{at}/{key}");
        match object.get(key) {
            Some(Value::String(text)) => match Uuid::parse_str(text) {
                Ok(id) => Some(id),
                Err(_) => {
                    self.wrong_type(&at_key);
                    None
                }
            },
            None | Some(Value::Null) => {
                self.required(&at_key);
                None
            }
            Some(_) => {
                self.wrong_type(&at_key);
                None
            }
        }
    }

    fn heading_level(&mut self, object: &Object, at: &str) -> u8 {
        match object.get("level").and_then(Value::as_u64) {
            Some(2) => 2,
            Some(3) => 3,
            _ => {
                let at = format!("{at}/level");
                self.add(&at, "range", texts::page_heading_level());
                2
            }
        }
    }

    fn team_member(&mut self, object: &Object, at: &str) -> PageBlock {
        self.only(
            object,
            at,
            &[
                "type",
                "name",
                "role",
                "bio",
                "photoMediaId",
                "photoUrl",
                "photoAlt",
                "links",
            ],
        );
        let photo_media_id = self.media(object, at, "photoMediaId");
        let photo_alt = self.optional(object, at, "photoAlt", ALT_MAX);
        if photo_media_id.is_some() && photo_alt.is_none() {
            self.required(&format!("{at}/photoAlt"));
        }
        let at_links = format!("{at}/links");
        let links = self.list(object, at, "links", (0, 5));
        PageBlock::TeamMember {
            name: self.text(object, at, "name", 120),
            role: self.text(object, at, "role", 160),
            bio: self.optional(object, at, "bio", 1000),
            photo_media_id,
            photo_url: None,
            photo_alt,
            links: links
                .iter()
                .enumerate()
                .filter_map(|(i, link)| {
                    let at = format!("{at_links}/{i}");
                    let link = self.object(link, &at)?;
                    self.only(link, &at, &["label", "href"]);
                    Some(PageLink {
                        label: self.text(link, &at, "label", 60),
                        href: self.required_href(link, &at, "href"),
                    })
                })
                .collect(),
        }
    }

    fn node(&mut self, value: &Value, at: &str) -> Option<PageNode> {
        let object = self.object(value, at)?;
        let kind = self.tag(object, at, "kind")?;
        match kind {
            "p" => {
                self.only(object, at, &["kind", "content"]);
                let content = object.get("content").unwrap_or(&Value::Null);
                Some(PageNode::P {
                    content: self.inlines(content, &format!("{at}/content")),
                })
            }
            "ul" | "ol" => {
                self.only(object, at, &["kind", "items"]);
                let at_items = format!("{at}/items");
                let items: Vec<Vec<PageInline>> = self
                    .list(object, at, "items", (1, NODES_MAX))
                    .iter()
                    .enumerate()
                    .map(|(i, item)| self.inlines(item, &format!("{at_items}/{i}")))
                    .collect();
                Some(if kind == "ul" {
                    PageNode::Ul { items }
                } else {
                    PageNode::Ol { items }
                })
            }
            _ => {
                self.add(&format!("{at}/kind"), "unknown", texts::page_unknown_kind());
                None
            }
        }
    }

    /// The text of a paragraph or list item: 1 to [`INLINES_MAX`] pieces.
    fn inlines(&mut self, value: &Value, at: &str) -> Vec<PageInline> {
        let pieces = match value {
            Value::Null => {
                self.required(at);
                return Vec::new();
            }
            Value::Array(pieces) => pieces,
            _ => {
                self.wrong_type(at);
                return Vec::new();
            }
        };
        if pieces.is_empty() {
            self.add(at, "length", texts::page_at_least_one());
        }
        if pieces.len() > INLINES_MAX {
            self.add(at, "length", platform::texts::at_most_items(INLINES_MAX));
            return Vec::new();
        }
        let line: Vec<PageInline> = pieces
            .iter()
            .enumerate()
            .filter_map(|(i, piece)| self.inline(piece, &format!("{at}/{i}")))
            .collect();
        if !self.normalize {
            return line;
        }
        let line = normalized(line);
        if line.is_empty() && !pieces.is_empty() && self.problems.is_empty() {
            self.add(at, "length", texts::page_at_least_one());
        }
        line
    }

    fn inline(&mut self, value: &Value, at: &str) -> Option<PageInline> {
        match value {
            Value::String(text) => {
                let text = clean_inline(text);
                self.inline_length(&text, at);
                Some(PageInline::Text(text))
            }
            Value::Object(object) => {
                self.only(object, at, &["text", "bold", "italic", "code", "href"]);
                let at_text = format!("{at}/text");
                let text = match object.get("text") {
                    Some(Value::String(text)) => clean_inline(text),
                    None | Some(Value::Null) => {
                        self.required(&at_text);
                        return None;
                    }
                    Some(_) => {
                        self.wrong_type(&at_text);
                        return None;
                    }
                };
                self.inline_length(&text, &at_text);
                Some(PageInline::Span(PageSpan {
                    text,
                    bold: self.flag(object, at, "bold"),
                    italic: self.flag(object, at, "italic"),
                    code: self.flag(object, at, "code"),
                    href: self.href(object, at, "href"),
                }))
            }
            _ => {
                self.wrong_type(at);
                None
            }
        }
    }

    fn inline_length(&mut self, text: &str, at: &str) {
        if text.is_empty() || text.chars().count() > INLINE_MAX {
            self.length(at, 1, INLINE_MAX);
        }
    }
}

fn inline_parts(piece: &mut PageInline) -> (&mut String, (bool, bool, bool, Option<String>)) {
    match piece {
        PageInline::Text(text) => (text, (false, false, false, None)),
        PageInline::Span(span) => {
            let format = (span.bold, span.italic, span.code, span.href.clone());
            (&mut span.text, format)
        }
    }
}

/// A line of text as Markdown can say it: neighbours with the same formatting are one piece, a
/// span without formatting is plain text, and the line has no space at its ends.
fn normalized(line: Vec<PageInline>) -> Vec<PageInline> {
    let mut out: Vec<PageInline> = Vec::new();
    for mut piece in line {
        let (text, format) = inline_parts(&mut piece);
        let text = std::mem::take(text);
        match out.last_mut().map(inline_parts) {
            Some((last, same)) if same == format => last.push_str(&text),
            _ => out.push(match format {
                (false, false, false, None) => PageInline::Text(text),
                (bold, italic, code, href) => PageInline::Span(PageSpan {
                    text,
                    bold,
                    italic,
                    code,
                    href,
                }),
            }),
        }
    }
    while let Some(first) = out.first_mut() {
        let (text, _) = inline_parts(first);
        *text = text.trim_start().to_owned();
        if !text.is_empty() {
            break;
        }
        out.remove(0);
    }
    while let Some(last) = out.last_mut() {
        let (text, _) = inline_parts(last);
        *text = text.trim_end().to_owned();
        if !text.is_empty() {
            break;
        }
        out.pop();
    }
    out
}

/// Code as it is stored: every character but the control characters, of which only the line
/// break and the tab stay. Nothing is trimmed or folded.
fn clean_code(text: &str) -> String {
    text.chars()
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
        .collect()
}

/// True for the anchor of a heading.
pub fn is_anchor(id: &str) -> bool {
    let mut bytes = id.bytes();
    id.len() <= 80
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The host of an `https://` address without credentials, in lower case; `None` for anything
/// else.
pub fn video_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let valid = !authority.is_empty()
        && authority
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    (valid
        && !url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\'))
    .then(|| authority.to_ascii_lowercase())
}

/// What the check of a lesson or docs page depends on outside the text itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContentRules {
    /// The hosts a `video` block's `url` may name (`KUBESEC_CONTENT_VIDEO_HOSTS`), lower case.
    /// Empty: only `lectureId` is accepted.
    pub video_hosts: Vec<String>,
}

/// A lesson or docs page that passed [`clean_content`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanContent {
    /// Title.
    pub title: String,
    /// Summary; may be empty.
    pub summary: String,
    /// Blocks, every heading with its anchor, without the fields only answers carry.
    pub blocks: Vec<PageBlock>,
}

/// Checks a lesson or docs page an author sent, as [`clean_page`] checks a page, with the
/// reading blocks: code and terminal text keep their line breaks, every heading gets an anchor
/// that is unique in the text, a table's rows are as long as its header, tabs hold no tabs, a
/// video has exactly one source.
pub fn clean_content(
    title: &str,
    summary: &str,
    blocks: &[Value],
    rules: &ContentRules,
) -> Result<CleanContent, Vec<InvalidField>> {
    let mut check = Check {
        video_hosts: rules.video_hosts.clone(),
        normalize: true,
        ..Check::default()
    };
    let title = clean(title);
    if title.is_empty() || title.chars().count() > TITLE_MAX {
        check.length("/title", 1, TITLE_MAX);
    }
    let summary = clean(summary);
    if summary.chars().count() > SUMMARY_MAX {
        check.too_long("/summary", SUMMARY_MAX);
    }
    let too_many = |check: &mut Check| {
        check.add(
            "/blocks",
            "length",
            platform::texts::at_most_items(CONTENT_BLOCKS_MAX),
        );
    };
    if blocks.len() > CONTENT_BLOCKS_MAX {
        too_many(&mut check);
        return Err(check.problems);
    }
    let mut blocks: Vec<PageBlock> = blocks
        .iter()
        .enumerate()
        .filter_map(|(i, value)| check.block(value, &format!("/blocks/{i}"), BlockSet::Reading))
        .collect();
    if check.count > CONTENT_BLOCKS_MAX {
        too_many(&mut check);
    }
    let mut taken = HashSet::new();
    claim_anchors(&blocks, "/blocks", &mut taken, &mut check);
    make_anchors(&mut blocks, &mut taken);
    if check.problems.is_empty()
        && serde_json::to_vec(&blocks).is_ok_and(|json| json.len() > CONTENT_BYTES_MAX)
    {
        check.add(
            "/blocks",
            "size",
            texts::content_too_large(CONTENT_BYTES_MAX / 1024),
        );
    }
    if !check.problems.is_empty() {
        return Err(check.problems);
    }
    Ok(CleanContent {
        title,
        summary,
        blocks,
    })
}

/// Notes the anchors the author set; one that is used twice is a problem where it comes again.
fn claim_anchors(blocks: &[PageBlock], at: &str, taken: &mut HashSet<String>, check: &mut Check) {
    for (i, block) in blocks.iter().enumerate() {
        match block {
            PageBlock::Heading { id: Some(id), .. } if !taken.insert(id.clone()) => {
                let at = format!("{at}/{i}/id");
                check.add(&at, "duplicate", texts::content_anchor_taken());
            }
            PageBlock::Tabs { tabs } => {
                for (t, tab) in tabs.iter().enumerate() {
                    let at = format!("{at}/{i}/tabs/{t}/blocks");
                    claim_anchors(&tab.blocks, &at, taken, check);
                }
            }
            _ => {}
        }
    }
}

/// Gives every heading without an anchor one made from its text (`section` for a text with no
/// Latin letters or digits), with `-2`, `-3`, … when it is taken.
fn make_anchors(blocks: &mut [PageBlock], taken: &mut HashSet<String>) {
    for block in blocks {
        match block {
            PageBlock::Heading { id, text, .. } if id.is_none() => {
                let mut base = slug_from(text).unwrap_or_else(|| "section".to_owned());
                base.truncate(70);
                let base = base.trim_end_matches('-').to_owned();
                let mut anchor = base.clone();
                let mut n = 1;
                while !taken.insert(anchor.clone()) {
                    n += 1;
                    anchor = format!("{base}-{n}");
                }
                *id = Some(anchor);
            }
            PageBlock::Tabs { tabs } => {
                for tab in tabs {
                    make_anchors(&mut tab.blocks, taken);
                }
            }
            _ => {}
        }
    }
}

/// What a block points at outside its text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Reference {
    /// An uploaded image.
    Media(Uuid),
    /// A quiz lesson.
    Quiz(Uuid),
    /// A lab template.
    Lab(String),
    /// A visual lesson.
    Visual(Uuid),
    /// A live lesson with a recording.
    Lecture(Uuid),
}

/// Everything the blocks point at, each with the JSON pointer of the field that names it.
pub fn references(blocks: &[PageBlock]) -> Vec<(String, Reference)> {
    fn walk(blocks: &[PageBlock], at: &str, found: &mut Vec<(String, Reference)>) {
        for (i, block) in blocks.iter().enumerate() {
            let at = format!("{at}/{i}");
            match block {
                PageBlock::Image { media_id, .. } => {
                    found.push((format!("{at}/mediaId"), Reference::Media(*media_id)));
                }
                PageBlock::TeamMember {
                    photo_media_id: Some(id),
                    ..
                } => found.push((format!("{at}/photoMediaId"), Reference::Media(*id))),
                PageBlock::Quiz { lesson_id, .. } => {
                    found.push((format!("{at}/lessonId"), Reference::Quiz(*lesson_id)));
                }
                PageBlock::LabLink { template_id, .. } => {
                    found.push((
                        format!("{at}/templateId"),
                        Reference::Lab(template_id.clone()),
                    ));
                }
                PageBlock::Visual { visual_id, .. } => {
                    found.push((format!("{at}/visualId"), Reference::Visual(*visual_id)));
                }
                PageBlock::Video {
                    lecture_id: Some(id),
                    ..
                } => found.push((format!("{at}/lectureId"), Reference::Lecture(*id))),
                PageBlock::Tabs { tabs } => {
                    for (t, tab) in tabs.iter().enumerate() {
                        walk(&tab.blocks, &format!("{at}/tabs/{t}/blocks"), found);
                    }
                }
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    walk(blocks, "/blocks", &mut found);
    found
}

fn inline_text(pieces: &[PageInline], out: &mut String) {
    for piece in pieces {
        out.push_str(match piece {
            PageInline::Text(text) => text,
            PageInline::Span(span) => &span.text,
        });
    }
    out.push('\n');
}

fn nodes_text(nodes: &[PageNode], out: &mut String) {
    for node in nodes {
        match node {
            PageNode::P { content } => inline_text(content, out),
            PageNode::Ul { items } | PageNode::Ol { items } => {
                for item in items {
                    inline_text(item, out);
                }
            }
        }
    }
}

/// The words of the blocks, one piece a line: what the search indexes and the reading time
/// counts.
pub fn plain_text(blocks: &[PageBlock]) -> String {
    fn walk(blocks: &[PageBlock], out: &mut String) {
        let line = |out: &mut String, text: &str| {
            out.push_str(text);
            out.push('\n');
        };
        for block in blocks {
            match block {
                PageBlock::Hero { title, lead, .. } => {
                    line(out, title);
                    line(out, lead.as_deref().unwrap_or_default());
                }
                PageBlock::Heading { text, .. } | PageBlock::Code { text, .. } => line(out, text),
                PageBlock::RichText { nodes } => nodes_text(nodes, out),
                PageBlock::Image { alt, caption, .. } => {
                    line(out, alt);
                    line(out, caption.as_deref().unwrap_or_default());
                }
                PageBlock::Terminal { lines, .. } => {
                    for l in lines {
                        line(out, &l.text);
                    }
                }
                PageBlock::Callout { title, nodes, .. } => {
                    line(out, title.as_deref().unwrap_or_default());
                    nodes_text(nodes, out);
                }
                PageBlock::Table {
                    header,
                    rows,
                    caption,
                } => {
                    for cell in header.iter().chain(rows.iter().flatten()) {
                        inline_text(cell, out);
                    }
                    line(out, caption.as_deref().unwrap_or_default());
                }
                PageBlock::Tabs { tabs } => {
                    for tab in tabs {
                        line(out, &tab.label);
                        walk(&tab.blocks, out);
                    }
                }
                PageBlock::LabLink { label, .. } => {
                    line(out, label.as_deref().unwrap_or_default());
                }
                _ => {}
            }
        }
    }
    let mut out = String::new();
    walk(blocks, &mut out);
    out
}

/// Seconds it takes to read `plain` at 200 words a minute (at least one minute for any text).
pub fn reading_seconds(plain: &str) -> i32 {
    let words = plain.split_whitespace().count();
    if words == 0 {
        return 0;
    }
    i32::try_from(words.div_ceil(200) * 60).unwrap_or(i32::MAX)
}

fn old_inlines(pieces: &[PageInline]) -> Vec<Inline> {
    pieces
        .iter()
        .map(|piece| match piece {
            PageInline::Text(text) => Inline::Text(text.clone()),
            PageInline::Span(span) => match &span.href {
                Some(href) => Inline::Link {
                    text: span.text.clone(),
                    href: href.clone(),
                },
                None if span.code => Inline::Code {
                    code: span.text.clone(),
                },
                None => Inline::Text(span.text.clone()),
            },
        })
        .collect()
}

fn old_nodes(nodes: &[PageNode], out: &mut Vec<Vec<Inline>>) {
    for node in nodes {
        match node {
            PageNode::P { content } => out.push(old_inlines(content)),
            PageNode::Ul { items } | PageNode::Ol { items } => {
                for item in items {
                    let mut line = vec![Inline::Text("• ".to_owned())];
                    line.extend(old_inlines(item));
                    out.push(line);
                }
            }
        }
    }
}

/// The blocks as the web app read them before step 21 (`h2`, `p`, `code`, `callout`), for the
/// answers that keep their old shape until the app reads the new one (D-240). What the old shape
/// cannot say (images, quizzes, lab links, visuals, videos) is left out.
pub fn legacy_blocks(blocks: &[PageBlock]) -> Vec<DocBlock> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            PageBlock::Heading { text, id, .. } => out.push(DocBlock::H2 {
                id: id.clone().unwrap_or_default(),
                text: text.clone(),
            }),
            PageBlock::RichText { nodes } => {
                let mut paragraphs = Vec::new();
                old_nodes(nodes, &mut paragraphs);
                out.extend(
                    paragraphs
                        .into_iter()
                        .map(|content| DocBlock::P { content }),
                );
            }
            PageBlock::Code { text, .. } => out.push(DocBlock::Code { text: text.clone() }),
            PageBlock::Terminal { lines, prompt } => {
                let prompt = prompt.as_deref().unwrap_or("$");
                let text: Vec<String> = lines
                    .iter()
                    .map(|line| match line.kind {
                        TerminalLineKind::Command => format!("{prompt} {}", line.text),
                        TerminalLineKind::Output => line.text.clone(),
                    })
                    .collect();
                out.push(DocBlock::Code {
                    text: text.join("\n"),
                });
            }
            PageBlock::Callout { title, nodes, .. } => {
                let mut paragraphs = Vec::new();
                old_nodes(nodes, &mut paragraphs);
                let mut content: Vec<Inline> = Vec::new();
                if let Some(title) = title {
                    content.push(Inline::Text(format!("{title}: ")));
                }
                for (i, paragraph) in paragraphs.into_iter().enumerate() {
                    if i > 0 {
                        content.push(Inline::Text(" ".to_owned()));
                    }
                    content.extend(paragraph);
                }
                out.push(DocBlock::Callout { content });
            }
            PageBlock::Table { header, rows, .. } => {
                for row in std::iter::once(header).chain(rows) {
                    let mut content = Vec::new();
                    for (i, cell) in row.iter().enumerate() {
                        if i > 0 {
                            content.push(Inline::Text(" | ".to_owned()));
                        }
                        content.extend(old_inlines(cell));
                    }
                    out.push(DocBlock::P { content });
                }
            }
            PageBlock::Tabs { tabs } => {
                for tab in tabs {
                    out.push(DocBlock::P {
                        content: vec![Inline::Text(tab.label.clone())],
                    });
                    out.extend(legacy_blocks(&tab.blocks));
                }
            }
            _ => {}
        }
    }
    out
}

fn new_inlines(pieces: &[Inline]) -> Vec<PageInline> {
    pieces
        .iter()
        .map(|piece| match piece {
            Inline::Text(text) => PageInline::Text(text.clone()),
            Inline::Code { code } => PageInline::Span(PageSpan {
                text: code.clone(),
                bold: false,
                italic: false,
                code: true,
                href: None,
            }),
            Inline::Link { text, href } => PageInline::Span(PageSpan {
                text: text.clone(),
                bold: false,
                italic: false,
                code: false,
                href: Some(href.clone()),
            }),
        })
        .collect()
}

/// Blocks of the old shape as the new ones, as migration `0004_content.sql` converts them: what
/// the old lesson editor sends is stored through this (D-240).
pub fn from_legacy_blocks(blocks: &[DocBlock]) -> Vec<PageBlock> {
    blocks
        .iter()
        .map(|block| match block {
            DocBlock::H2 { id, text } => PageBlock::Heading {
                level: 2,
                text: text.clone(),
                id: Some(id.clone()),
            },
            DocBlock::P { content } => PageBlock::RichText {
                nodes: vec![PageNode::P {
                    content: new_inlines(content),
                }],
            },
            DocBlock::Code { text } => PageBlock::Code {
                language: "text".to_owned(),
                text: text.clone(),
                filename: None,
            },
            DocBlock::Callout { content } => PageBlock::Callout {
                variant: CalloutVariant::Note,
                title: None,
                nodes: vec![PageNode::P {
                    content: new_inlines(content),
                }],
            },
        })
        .collect()
}

/// Largest upload: 2 MiB.
pub const IMAGE_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Most pixels along one side of an image.
pub const IMAGE_MAX_SIDE: u32 = 4000;

platform::string_enum! {
    /// The image types a page may show. No SVG (it can carry scripts) and no GIF.
    pub enum ImageKind {
        /// PNG.
        Png = "image/png",
        /// JPEG.
        Jpeg = "image/jpeg",
        /// WebP.
        Webp = "image/webp",
    }
}

impl ImageKind {
    /// The type a file is, by its first bytes. What the sender calls it does not count.
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            Some(Self::Webp)
        } else {
            None
        }
    }

    /// Width and height in pixels, read from the file's header; `None` when it has none that
    /// can be read.
    pub fn dimensions(self, bytes: &[u8]) -> Option<(u32, u32)> {
        match self {
            Self::Png => png_dimensions(bytes),
            Self::Jpeg => jpeg_dimensions(bytes),
            Self::Webp => webp_dimensions(bytes),
        }
    }
}

fn be16(bytes: &[u8], at: usize) -> Option<u32> {
    let pair = bytes.get(at..at + 2)?;
    Some(u32::from(u16::from_be_bytes([pair[0], pair[1]])))
}

fn le(bytes: &[u8], at: usize, length: usize) -> Option<u32> {
    let part = bytes.get(at..at + length)?;
    Some(
        part.iter()
            .rev()
            .fold(0, |value, byte| (value << 8) | u32::from(*byte)),
    )
}

/// The `IHDR` chunk comes first: width and height at bytes 16 and 20, big-endian.
fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let side = |at| Some((be16(bytes, at)? << 16) | be16(bytes, at + 2)?);
    Some((side(16)?, side(20)?))
}

/// Walks the segments to the first start-of-frame marker, which holds height and width.
fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        at += 2;
        match marker {
            // Fill bytes before a marker.
            0xff => at -= 1,
            // Markers without a length.
            0x01 | 0xd0..=0xd8 => {}
            // End of image, or the scan starts: no frame header was found.
            0xd9 | 0xda => return None,
            // Start of frame (not DHT 0xc4, JPG 0xc8, DAC 0xcc).
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                return Some((be16(bytes, at + 5)?, be16(bytes, at + 3)?));
            }
            _ => at += usize::try_from(be16(bytes, at)?).ok()?,
        }
    }
}

/// The first chunk after `RIFF....WEBP` is `VP8 ` (lossy), `VP8L` (lossless) or `VP8X` (extended).
fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    match bytes.get(12..16)? {
        b"VP8 " => {
            if bytes.get(23..26)? != [0x9d, 0x01, 0x2a] {
                return None;
            }
            Some((le(bytes, 26, 2)? & 0x3fff, le(bytes, 28, 2)? & 0x3fff))
        }
        b"VP8L" => {
            if *bytes.get(20)? != 0x2f {
                return None;
            }
            let bits = le(bytes, 21, 4)?;
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        b"VP8X" => Some((le(bytes, 24, 3)? + 1, le(bytes, 27, 3)? + 1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn problems(blocks: Value) -> Vec<(String, String)> {
        let blocks = blocks.as_array().cloned().unwrap_or_default();
        let mut found: Vec<(String, String)> = match clean_page("Sarlavha", "", &blocks) {
            Ok(_) => Vec::new(),
            Err(problems) => problems.into_iter().map(|p| (p.field, p.code)).collect(),
        };
        found.sort();
        found
    }

    fn problem(at: &str, code: &str) -> Vec<(String, String)> {
        vec![(at.to_owned(), code.to_owned())]
    }

    #[test]
    fn every_block_type_is_read_and_written_the_same() {
        let media = Uuid::now_v7();
        let blocks = json!([
            {"type": "hero", "eyebrow": "// biz", "title": "Sarlavha", "lead": "Matn"},
            {"type": "heading", "level": 3, "text": "Jamoa"},
            {"type": "richText", "nodes": [
                {"kind": "p", "content": ["Oddiy ", {"text": "qalin", "bold": true},
                    {"text": "havola", "href": "https://kubesec.uz/x"}]},
                {"kind": "ul", "items": [["bir"], [{"text": "kod", "code": true}]]},
                {"kind": "ol", "items": [[{"text": "ogʻma", "italic": true}]]}]},
            {"type": "image", "mediaId": media, "alt": "Tavsif", "caption": "Izoh"},
            {"type": "teamMember", "name": "[ISM]", "role": "[LAVOZIM]", "bio": "Bio",
             "photoMediaId": media, "photoAlt": "Surat",
             "links": [{"label": "Sayt", "href": "/about"}]},
            {"type": "cards", "title": "Qadriyatlar", "items": [{"title": "A", "text": "B"}]},
            {"type": "stats", "items": [{"value": "50+", "label": "lab"}]},
            {"type": "cta", "title": "Boshlang", "text": "Matn", "buttonLabel": "Kirish",
             "href": "mailto:a@example.com"}
        ]);
        let Ok(page) = clean_page(
            " Sarlavha ",
            " Tavsif\n",
            blocks.as_array().unwrap_or(&vec![]),
        ) else {
            panic!("the page is valid")
        };
        assert_eq!(
            (page.title.as_str(), page.description.as_str()),
            ("Sarlavha", "Tavsif")
        );
        assert_eq!(json!(page.blocks), blocks);
        assert_eq!(
            page.media,
            [
                ("/blocks/3/mediaId".to_owned(), media),
                ("/blocks/4/photoMediaId".to_owned(), media)
            ]
        );
        let back: Vec<PageBlock> = serde_json::from_value(blocks).unwrap_or_default();
        assert_eq!(back, page.blocks);
    }

    #[test]
    fn texts_are_trimmed_and_lose_control_characters() {
        let blocks = [
            json!({"type": "hero", "title": "  Bir\u{0}\u{7} ikki\n uch\u{9b} ", "lead": "  ", "eyebrow": null}),
            json!({"type": "richText", "nodes": [{"kind": "p", "content": ["chap ", {"text": " oʻng\u{1b}"}]}]}),
        ];
        let Ok(page) = clean_page("T", "", &blocks) else {
            panic!("the page is valid")
        };
        assert_eq!(
            json!(page.blocks),
            json!([
                {"type": "hero", "title": "Bir ikki  uch"},
                {"type": "richText", "nodes": [{"kind": "p", "content": ["chap ", {"text": " oʻng"}]}]}
            ])
        );
    }

    #[test]
    fn markup_stays_text() {
        let script = "<script>alert(1)</script><b onclick=x>y</b>";
        let blocks = [json!({"type": "hero", "title": script})];
        let Ok(page) = clean_page("T", "", &blocks) else {
            panic!("the page is valid")
        };
        assert_eq!(json!(page.blocks)[0]["title"], script);
    }

    #[test]
    fn unknown_fields_and_kinds_are_refused_where_they_are() {
        assert_eq!(
            problems(json!([{"type": "iframe", "src": "https://example.com"}])),
            problem("/blocks/0/type", "unknown")
        );
        assert_eq!(
            problems(json!([{"type": "hero", "title": "T", "style": "color:red"}])),
            problem("/blocks/0/style", "unknown")
        );
        assert_eq!(
            problems(json!([{"type": "hero", "title": "T", "html": "<b>x</b>"}])),
            problem("/blocks/0/html", "unknown")
        );
        assert_eq!(
            problems(json!([{"type": "hero", "title": "T"}, {"title": "T"}, 7])),
            [
                ("/blocks/1/type".to_owned(), "required".to_owned()),
                ("/blocks/2".to_owned(), "type".to_owned())
            ]
        );
        assert_eq!(
            problems(json!([{"type": "richText", "nodes": [{"kind": "table", "rows": []}]}])),
            problem("/blocks/0/nodes/0/kind", "unknown")
        );
        assert_eq!(
            problems(json!([{"type": "richText", "nodes": [
                {"kind": "p", "content": [{"text": "x", "onclick": "x()", "a/b": 1}]}]}])),
            [
                (
                    "/blocks/0/nodes/0/content/0/a~1b".to_owned(),
                    "unknown".to_owned()
                ),
                (
                    "/blocks/0/nodes/0/content/0/onclick".to_owned(),
                    "unknown".to_owned()
                )
            ]
        );
        assert_eq!(
            problems(
                json!([{"type": "cards", "items": [{"title": "A", "text": "B", "icon": "x"}]}])
            ),
            problem("/blocks/0/items/0/icon", "unknown")
        );
    }

    #[test]
    fn only_safe_links_pass() {
        let cta =
            |href: &str| json!([{"type": "cta", "title": "T", "buttonLabel": "B", "href": href}]);
        for href in [
            "https://kubesec.uz",
            "http://x.uz/a",
            "mailto:a@b.uz",
            "#contact",
            "/uz/courses",
        ] {
            assert_eq!(problems(cta(href)), [], "{href}");
        }
        for href in [
            "javascript:alert(1)",
            " JavaScript:alert(1)",
            "data:text/html,<script>",
            "vbscript:x",
            "//evil.example",
            "/\\evil.example",
            "https://a.uz/\u{0}",
            "courses",
            "",
        ] {
            assert_eq!(
                problems(cta(href)),
                problem("/blocks/0/href", "href"),
                "{href:?}"
            );
        }
        assert_eq!(
            problems(json!([{"type": "cta", "title": "T", "buttonLabel": "B"}])),
            problem("/blocks/0/href", "required")
        );
        assert_eq!(
            problems(json!([{"type": "richText", "nodes": [
                {"kind": "ul", "items": [[{"text": "x", "href": "javascript:alert(1)"}]]}]}])),
            problem("/blocks/0/nodes/0/items/0/0/href", "href")
        );
        assert_eq!(
            problems(json!([{"type": "teamMember", "name": "N", "role": "R",
                "links": [{"label": "L", "href": "javascript:x"}]}])),
            problem("/blocks/0/links/0/href", "href")
        );
    }

    #[test]
    fn images_need_alternative_text() {
        let id = Uuid::now_v7();
        assert_eq!(
            problems(json!([{"type": "image", "mediaId": id}])),
            problem("/blocks/0/alt", "required")
        );
        assert_eq!(
            problems(json!([{"type": "image", "mediaId": id, "alt": "  "}])),
            problem("/blocks/0/alt", "length")
        );
        assert_eq!(
            problems(json!([{"type": "image", "alt": "A"}])),
            problem("/blocks/0/mediaId", "required")
        );
        assert_eq!(
            problems(json!([{"type": "image", "mediaId": "../x", "alt": "A"}])),
            problem("/blocks/0/mediaId", "type")
        );
        assert_eq!(
            problems(json!([{"type": "teamMember", "name": "N", "role": "R", "photoMediaId": id}])),
            problem("/blocks/0/photoAlt", "required")
        );
        // The address is the server's to write: one that is sent is dropped.
        let sent = [
            json!({"type": "image", "mediaId": id, "alt": "A", "mediaUrl": "https://evil.example/x.png"}),
        ];
        let Ok(page) = clean_page("T", "", &sent) else {
            panic!("the page is valid")
        };
        assert_eq!(
            json!(page.blocks),
            json!([{"type": "image", "mediaId": id, "alt": "A"}])
        );
        let shown = json!(with_media_urls(page.blocks));
        assert_eq!(shown[0]["mediaUrl"], format!("/api/v1/media/{id}"));
    }

    #[test]
    fn lengths_and_counts_are_limited() {
        assert_eq!(
            problems(json!([{"type": "hero", "title": "x".repeat(201)}])),
            problem("/blocks/0/title", "length")
        );
        assert_eq!(
            problems(json!([{"type": "hero", "title": 5}])),
            problem("/blocks/0/title", "type")
        );
        assert_eq!(
            problems(json!([{"type": "heading", "level": 1, "text": "T"}])),
            problem("/blocks/0/level", "range")
        );
        assert_eq!(
            problems(json!([{"type": "cards", "items": []}])),
            problem("/blocks/0/items", "length")
        );
        let stat = json!({"value": "1", "label": "L"});
        assert_eq!(
            problems(json!([{"type": "stats", "items": vec![stat; 7]}])),
            problem("/blocks/0/items", "length")
        );
        assert_eq!(
            problems(json!([{"type": "richText", "nodes": [{"kind": "p", "content": []}]}])),
            problem("/blocks/0/nodes/0/content", "length")
        );
        assert_eq!(
            problems(json!([{"type": "richText", "nodes": [{"kind": "p", "content": [""]}]}])),
            problem("/blocks/0/nodes/0/content/0", "length")
        );
        let hero = json!({"type": "hero", "title": "T"});
        assert_eq!(
            problems(json!(vec![hero; BLOCKS_MAX + 1])),
            problem("/blocks", "length")
        );
        let Err(found) = clean_page(" ", &"x".repeat(301), &[]) else {
            panic!("the title is empty")
        };
        let fields: Vec<&str> = found.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(fields, ["/title", "/description"]);
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 6, 0, 0, 0]);
        bytes
    }

    #[test]
    fn the_first_bytes_say_what_a_file_is() {
        assert_eq!(ImageKind::sniff(&png(1, 1)), Some(ImageKind::Png));
        assert_eq!(
            ImageKind::sniff(&[0xff, 0xd8, 0xff, 0xe0]),
            Some(ImageKind::Jpeg)
        );
        assert_eq!(
            ImageKind::sniff(b"RIFF\x00\x00\x00\x00WEBPVP8 "),
            Some(ImageKind::Webp)
        );
        for other in [
            &b"GIF89a"[..],
            b"<svg xmlns=\"http://www.w3.org/2000/svg\">",
            b"<?xml version=\"1.0\"?><svg>",
            b"RIFF\x00\x00\x00\x00WAVE",
            b"%PDF-1.7",
            b"",
        ] {
            assert_eq!(ImageKind::sniff(other), None);
        }
    }

    #[test]
    fn sizes_are_read_from_the_headers() {
        assert_eq!(
            ImageKind::Png.dimensions(&png(640, 4001)),
            Some((640, 4001))
        );
        assert_eq!(ImageKind::Png.dimensions(&png(1, 1)[..20]), None);
        // SOI, APP0 (length 4), fill byte, SOF2: precision, height 300, width 500.
        let jpeg = [
            0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xff, 0xc2, 0, 17, 8, 1, 0x2c, 1, 0xf4, 3,
        ];
        assert_eq!(ImageKind::Jpeg.dimensions(&jpeg), Some((500, 300)));
        assert_eq!(ImageKind::Jpeg.dimensions(&[0xff, 0xd8, 0xff, 0xd9]), None);
        assert_eq!(
            ImageKind::Jpeg.dimensions(&[0xff, 0xd8, 0xff, 0xe0, 0xff]),
            None
        );
        let mut lossy =
            b"RIFF\x00\x00\x00\x00WEBPVP8 \x00\x00\x00\x00\x00\x00\x00\x9d\x01\x2a".to_vec();
        lossy.extend([0x20, 0x03, 0x58, 0x02]);
        assert_eq!(ImageKind::Webp.dimensions(&lossy), Some((800, 600)));
        // 14 bits of width - 1 (799), then 14 bits of height - 1 (599).
        let bits: u32 = 799 | (599 << 14);
        let mut lossless = b"RIFF\x00\x00\x00\x00WEBPVP8L\x00\x00\x00\x00\x2f".to_vec();
        lossless.extend(bits.to_le_bytes());
        assert_eq!(ImageKind::Webp.dimensions(&lossless), Some((800, 600)));
        let mut extended = b"RIFF\x00\x00\x00\x00WEBPVP8X\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
        extended.extend([0x1f, 0x03, 0x00, 0x57, 0x02, 0x00]);
        assert_eq!(ImageKind::Webp.dimensions(&extended), Some((800, 600)));
        assert_eq!(
            ImageKind::Webp.dimensions(b"RIFF\x00\x00\x00\x00WEBPALPH"),
            None
        );
    }
}
