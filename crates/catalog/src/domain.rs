//! Catalog vocabulary and rules that need no I/O.

use platform::i18n::Locale;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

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
        /// Visual lesson: a picture that changes step by step (step 21).
        Visual = "visual",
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

platform::string_enum! {
    /// Review state of a Russian or English translation of a course, module, lesson or lab
    /// template (D-210). An entity without a translation into a language is `missing` there.
    pub enum TranslationStatus {
        /// Written, not checked yet: learners do not get it.
        Draft = "draft",
        /// Checked by a reviewer: learners asking for its language get it.
        Reviewed = "reviewed",
    }
}

platform::string_enum! {
    /// Content with texts per language (the kinds of the translation counters, D-214).
    pub enum TranslatableKind {
        /// A course's own texts.
        Course = "course",
        /// A module's title.
        Module = "module",
        /// A lesson's title, short name and body.
        Lesson = "lesson",
        /// A lab template's title, description, tasks, check names and hints.
        LabTemplate = "labTemplate",
    }
}

/// The language of the texts a reader gets for one entity (D-211).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextLocale {
    /// The language of the texts sent.
    pub locale: Locale,
    /// True when it is not the language the request asked for.
    pub fallback: bool,
}

impl TextLocale {
    /// The Uzbek source texts, as authors and administrators read them.
    pub const SOURCE: Self = Self {
        locale: Locale::Uz,
        fallback: false,
    };

    /// For a reader asking for `requested`: the asked-for language when the entity has a reviewed
    /// translation into it (`translated`), else Uzbek.
    pub fn served(requested: Locale, translated: bool) -> Self {
        let locale = if translated { requested } else { Locale::Uz };
        Self {
            locale,
            fallback: locale != requested,
        }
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

/// Longest slug.
pub const SLUG_MAX: usize = 120;
/// Longest course code.
pub const COURSE_CODE_MAX: usize = 20;

/// True for lowercase ASCII words joined by single hyphens (`pod-security-03`).
pub fn is_slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= SLUG_MAX
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// A slug for a title: ASCII letters and digits, other characters become hyphens. Apostrophes
/// (`oʻ`, `gʻ`) are dropped. `None` when nothing is left (e.g. a Cyrillic title).
pub fn slug_from(title: &str) -> Option<String> {
    let mut slug = String::new();
    for c in title.chars() {
        match c.to_ascii_lowercase() {
            c if c.is_ascii_alphanumeric() => slug.push(c),
            'ʻ' | 'ʼ' | '‘' | '’' | '\'' | '`' => {}
            _ if !slug.is_empty() && !slug.ends_with('-') => slug.push('-'),
            _ => {}
        }
    }
    slug.truncate(100);
    let slug = slug.trim_end_matches('-').to_owned();
    (!slug.is_empty()).then_some(slug)
}

/// True for a course code such as `POD-210`.
pub fn is_course_code(value: &str) -> bool {
    value.len() <= COURSE_CODE_MAX
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
}

/// True for a link a reader may be sent to: a web address, an e-mail address, a path on the site
/// or an anchor. Scripts (`javascript:`) and other schemes are not links.
pub fn is_safe_href(href: &str) -> bool {
    let site_path = href.starts_with('/') && !href.starts_with("//");
    let known = ["https://", "http://", "mailto:", "#"]
        .iter()
        .any(|prefix| href.starts_with(prefix));
    (site_path || known) && !href.chars().any(|c| c.is_control() || c == '\\')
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
                LessonKind::Text | LessonKind::Visual => {}
            }
        }
        stats
    }
}

/// Content of a lesson, by kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LessonContent {
    /// Video.
    Video {
        /// Length in seconds.
        duration_seconds: Option<i32>,
    },
    /// Text.
    Text {
        /// Blocks in order.
        blocks: Vec<DocBlock>,
    },
    /// Lab.
    Lab {
        /// Template the lab orchestrator starts.
        template: Option<String>,
        /// Task, steps and files.
        body: LabBody,
    },
    /// Quiz; the questions are in the assessment module.
    Quiz {
        /// Number of questions.
        questions: i32,
    },
    /// Visual lesson; its document is a `catalog.visual_lessons` row with revisions of its own.
    Visual {
        /// The visual lesson it shows; `None` until one is chosen.
        visual_id: Option<Uuid>,
    },
}

/// What an unfinished lesson lacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// A video lesson without its length.
    VideoLength,
    /// A text lesson without blocks.
    Text,
    /// A lab lesson without steps.
    Steps,
    /// A quiz without questions.
    Questions,
    /// A visual lesson that shows nothing published.
    Visual,
}

