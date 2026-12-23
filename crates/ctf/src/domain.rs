//! The CTF vocabulary and its rules that need no storage: the states of an event, the value of a
//! challenge, and the safe rich text of descriptions.

use platform::error::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::texts;

platform::string_enum! {
    /// How a challenge is played.
    pub enum ChallengeKind {
        /// Text and files only.
        Static = "static",
        /// With a lab environment of the learner's own (a lab template).
        Instance = "instance",
    }
}

platform::string_enum! {
    /// Subject of a challenge.
    pub enum Category {
        /// Web applications.
        Web = "web",
        /// Cryptography.
        Crypto = "crypto",
        /// Forensics.
        Forensics = "forensics",
        /// Binary exploitation.
        Pwn = "pwn",
        /// Reverse engineering.
        Reverse = "reverse",
        /// Open-source intelligence.
        Osint = "osint",
        /// Kubernetes.
        K8s = "k8s",
        /// Linux.
        Linux = "linux",
        /// Everything else.
        Misc = "misc",
    }
}

platform::string_enum! {
    /// How hard a challenge is.
    pub enum ChallengeDifficulty {
        /// Easy.
        Easy = "easy",
        /// Medium.
        Medium = "medium",
        /// Hard.
        Hard = "hard",
        /// Insane.
        Insane = "insane",
    }
}

platform::string_enum! {
    /// Where a challenge is in its life.
    pub enum ChallengeStatus {
        /// Being written; cannot be added to an event that is published.
        Draft = "draft",
        /// Ready for events.
        Published = "published",
        /// Withdrawn from new events; events that have it keep it.
        Archived = "archived",
    }
}

platform::string_enum! {
    /// How a challenge's value is decided.
    pub enum Scoring {
        /// Always `points`.
        Static = "static",
        /// Falls from `points` to `minPoints` as more scorers solve it.
        Dynamic = "dynamic",
    }
}

platform::string_enum! {
    /// How a flag is checked.
    pub enum FlagKind {
        /// One fixed flag (stored as a keyed hash).
        Static = "static",
        /// A pattern the whole flag must match (stored sealed).
        Regex = "regex",
        /// A flag of each learner's own, placed in their instance.
        Dynamic = "dynamic",
    }
}

platform::string_enum! {
    /// Who may join an event.
    pub enum EventAccess {
        /// Any signed-in user with a confirmed e-mail address.
        Everyone = "everyone",
        /// Members of one class.
        Class = "class",
        /// Whoever has the invite code.
        Invite = "invite",
    }
}

platform::string_enum! {
    /// Who scores in an event.
    pub enum EventMode {
        /// Each participant alone.
        Solo = "solo",
        /// Teams.
        Teams = "teams",
    }
}

platform::string_enum! {
    /// Where an event is now. Derived from its times, never stored.
    pub enum EventState {
        /// Not published.
        Draft = "draft",
        /// Published, before the start.
        Scheduled = "scheduled",
        /// Between the start and the end (or the freeze).
        Running = "running",
        /// From the freeze to the end: the learners' scoreboard stands still.
        Frozen = "frozen",
        /// After the end.
        Finished = "finished",
    }
}

platform::string_enum! {
    /// What the engine noticed.
    pub enum IncidentKind {
        /// A submission was another participant's dynamic flag.
        SharedFlag = "shared_flag",
        /// Many wrong flags from one user in a short time.
        WrongBurst = "wrong_burst",
    }
}

platform::string_enum! {
    /// Whose row a scoreboard row is.
    pub enum ScorerKind {
        /// A participant of a solo event.
        User = "user",
        /// A team.
        Team = "team",
    }
}

impl EventState {
    /// The state at `now` of an event with these times.
    pub fn at(
        now: OffsetDateTime,
        published: bool,
        starts_at: OffsetDateTime,
        ends_at: OffsetDateTime,
        freeze_at: Option<OffsetDateTime>,
    ) -> Self {
        if !published {
            Self::Draft
        } else if now < starts_at {
            Self::Scheduled
        } else if now >= ends_at {
            Self::Finished
        } else if freeze_at.is_some_and(|freeze| now >= freeze) {
            Self::Frozen
        } else {
            Self::Running
        }
    }

    /// Flags are taken, hints and instances given out.
    pub fn is_open(self) -> bool {
        matches!(self, Self::Running | Self::Frozen)
    }

    /// The challenges may be read (by participants).
    pub fn has_started(self) -> bool {
        matches!(self, Self::Running | Self::Frozen | Self::Finished)
    }
}

