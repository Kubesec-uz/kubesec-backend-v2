//! Catalog vocabulary and rules that need no I/O.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

platform::string_enum! {
    /// Course badge on catalog cards (the frontend maps the key to its label).
    pub enum CourseTag {
        /// "Amaliy kurs".
        Practical = "practical",
        /// "Yangi".
        New = "new",
        /// "Sertifikatga tayyorgarlik".
        CertPrep = "cert-prep",
        /// "Kasb treki".
        CareerTrack = "career-track",
        /// "Oʻquv yoʻli".
        LearningPath = "learning-path",
    }
}

platform::string_enum! {
    /// Cover gradient design token.
    pub enum Cover {
        /// Navy gradient.
        Navy = "navy",
        /// Blue gradient.
        Blue = "blue",
        /// Cyan gradient.
        Cyan = "cyan",
        /// Green gradient.
        Green = "green",
        /// Amber gradient.
        Amber = "amber",
        /// Rust gradient.
        Rust = "rust",
    }
}

platform::string_enum! {
    /// Editorial status of courses, paths and docs pages.
    pub enum ContentStatus {
        /// Being written.
        Draft = "draft",
        /// Waiting for review.
        Review = "review",
        /// Visible to learners.
        Published = "published",
    }
}

platform::string_enum! {
    /// Lesson kind.
    pub enum LessonKind {
        /// Video lesson.
        Video = "video",
        /// Text lesson.
        Text = "text",
        /// Hands-on lab.
        Lab = "lab",
        /// Quiz.
        Quiz = "quiz",
    }
}

platform::string_enum! {
    /// Kind of a learning path card on the home page.
    pub enum PathKind {
        /// Career track.
        Career = "career",
        /// Learning path.
        Path = "path",
        /// Certification preparation.
        Cert = "cert",
    }
}

platform::string_enum! {
    /// Blog topic (shown as `#kubernetes` etc. by the frontend).
    pub enum ArticleTag {
        /// Kubernetes.
        Kubernetes = "kubernetes",
        /// Security.
        Security = "security",
        /// DevOps.
        Devops = "devops",
    }
}

platform::string_enum! {
    /// Editorial status of an article.
    pub enum ArticleStatus {
        /// Being written.
        Draft = "draft",
        /// Will appear at `publishedAt`.
        Scheduled = "scheduled",
        /// Visible.
        Published = "published",
    }
}

platform::string_enum! {
    /// Catalog filter facets of a course.
    pub enum FacetKind {
        /// Career track.
        Track = "track",
        /// Certification.
        Cert = "cert",
    }
}

/// Course level: 1 (beginner) to 3 (advanced).
pub const LEVELS: std::ops::RangeInclusive<u8> = 1..=3;

/// Converts a stored level; a value outside 1–3 is a database error.
pub fn level_from_db(level: i16) -> anyhow::Result<u8> {
    u8::try_from(level)
        .ok()
        .filter(|l| LEVELS.contains(l))
        .ok_or_else(|| anyhow::anyhow!("course level {level} out of range"))
}

/// True for lowercase ASCII words joined by single hyphens (`pod-security-03`).
pub fn is_slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 120
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// Text inside a docs paragraph or callout: plain text, inline code or a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum Inline {
    /// Plain text.
    Text(String),
    /// Inline code.
    Code {
        /// Code text.
        code: String,
    },
    /// Link.
    Link {
        /// Link text.
        text: String,
        /// Target URL or path.
        href: String,
    },
}

/// A block of a docs page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum DocBlock {
    /// Section heading with an anchor id.
    H2 {
        /// Anchor id.
        id: String,
        /// Heading text.
        text: String,
    },
    /// Paragraph.
    P {
        /// Paragraph content.
        content: Vec<Inline>,
    },
    /// Code listing.
    Code {
        /// Code text.
        text: String,
    },
    /// Highlighted note.
    Callout {
        /// Callout content.
        content: Vec<Inline>,
    },
}

/// A block of an article.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ArticleBlock {
    /// Section heading.
    H2 {
        /// Heading text.
        text: String,
    },
    /// Paragraph.
    P {
        /// Paragraph text.
        text: String,
    },
    /// Code listing.
    Code {
        /// Code text.
        text: String,
    },
}

/// One step of a lab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LabStep {
    /// What to do.
    pub text: String,
    /// The command that does it.
    pub command: String,
}

/// A file shown in the lab editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LabFile {
    /// File name.
    pub name: String,
    /// File content.
    pub content: String,
}

