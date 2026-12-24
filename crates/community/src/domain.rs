//! Community rules: tags, comment targets, text limits and posting rates.

use uuid::Uuid;

platform::string_enum! {
    /// Kind of a community event.
    pub enum EventKind {
        /// In-person or online meetup.
        Meetup = "meetup",
        /// Capture-the-flag competition.
        Ctf = "ctf",
        /// Hands-on workshop.
        Workshop = "workshop",
    }
}

/// Title length of a thread, in characters.
pub const TITLE_LEN: std::ops::RangeInclusive<usize> = 5..=200;
/// Body length of a thread.
pub const BODY_LEN: std::ops::RangeInclusive<usize> = 1..=10_000;
/// Length of a comment.
pub const COMMENT_LEN: std::ops::RangeInclusive<usize> = 1..=5_000;
/// Length of a thread tag, in ASCII characters.
pub const TAG_LEN: std::ops::RangeInclusive<usize> = 2..=30;
/// Threads one user may start per hour.
pub const THREADS_PER_HOUR: i64 = 5;
/// Comments one user may post per hour.
pub const COMMENTS_PER_HOUR: i64 = 30;

fn is_slug(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// A thread tag from user input: `#NetworkPolicy` → `networkpolicy`. `None` if invalid
/// ([`TAG_LEN`] characters of `a-z`, `0-9` and inner single `-`).
pub fn normalize_tag(input: &str) -> Option<String> {
    let tag = input.trim().trim_start_matches('#').to_ascii_lowercase();
    (tag.len() >= *TAG_LEN.start() && is_slug(&tag, *TAG_LEN.end())).then_some(tag)
}

/// What a comment is attached to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// An article, by slug.
    Article(String),
    /// A docs page, by group and page slug.
    Doc {
        /// Group slug.
        group: String,
        /// Page slug.
        slug: String,
    },
    /// A docs page made in step 21 or later, by its id (its comment key; a page that existed
    /// before keeps `group/slug`, wherever it moves).
    DocPage(Uuid),
    /// A forum thread.
    Thread(Uuid),
    /// A lesson of a published course (D-117).
    Lesson(Uuid),
}

impl Target {
    /// Parses `article:{slug}`, `doc:{group}/{slug}`, `doc:{id}`, `thread:{id}` or `lesson:{id}`.
    pub fn parse(input: &str) -> Option<Self> {
        let (kind, rest) = input.split_once(':')?;
        match kind {
            "article" => is_slug(rest, 120).then(|| Target::Article(rest.to_owned())),
            "doc" if !rest.contains('/') => Uuid::parse_str(rest).ok().map(Target::DocPage),
            "doc" => {
                let (group, slug) = rest.split_once('/')?;
                (is_slug(group, 80) && is_slug(slug, 120)).then(|| Target::Doc {
                    group: group.to_owned(),
                    slug: slug.to_owned(),
                })
            }
            "thread" => Uuid::parse_str(rest).ok().map(Target::Thread),
            "lesson" => Uuid::parse_str(rest).ok().map(Target::Lesson),
            _ => None,
        }
    }

    /// Stored kind.
    pub fn kind(&self) -> &'static str {
        match self {
            Target::Article(_) => "article",
            Target::Doc { .. } | Target::DocPage(_) => "doc",
            Target::Thread(_) => "thread",
            Target::Lesson(_) => "lesson",
        }
    }

    /// Stored key.
    pub fn key(&self) -> String {
        match self {
            Target::Article(slug) => slug.clone(),
            Target::Doc { group, slug } => format!("{group}/{slug}"),
            Target::DocPage(id) | Target::Thread(id) | Target::Lesson(id) => {
                id.hyphenated().to_string()
            }
        }
    }
}

/// Trims text and checks its length in characters.
pub fn clean_text(input: &str, len: &std::ops::RangeInclusive<usize>) -> Option<String> {
    let text = input.trim();
    len.contains(&text.chars().count()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_normalized_and_checked() {
        assert_eq!(
            normalize_tag("#NetworkPolicy").as_deref(),
            Some("networkpolicy")
        );
        assert_eq!(
            normalize_tag(" supply-chain ").as_deref(),
            Some("supply-chain")
        );
        assert_eq!(normalize_tag("cks").as_deref(), Some("cks"));
        for bad in [
            "#",
            "a",
            "-ab",
            "ab-",
            "a--b",
            "a b",
            "ab_c",
            "oʻz",
            &"x".repeat(31),
        ] {
            assert_eq!(normalize_tag(bad), None, "{bad}");
        }
    }

    #[test]
    fn targets_parse_and_round_trip() {
        let id = Uuid::now_v7();
        assert_eq!(
            Target::parse("article:rbac-eng-kam-huquq"),
            Some(Target::Article("rbac-eng-kam-huquq".to_owned()))
        );
        let doc = Target::parse("doc:asoslar/pod").unwrap();
        assert_eq!((doc.kind(), doc.key()), ("doc", "asoslar/pod".to_owned()));
        let thread = Target::parse(&format!("thread:{id}")).unwrap();
        assert_eq!(thread.key(), id.to_string());
        let lesson = Target::parse(&format!("lesson:{id}")).unwrap();
        assert_eq!(lesson, Target::Lesson(id));
        assert_eq!(Target::Lesson(id).key(), id.to_string());
        for bad in [
            "",
            "article:",
            "article:Bad Slug",
            "doc:only-group",
            "doc:a/b/c",
            "thread:not-a-uuid",
            "lesson:intro",
            "course:k8s",
            "article:../x",
        ] {
            assert_eq!(Target::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn text_is_trimmed_and_measured_in_characters() {
        assert_eq!(
            clean_text("  salom  ", &COMMENT_LEN).as_deref(),
            Some("salom")
        );
        assert_eq!(clean_text("   ", &COMMENT_LEN), None);
        assert_eq!(clean_text("oʻʻʻʻ", &TITLE_LEN).as_deref(), Some("oʻʻʻʻ"));
        assert_eq!(clean_text("abcd", &TITLE_LEN), None);
    }
}