/// The value of a challenge that `solves` scorers solved before (the usual CTF curve):
/// `max(min_points, ceil((min_points - points) / decay² × solves² + points))`. With static
/// scoring it is always `points`.
pub fn value(scoring: Scoring, points: i32, min_points: i32, decay: i32, solves: i64) -> i32 {
    if scoring == Scoring::Static {
        return points;
    }
    let (points, min, decay, solves) = (
        i128::from(points),
        i128::from(min_points),
        i128::from(decay.max(1)),
        i128::from(solves.max(0)),
    );
    // ceil(points - (points - min) × solves² / decay²), in integers.
    let fall = (points - min) * solves * solves / (decay * decay);
    let value = (points - fall).max(min);
    i32::try_from(value).unwrap_or(min_points)
}

/// The value a scoreboard gives every solver of a challenge that `solves` scorers have solved:
/// what its latest solver got.
pub fn board_value(scoring: Scoring, points: i32, min_points: i32, decay: i32, solves: i64) -> i32 {
    value(scoring, points, min_points, decay, (solves - 1).max(0))
}

/// One paragraph or list of a description. No HTML is stored or accepted: text is always text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum RichNode {
    /// A paragraph.
    P {
        /// Its text.
        content: Vec<RichInline>,
    },
    /// A bulleted list.
    Ul {
        /// Its items.
        items: Vec<Vec<RichInline>>,
    },
    /// A numbered list.
    Ol {
        /// Its items.
        items: Vec<Vec<RichInline>>,
    },
}

/// Text inside a paragraph or list item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum RichInline {
    /// Plain text.
    Text(String),
    /// Text with marks or a link.
    Span(Span),
}

/// Marked text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Span {
    /// The text (1 to 2000 characters).
    pub text: String,
    /// Bold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    /// Italic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    /// RichInline code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<bool>,
    /// Link target: http, https, mailto, an anchor or a path on the site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

/// Most nodes of a description.
pub const MAX_NODES: usize = 100;
/// Most items of a list and most inline pieces of a paragraph or item.
pub const MAX_PIECES: usize = 100;
/// Longest inline text, in characters.
pub const MAX_INLINE_CHARS: usize = 2000;

/// True for a link a reader may be sent to (the rule of `catalog::domain::is_safe_href`): a web
/// address, an e-mail address, a path on the site or an anchor.
pub fn is_safe_href(href: &str) -> bool {
    let site_path = href.starts_with('/') && !href.starts_with("//");
    let known = ["https://", "http://", "mailto:", "#"]
        .iter()
        .any(|prefix| href.starts_with(prefix));
    (site_path || known) && !href.chars().any(|c| c.is_control() || c == '\\')
}

fn clean_text(field: &str, text: &str) -> ApiResult<String> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    let length = text.trim().chars().count();
    if length == 0 || length > MAX_INLINE_CHARS {
        return Err(ApiError::field(
            field,
            "length",
            platform::texts::length_between(1, MAX_INLINE_CHARS),
        ));
    }
    Ok(text)
}

fn clean_inlines(field: &str, inlines: Vec<RichInline>) -> ApiResult<Vec<RichInline>> {
    if inlines.len() > MAX_PIECES {
        return Err(ApiError::field(
            field,
            "length",
            platform::texts::at_most_items(MAX_PIECES),
        ));
    }
    inlines
        .into_iter()
        .enumerate()
        .map(|(i, inline)| {
            let at = format!("{field}/{i}");
            Ok(match inline {
                RichInline::Text(text) => RichInline::Text(clean_text(&at, &text)?),
                RichInline::Span(span) => {
                    let href = match span.href.map(|href| href.trim().to_owned()) {
                        Some(href) if is_safe_href(&href) && href.chars().count() <= 2000 => {
                            Some(href)
                        }
                        Some(_) => {
                            return Err(ApiError::field(
                                format!("{at}/href"),
                                "href",
                                texts::unsafe_link(),
                            ));
                        }
                        None => None,
                    };
                    RichInline::Span(Span {
                        text: clean_text(&format!("{at}/text"), &span.text)?,
                        href,
                        ..span
                    })
                }
            })
        })
        .collect()
}

/// A description as it may be stored: sizes within the limits, control characters removed, every
/// link safe. `field` is the JSON pointer of the list, for the errors.
pub fn clean_description(field: &str, nodes: Vec<RichNode>) -> ApiResult<Vec<RichNode>> {
    if nodes.len() > MAX_NODES {
        return Err(ApiError::field(
            field,
            "length",
            platform::texts::at_most_items(MAX_NODES),
        ));
    }
    nodes
        .into_iter()
        .enumerate()
        .map(|(i, node)| {
            let at = format!("{field}/{i}");
            let items = |items: Vec<Vec<RichInline>>| -> ApiResult<Vec<Vec<RichInline>>> {
                if items.len() > MAX_PIECES {
                    return Err(ApiError::field(
                        format!("{at}/items"),
                        "length",
                        platform::texts::at_most_items(MAX_PIECES),
                    ));
                }
                items
                    .into_iter()
                    .enumerate()
                    .map(|(j, item)| clean_inlines(&format!("{at}/items/{j}"), item))
                    .collect()
            };
            Ok(match node {
                RichNode::P { content } => RichNode::P {
                    content: clean_inlines(&format!("{at}/content"), content)?,
                },
                RichNode::Ul { items: list } => RichNode::Ul {
                    items: items(list)?,
                },
                RichNode::Ol { items: list } => RichNode::Ol {
                    items: items(list)?,
                },
            })
        })
        .collect()
}

