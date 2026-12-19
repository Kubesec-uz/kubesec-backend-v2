//! Notification kinds, preference keys and the texts of each notification.
//!
//! Texts are Uzbek only (the interface language of Phase 1, D-40). Values that come from other
//! modules (course titles, names) are made single-line and shortened before they are used.

use billing::domain::Period;
use platform::vocab::Plan;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

platform::string_enum! {
    /// What a notification is about. The frontend maps it to a tone (colour).
    pub enum NotificationKind {
        /// The account was created.
        Welcome = "welcome",
        /// A certificate was issued.
        CertificateIssued = "certificate_issued",
        /// An exam was passed.
        ExamPassed = "exam_passed",
        /// A payment was received.
        PaymentSucceeded = "payment_succeeded",
        /// A payment was refunded.
        PaymentRefunded = "payment_refunded",
        /// Someone replied to the user's forum thread.
        ForumReply = "forum_reply",
        /// A teacher assigned a course or lesson to the user's class.
        ClassAssignment = "class_assignment",
        /// An assignment's deadline is in 24 hours and the user has not completed it.
        ClassDeadline = "class_deadline",
        /// A teacher posted an announcement in the user's class.
        ClassAnnouncement = "class_announcement",
        /// A live lesson the user set a reminder for went on air.
        LiveStarting = "live_starting",
    }
}

platform::string_enum! {
    /// A group of notifications the user can switch per channel (the settings page's switches).
    pub enum PrefKey {
        /// Course progress: certificates, exams, new content.
        Courses = "courses",
        /// Reminders (deadlines, live sessions); nothing sends them in Phase 1.
        Reminders = "reminders",
        /// Community replies and events; nothing sends them in Phase 1.
        Community = "community",
    }
}

/// Channel switches of one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channels {
    /// Send e-mail.
    pub email: bool,
    /// Send Telegram messages (stored only; Telegram sending is not built yet).
    pub telegram: bool,
}

impl PrefKey {
    /// The switch positions before the user changes anything (the design's initial state:
    /// courses and reminders on, community off).
    pub fn default_channels(self) -> Channels {
        let on = !matches!(self, PrefKey::Community);
        Channels {
            email: on,
            telegram: on,
        }
    }
}

impl NotificationKind {
    /// The preference key that controls e-mail for this kind; `None` for transactional
    /// messages (account and payment), which are always e-mailed.
    pub fn pref_key(self) -> Option<PrefKey> {
        match self {
            NotificationKind::Welcome
            | NotificationKind::PaymentSucceeded
            | NotificationKind::PaymentRefunded => None,
            NotificationKind::CertificateIssued | NotificationKind::ExamPassed => {
                Some(PrefKey::Courses)
            }
            NotificationKind::ForumReply => Some(PrefKey::Community),
            NotificationKind::ClassAssignment | NotificationKind::ClassAnnouncement => {
                Some(PrefKey::Courses)
            }
            NotificationKind::ClassDeadline | NotificationKind::LiveStarting => {
                Some(PrefKey::Reminders)
            }
        }
    }
}

/// Longest course title put into a text.
const TITLE_MAX: usize = 150;
/// Longest display name put into an e-mail greeting.
const NAME_MAX: usize = 80;

/// Makes text from another module safe for one line: control characters become spaces, runs of
/// whitespace collapse, and the result is cut to `max` characters.
pub fn one_line(text: &str, max: usize) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut out = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.chars().count() > max {
        out = out.chars().take(max.saturating_sub(1)).collect::<String>();
        out.push('…');
    }
    out
}

/// An amount in tiyin as soʻm: `1 250 000` or `1 250,50`.
pub fn format_soum(tiyin: i64) -> String {
    let negative = tiyin < 0;
    let abs = tiyin.unsigned_abs();
    let whole = (abs / 100).to_string();
    let frac = abs % 100;
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push(' ');
        }
        grouped.push(c);
    }
    let sign = if negative { "-" } else { "" };
    if frac == 0 {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped},{frac:02}")
    }
}

fn plan_name(plan: Plan) -> &'static str {
    match plan {
        Plan::Free => "Bepul",
        Plan::Pro => "Pro",
        Plan::Team => "Jamoa",
    }
}

fn period_name(period: Period) -> &'static str {
    match period {
        Period::Monthly => "oylik",
        Period::Yearly => "yillik",
    }
}