impl LessonContent {
    /// The lesson kind.
    pub fn kind(&self) -> LessonKind {
        match self {
            Self::Video { .. } => LessonKind::Video,
            Self::Text { .. } => LessonKind::Text,
            Self::Lab { .. } => LessonKind::Lab,
            Self::Quiz { .. } => LessonKind::Quiz,
            Self::Visual { .. } => LessonKind::Visual,
        }
    }

    /// What learners would miss if the lesson were published now.
    pub fn missing(&self) -> Option<Missing> {
        match self {
            Self::Video { duration_seconds } => {
                duration_seconds.is_none().then_some(Missing::VideoLength)
            }
            Self::Text { blocks } => blocks.is_empty().then_some(Missing::Text),
            Self::Lab { body, .. } => body.steps.is_empty().then_some(Missing::Steps),
            Self::Quiz { questions } => (*questions < 1).then_some(Missing::Questions),
            // Whether the visual lesson is published is in the database: the course editor
            // asks there (`adapters::visual`).
            Self::Visual { .. } => None,
        }
    }
}

/// Number of words in an article.
pub fn word_count(blocks: &[ArticleBlock]) -> usize {
    blocks
        .iter()
        .map(|block| match block {
            ArticleBlock::H2 { text } | ArticleBlock::P { text } | ArticleBlock::Code { text } => {
                text.split_whitespace().count()
            }
        })
        .sum()
}

/// The status readers notice: a scheduled article whose time has come is published.
pub fn effective_article_status(
    status: ArticleStatus,
    published_at: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> ArticleStatus {
    match status {
        ArticleStatus::Scheduled if published_at.is_some_and(|at| at <= now) => {
            ArticleStatus::Published
        }
        other => other,
    }
}

/// Minutes it takes to read `words` words (200 per minute, at least one minute).
pub fn read_minutes(words: usize) -> i32 {
    i32::try_from(words.div_ceil(200).max(1)).unwrap_or(i32::MAX)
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
    fn slugs_from_titles() {
        let slug = |title: &str| slug_from(title);
        assert_eq!(
            slug("Pod Security: asoslar").as_deref(),
            Some("pod-security-asoslar")
        );
        assert_eq!(slug("Boʻlim — oʼqish!").as_deref(), Some("bolim-oqish"));
        assert_eq!(slug("  K8s  ").as_deref(), Some("k8s"));
        assert_eq!(slug("Курс"), None);
        assert!(is_slug(&slug(&"uzun nom ".repeat(40)).unwrap()));
    }

    #[test]
    fn course_codes() {
        assert!(is_course_code("POD-210"));
        assert!(is_course_code("K8S"));
        for bad in ["", "pod-210", "POD--210", "POD 210", "A-", &"A".repeat(21)] {
            assert!(!is_course_code(bad), "{bad}");
        }
    }

    #[test]
    fn links_are_checked() {
        for good in [
            "https://kubernetes.io",
            "/docs/a",
            "#a",
            "mailto:a@example.test",
        ] {
            assert!(is_safe_href(good), "{good}");
        }
        for bad in [
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            " javascript:alert(1)",
            "java\nscript:alert(1)",
            "data:text/html,x",
            "//evil.example",
            "/\\evil.example",
            "docs",
            "",
        ] {
            assert!(!is_safe_href(bad), "{bad}");
        }
    }

    #[test]
    fn unfinished_lessons_are_recognized() {
        let video = |duration_seconds| LessonContent::Video { duration_seconds };
        assert_eq!(video(Some(60)).missing(), None);
        assert!(video(None).missing().is_some());
        assert!(LessonContent::Text { blocks: vec![] }.missing().is_some());
        let mut body = LabBody::default();
        let lab = |body: &LabBody| LessonContent::Lab {
            template: None,
            body: body.clone(),
        };
        assert!(lab(&body).missing().is_some());
        body.steps.push(LabStep {
            text: "a".to_owned(),
            command: String::new(),
        });
        assert_eq!(lab(&body).missing(), None);
        assert!(LessonContent::Quiz { questions: 0 }.missing().is_some());
        assert_eq!(LessonContent::Quiz { questions: 1 }.missing(), None);
    }

    #[test]
    fn readers_get_a_reviewed_translation_or_uzbek() {
        let served = |requested, translated| {
            let text = TextLocale::served(requested, translated);
            (text.locale, text.fallback)
        };
        assert_eq!(served(Locale::Ru, true), (Locale::Ru, false));
        assert_eq!(served(Locale::Ru, false), (Locale::Uz, true));
        assert_eq!(served(Locale::En, false), (Locale::Uz, true));
        assert_eq!(served(Locale::Uz, false), (Locale::Uz, false));
        assert_eq!(TextLocale::SOURCE, TextLocale::served(Locale::Uz, false));
    }

    #[test]
    fn reading_time() {
        assert_eq!([0, 1, 200, 201].map(read_minutes), [1, 1, 1, 2]);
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