/// A slug: lower-case words of letters and digits joined by hyphens, at most 80 characters.
pub fn is_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 80
        && slug.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::*;

    #[test]
    fn the_state_follows_the_times() {
        let start = datetime!(2026-01-10 10:00 UTC);
        let freeze = datetime!(2026-01-10 13:00 UTC);
        let end = datetime!(2026-01-10 14:00 UTC);
        let at = |now, published| EventState::at(now, published, start, end, Some(freeze));
        assert_eq!(
            at(datetime!(2026-01-10 11:00 UTC), false),
            EventState::Draft
        );
        assert_eq!(
            at(datetime!(2026-01-10 09:59 UTC), true),
            EventState::Scheduled
        );
        assert_eq!(at(start, true), EventState::Running);
        assert_eq!(at(freeze, true), EventState::Frozen);
        assert_eq!(at(end, true), EventState::Finished);
        let unfrozen = EventState::at(datetime!(2026-01-10 13:30 UTC), true, start, end, None);
        assert_eq!(unfrozen, EventState::Running);
        assert!(EventState::Frozen.is_open() && !EventState::Finished.is_open());
        assert!(EventState::Finished.has_started() && !EventState::Scheduled.has_started());
    }

    #[test]
    fn the_dynamic_value_falls_to_the_minimum_and_stays_there() {
        let v = |solves| value(Scoring::Dynamic, 500, 100, 10, solves);
        assert_eq!(v(0), 500);
        // ceil(-400/100 × 1 + 500) = 496.
        assert_eq!(v(1), 496);
        assert_eq!(v(5), 400);
        assert_eq!(v(10), 100);
        assert_eq!(v(1000), 100);
        // The division rounds the value up: 500 - floor(400 × 1 / 9) = 500 - 44 = 456 = ceil(455.6).
        assert_eq!(value(Scoring::Dynamic, 500, 100, 3, 1), 456);
        assert_eq!(value(Scoring::Static, 500, 100, 10, 7), 500);
        // The board gives every solver what the latest one got.
        assert_eq!(board_value(Scoring::Dynamic, 500, 100, 10, 1), 500);
        assert_eq!(board_value(Scoring::Dynamic, 500, 100, 10, 2), 496);
        assert_eq!(board_value(Scoring::Dynamic, 500, 100, 10, 0), 500);
    }

    #[test]
    fn descriptions_keep_only_safe_text() {
        let nodes: Vec<RichNode> = serde_json::from_value(serde_json::json!([
            {"kind": "p", "content": ["salom\u{7}", {"text": "havola", "href": "https://kubesec.uz", "bold": true}]},
            {"kind": "ul", "items": [["bir"], [{"text": "ikki", "code": true}]]}
        ]))
        .unwrap_or_default();
        let clean = clean_description("/description", nodes).unwrap_or_default();
        assert_eq!(clean.len(), 2);
        assert_eq!(
            clean[0],
            RichNode::P {
                content: vec![
                    RichInline::Text("salom".to_owned()),
                    RichInline::Span(Span {
                        text: "havola".to_owned(),
                        bold: Some(true),
                        italic: None,
                        code: None,
                        href: Some("https://kubesec.uz".to_owned()),
                    })
                ]
            }
        );
        let script: Vec<RichNode> = serde_json::from_value(serde_json::json!([
            {"kind": "p", "content": [{"text": "x", "href": "javascript:alert(1)"}]}
        ]))
        .unwrap_or_default();
        assert!(clean_description("/description", script).is_err());
        // Unknown kinds and fields are not read at all.
        for bad in [
            serde_json::json!([{"kind": "iframe", "src": "https://example.org"}]),
            serde_json::json!([{"kind": "p", "content": [], "style": "color:red"}]),
            serde_json::json!([{"kind": "p", "content": [{"text": "x", "onclick": "y"}]}]),
        ] {
            assert!(serde_json::from_value::<Vec<RichNode>>(bad).is_err());
        }
    }

    #[test]
    fn slugs_are_lower_case_words() {
        assert!(is_slug("qish-ctf-2026"));
        for bad in ["", "Qish", "a--b", "-a", "a-", "a b"] {
            assert!(!is_slug(bad), "{bad}");
        }
    }
}