/// Title and body of a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    /// Short title.
    pub title: String,
    /// One or two sentences.
    pub body: String,
}

/// What a notification says, before it is turned into text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Account created.
    Welcome,
    /// Certificate issued for a course.
    CertificateIssued {
        /// Course title, if the course still exists.
        course: Option<String>,
        /// Verification code.
        code: String,
    },
    /// Exam passed.
    ExamPassed {
        /// Course title, if the course still exists.
        course: Option<String>,
        /// Score, 0–100.
        score_percent: i32,
    },
    /// Payment received.
    PaymentSucceeded {
        /// Plan bought.
        plan: Plan,
        /// Billing period.
        period: Period,
        /// Amount in tiyin.
        amount_tiyin: i64,
    },
    /// Payment refunded.
    PaymentRefunded {
        /// Amount in tiyin.
        amount_tiyin: i64,
    },
    /// A reply to the user's thread.
    ForumReply {
        /// Thread id (for the link to the thread's page).
        thread_id: Uuid,
        /// Display name of the replier, if known.
        replier: Option<String>,
        /// Thread title, if known.
        thread: Option<String>,
    },
    /// A teacher assigned a course or lesson to the user's class.
    ClassAssignment {
        /// Class id (for the link).
        class_id: Uuid,
        /// Class name.
        class: String,
        /// Title of the course or lesson.
        title: String,
        /// Deadline, if there is one.
        due_at: Option<OffsetDateTime>,
    },
    /// A teacher posted an announcement.
    ClassAnnouncement {
        /// Class id (for the link).
        class_id: Uuid,
        /// Class name.
        class: String,
    },
    /// An assignment is due in 24 hours and the user has not completed it.
    ClassDeadline {
        /// Class id (for the link).
        class_id: Uuid,
        /// Class name.
        class: String,
        /// Title of the course or lesson.
        title: String,
        /// Deadline.
        due_at: OffsetDateTime,
    },
    /// A live lesson the user set a reminder for went on air.
    LiveStarting {
        /// The lesson.
        lecture: uuid::Uuid,
        /// Its title.
        title: String,
    },
}

/// A deadline as the students read it: Tashkent time (UTC+5), `25.12.2026 18:00`.
pub fn format_deadline(at: OffsetDateTime) -> String {
    let local = at.to_offset(time::UtcOffset::UTC) + Duration::hours(5);
    format!(
        "{:02}.{:02}.{} {:02}:{:02}",
        local.day(),
        u8::from(local.month()),
        local.year(),
        local.hour(),
        local.minute()
    )
}

impl Message {
    /// The kind.
    pub fn kind(&self) -> NotificationKind {
        match self {
            Message::Welcome => NotificationKind::Welcome,
            Message::CertificateIssued { .. } => NotificationKind::CertificateIssued,
            Message::ExamPassed { .. } => NotificationKind::ExamPassed,
            Message::PaymentSucceeded { .. } => NotificationKind::PaymentSucceeded,
            Message::PaymentRefunded { .. } => NotificationKind::PaymentRefunded,
            Message::ForumReply { .. } => NotificationKind::ForumReply,
            Message::ClassAssignment { .. } => NotificationKind::ClassAssignment,
            Message::ClassAnnouncement { .. } => NotificationKind::ClassAnnouncement,
            Message::ClassDeadline { .. } => NotificationKind::ClassDeadline,
            Message::LiveStarting { .. } => NotificationKind::LiveStarting,
        }
    }

    /// The web path the notification leads to.
    pub fn link(&self) -> Option<String> {
        match self {
            Message::ClassAssignment { class_id, .. }
            | Message::ClassAnnouncement { class_id, .. }
            | Message::ClassDeadline { class_id, .. } => Some(format!("/classes/{class_id}")),
            Message::LiveStarting { lecture, .. } => Some(format!("/live/{lecture}")),
            Message::ForumReply { thread_id, .. } => {
                Some(format!("/community/threads/{thread_id}"))
            }
            _ => None,
        }
    }