/// Body of a lab lesson (stored in `lessons.body`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LabBody {
    /// Breadcrumb name ("Lab 03 · …").
    #[serde(default)]
    pub name: String,
    /// Task description.
    #[serde(default)]
    pub description: String,
    /// Steps.
    #[serde(default)]
    pub steps: Vec<LabStep>,
    /// Hint.
    #[serde(default)]
    pub hint: String,
    /// Files opened in the editor.
    #[serde(default)]
    pub files: Vec<LabFile>,
}

/// Lesson facts needed to count a course's contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LessonFacts {
    /// Lesson kind.
    pub kind: LessonKind,
    /// Video length, if known.
    pub duration_seconds: Option<i32>,
}

/// What a course contains (the "includes" tiles of the course page).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CourseStats {
    /// Number of modules.
    pub modules: u32,
    /// Number of lessons.
    pub lessons: u32,
    /// Total video length in seconds.
    pub video_seconds: u64,
    /// Number of labs.
    pub labs: u32,
    /// Number of quizzes.
    pub quizzes: u32,
}

impl CourseStats {
    /// Counts the lessons of a course with `modules` modules.
    pub fn count(modules: usize, lessons: &[LessonFacts]) -> Self {
        let mut stats = CourseStats {
            modules: u32::try_from(modules).unwrap_or(u32::MAX),
            ..CourseStats::default()
        };
        for lesson in lessons {
            stats.lessons += 1;
            match lesson.kind {
                LessonKind::Video => {
                    let seconds = lesson.duration_seconds.unwrap_or(0).max(0);
                    stats.video_seconds += u64::try_from(seconds).unwrap_or(0);
                }
                LessonKind::Lab => stats.labs += 1,
                LessonKind::Quiz => stats.quizzes += 1,
                LessonKind::Text => {}
            }
        }
        stats
    }
}

/// Previous and next entries around `index` in an ordered list.
pub fn neighbours<T: Clone>(items: &[T], index: usize) -> (Option<T>, Option<T>) {
    let prev = index.checked_sub(1).and_then(|i| items.get(i)).cloned();
    let next = items.get(index + 1).cloned();
    (prev, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert!(is_slug("pod-security-03"));
        assert!(is_slug("k8s"));
        assert!(!is_slug(""));
        assert!(!is_slug("-a"));
        assert!(!is_slug("a--b"));
        assert!(!is_slug("Pod"));
        assert!(!is_slug("a_b"));
        assert!(!is_slug(&"a".repeat(121)));
    }

    #[test]
    fn levels() {
        assert_eq!(level_from_db(1).ok(), Some(1));
        assert_eq!(level_from_db(3).ok(), Some(3));
        assert!(level_from_db(0).is_err());
        assert!(level_from_db(4).is_err());
        assert!(level_from_db(-1).is_err());
    }

    #[test]
    fn stats_count_by_kind() {
        let lessons = [
            LessonFacts {
                kind: LessonKind::Video,
                duration_seconds: Some(400),
            },
            LessonFacts {
                kind: LessonKind::Video,
                duration_seconds: None,
            },
            LessonFacts {
                kind: LessonKind::Video,
                duration_seconds: Some(-5),
            },
            LessonFacts {
                kind: LessonKind::Lab,
                duration_seconds: None,
            },
            LessonFacts {
                kind: LessonKind::Quiz,
                duration_seconds: None,
            },
            LessonFacts {
                kind: LessonKind::Text,
                duration_seconds: Some(60),
            },
        ];
        assert_eq!(
            CourseStats::count(2, &lessons),
            CourseStats {
                modules: 2,
                lessons: 6,
                video_seconds: 400,
                labs: 1,
                quizzes: 1
            }
        );
    }

    #[test]
    fn neighbours_at_edges() {
        let items = ["a", "b", "c"];
        assert_eq!(neighbours(&items, 0), (None, Some("b")));
        assert_eq!(neighbours(&items, 1), (Some("a"), Some("c")));
        assert_eq!(neighbours(&items, 2), (Some("b"), None));
    }

    #[test]
    fn blocks_match_the_frontend_shape() {
        let json = serde_json::json!([
            {"type": "h2", "id": "a", "text": "T"},
            {"type": "p", "content": ["x", {"code": "kubectl"}, {"text": "l", "href": "/docs"}]},
            {"type": "callout", "content": ["y"]},
            {"type": "code", "text": "c"}
        ]);
        let blocks: Vec<DocBlock> = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&blocks).unwrap(), json);
        assert!(
            serde_json::from_value::<ArticleBlock>(serde_json::json!({"type": "img"})).is_err()
        );
    }
}
