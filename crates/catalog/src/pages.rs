//! Editable pages (step 20, D-227): the blocks a page is made of, and the check every saved page
//! passes.
//!
//! A page is a list of blocks, each a JSON object tagged by `type`. Text is text: there is no
//! HTML field and nothing here is ever rendered as markup. Formatting is the "safe subset" of
//! [`PageSpan`]: bold, italic, inline code and links, inside paragraphs and lists.
//!
//! [`clean_page`] reads what an administrator sent as loose JSON and answers either the typed
//! page or every problem it found, each with the JSON pointer of the value (`/blocks/2/href`).
//! A field or block type it does not know is a problem, not something to skip.

use platform::error::InvalidField;
use platform::text::Msg;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::is_safe_href;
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
        .filter_map(|(i, value)| check.block(value, &format!("/blocks/{i}")))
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

    fn block(&mut self, value: &Value, at: &str) -> Option<PageBlock> {
        let object = self.object(value, at)?;
        let kind = self.tag(object, at, "type")?;
        let block = match kind {
            "hero" => {
                self.only(object, at, &["type", "eyebrow", "title", "lead"]);
                PageBlock::Hero {
                    eyebrow: self.optional(object, at, "eyebrow", 80),
                    title: self.text(object, at, "title", 200),
                    lead: self.optional(object, at, "lead", 600),
                }
            }
            "heading" => {
                self.only(object, at, &["type", "level", "text"]);
                PageBlock::Heading {
                    level: self.heading_level(object, at),
                    text: self.text(object, at, "text", 200),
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
        pieces
            .iter()
            .enumerate()
            .filter_map(|(i, piece)| self.inline(piece, &format!("{at}/{i}")))
            .collect()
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