    /// The Uzbek text.
    pub fn text(&self) -> Text {
        let course = |c: &Option<String>| c.as_deref().map(|c| one_line(c, TITLE_MAX));
        match self {
            Message::Welcome => Text {
                title: "Xush kelibsiz!".to_owned(),
                body: "Hisobingiz yaratildi. Oʻqishni kurslar boʻlimidan boshlang.".to_owned(),
            },
            Message::CertificateIssued { course: c, code } => Text {
                title: "Sertifikat berildi".to_owned(),
                body: match course(c) {
                    Some(c) => format!("«{c}» kursi uchun sertifikat tayyor. Kod: {code}"),
                    None => format!("Sertifikat tayyor. Kod: {code}"),
                },
            },
            Message::ExamPassed {
                course: c,
                score_percent,
            } => Text {
                title: "Imtihondan oʻtdingiz".to_owned(),
                body: match course(c) {
                    Some(c) => format!("«{c}» imtihoni natijasi: {score_percent}%"),
                    None => format!("Imtihon natijasi: {score_percent}%"),
                },
            },
            Message::PaymentSucceeded {
                plan,
                period,
                amount_tiyin,
            } => Text {
                title: "Toʻlov qabul qilindi".to_owned(),
                body: format!(
                    "{} tarifi ({}) faollashtirildi. Summa: {} soʻm.",
                    plan_name(*plan),
                    period_name(*period),
                    format_soum(*amount_tiyin)
                ),
            },
            Message::PaymentRefunded { amount_tiyin } => Text {
                title: "Toʻlov qaytarildi".to_owned(),
                body: format!(
                    "{} soʻm qaytarildi. Tarifingiz holati yangilandi.",
                    format_soum(*amount_tiyin)
                ),
            },
            Message::ForumReply {
                replier, thread, ..
            } => {
                let who = replier
                    .as_deref()
                    .map(|n| one_line(n, NAME_MAX))
                    .filter(|n| !n.is_empty());
                let what = course(thread);
                Text {
                    title: "Forumda javob".to_owned(),
                    body: match (who, what) {
                        (Some(who), Some(what)) => {
                            format!("{who} savolingizga javob berdi: «{what}»")
                        }
                        (Some(who), None) => format!("{who} savolingizga javob berdi"),
                        (None, Some(what)) => format!("Savolingizga javob berildi: «{what}»"),
                        (None, None) => "Savolingizga javob berildi".to_owned(),
                    },
                }
            }
            Message::ClassAssignment {
                class,
                title,
                due_at,
                ..
            } => {
                let class = one_line(class, TITLE_MAX);
                let title = one_line(title, TITLE_MAX);
                Text {
                    title: "Yangi topshiriq".to_owned(),
                    body: match due_at {
                        Some(due) => format!(
                            "«{class}» sinfida yangi topshiriq: «{title}». Muddat: {} (Toshkent vaqti).",
                            format_deadline(*due)
                        ),
                        None => format!("«{class}» sinfida yangi topshiriq: «{title}»."),
                    },
                }
            }
            Message::ClassAnnouncement { class, .. } => Text {
                title: "Yangi eʼlon".to_owned(),
                body: format!(
                    "«{}» sinfida oʻqituvchi yangi eʼlon joyladi.",
                    one_line(class, TITLE_MAX)
                ),
            },
            Message::ClassDeadline {
                class,
                title,
                due_at,
                ..
            } => Text {
                title: "Topshiriq muddati yaqin".to_owned(),
                body: format!(
                    "«{}» sinfidagi «{}» topshirigʻiga 24 soatdan kam qoldi. Muddat: {} (Toshkent vaqti).",
                    one_line(class, TITLE_MAX),
                    one_line(title, TITLE_MAX),
                    format_deadline(*due_at)
                ),
            },
            Message::LiveStarting { title, .. } => Text {
                title: "Jonli dars boshlandi".to_owned(),
                body: format!(
                    "«{}» jonli darsi efirda. Qoʻshiling!",
                    one_line(title, TITLE_MAX)
                ),
            },
        }
    }
}

/// The plain-text e-mail for a notification.
pub fn email_body(display_name: &str, text: &Text, public_web_url: &str) -> String {
    let name = one_line(display_name, NAME_MAX);
    let web = public_web_url.trim_end_matches('/');
    let greeting = if name.is_empty() {
        "Assalomu alaykum!".to_owned()
    } else {
        format!("Assalomu alaykum, {name}!")
    };
    format!(
        "{greeting}\n\n{body}\n\nBarcha bildirishnomalar: {web}/notifications\n\
         Xabarnomalarni sozlash: {web}/settings\n\n— KubeSec\n",
        body = text.body
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soum_formatting_groups_thousands_and_keeps_tiyin() {
        assert_eq!(format_soum(0), "0");
        assert_eq!(format_soum(100), "1");
        assert_eq!(format_soum(99), "0,99");
        assert_eq!(format_soum(10_000_000), "100 000");
        assert_eq!(format_soum(125_000_050), "1 250 000,50");
        assert_eq!(format_soum(-5_00), "-5");
    }

    #[test]
    fn one_line_removes_control_characters_and_shortens() {
        assert_eq!(one_line("a\r\nBcc: x@y\tz", 50), "a Bcc: x@y z");
        assert_eq!(one_line("  many   spaces ", 50), "many spaces");
        let long = "x".repeat(10);
        assert_eq!(one_line(&long, 5), "xxxx…");
        assert_eq!(one_line(&long, 5).chars().count(), 5);
    }

    #[test]
    fn transactional_kinds_have_no_switch() {
        assert_eq!(NotificationKind::Welcome.pref_key(), None);
        assert_eq!(NotificationKind::PaymentSucceeded.pref_key(), None);
        assert_eq!(NotificationKind::PaymentRefunded.pref_key(), None);
        assert_eq!(
            NotificationKind::CertificateIssued.pref_key(),
            Some(PrefKey::Courses)
        );
        assert_eq!(
            NotificationKind::ExamPassed.pref_key(),
            Some(PrefKey::Courses)
        );
        assert_eq!(
            NotificationKind::ForumReply.pref_key(),
            Some(PrefKey::Community)
        );
    }

    #[test]
    fn defaults_follow_the_design() {
        assert!(PrefKey::Courses.default_channels().email);
        assert!(PrefKey::Reminders.default_channels().email);
        assert!(!PrefKey::Community.default_channels().email);
        assert!(!PrefKey::Community.default_channels().telegram);
    }

    #[test]
    fn texts_use_the_event_values() {
        let text = Message::CertificateIssued {
            course: Some("Kurs\nnomi".to_owned()),
            code: "KS-AAAA-BBBB-CCCC".to_owned(),
        }
        .text();
        assert_eq!(
            text.body,
            "«Kurs nomi» kursi uchun sertifikat tayyor. Kod: KS-AAAA-BBBB-CCCC"
        );
        let text = Message::PaymentSucceeded {
            plan: Plan::Pro,
            period: Period::Yearly,
            amount_tiyin: 1_000_000,
        }
        .text();
        assert_eq!(
            text.body,
            "Pro tarifi (yillik) faollashtirildi. Summa: 10 000 soʻm."
        );
        assert_eq!(
            Message::ExamPassed {
                course: None,
                score_percent: 80
            }
            .text()
            .body,
            "Imtihon natijasi: 80%"
        );
    }

    #[test]
    fn forum_reply_text_works_without_names() {
        let thread_id = uuid::Uuid::nil();
        let full = Message::ForumReply {
            thread_id,
            replier: Some("Ism\nFamiliya".to_owned()),
            thread: Some("Savol".to_owned()),
        };
        assert_eq!(
            full.text().body,
            "Ism Familiya savolingizga javob berdi: «Savol»"
        );
        let bare = Message::ForumReply {
            thread_id,
            replier: Some("  ".to_owned()),
            thread: None,
        };
        assert_eq!(bare.text().body, "Savolingizga javob berildi");
        // The thread's page (web /community/threads/[id]).
        assert_eq!(bare.link(), Some(format!("/community/threads/{thread_id}")));
    }

    #[test]
    fn live_starting_links_to_the_lesson() {
        let lecture = uuid::Uuid::nil();
        let message = Message::LiveStarting {
            lecture,
            title: "Kubernetes\ntarmoq".to_owned(),
        };
        assert_eq!(message.kind(), NotificationKind::LiveStarting);
        assert_eq!(
            message.text().body,
            "«Kubernetes tarmoq» jonli darsi efirda. Qoʻshiling!"
        );
        assert_eq!(message.link(), Some(format!("/live/{lecture}")));
        assert_eq!(Message::Welcome.link(), None);
    }

    #[test]
    fn email_has_greeting_and_links() {
        let text = Message::Welcome.text();
        let body = email_body("Ism\r\nFamiliya", &text, "https://kubesec.example/");
        assert!(body.starts_with("Assalomu alaykum, Ism Familiya!\n\n"));
        assert!(body.contains("https://kubesec.example/notifications"));
        assert!(body.contains("https://kubesec.example/settings"));
        assert!(email_body("", &text, "https://k.example").starts_with("Assalomu alaykum!\n"));
    }
}
