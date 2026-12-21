//! Notification kinds, preference keys and what each notification says.
//!
//! A notification's title and text are [`Msg`]s ([`crate::texts`]): stored with their arguments
//! and rendered in the reader's language (D-203). Values that come from other modules (course
//! titles, names) are made single-line and shortened before they are used, and are never
//! translated.

use billing::domain::Period;
use platform::i18n::Locale;
use platform::text::{Arg, Msg};
use platform::vocab::Plan;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::texts;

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
/// How long before a deadline the classroom sends `class.deadline_soon` (its SQL says 24 hours).
const DEADLINE_NOTICE_HOURS: u32 = 24;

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

    /// The title (in-app list, e-mail subject).
    pub fn title(&self) -> Msg {
        match self {
            Message::Welcome => texts::welcome_title(),
            Message::CertificateIssued { .. } => texts::certificate_title(),
            Message::ExamPassed { .. } => texts::exam_title(),
            Message::PaymentSucceeded { .. } => texts::payment_title(),
            Message::PaymentRefunded { .. } => texts::refund_title(),
            Message::ForumReply { .. } => texts::forum_title(),
            Message::ClassAssignment { .. } => texts::assignment_title(),
            Message::ClassAnnouncement { .. } => texts::announcement_title(),
            Message::ClassDeadline { .. } => texts::deadline_title(),
            Message::LiveStarting { .. } => texts::live_title(),
        }
    }

    /// The text: one or two sentences.
    pub fn body(&self) -> Msg {
        let title = |t: &str| one_line(t, TITLE_MAX);
        let known = |t: &Option<String>| t.as_deref().map(title).filter(|t| !t.is_empty());
        match self {
            Message::Welcome => texts::welcome_body(),
            Message::CertificateIssued { course, code } => match known(course) {
                Some(course) => texts::certificate_body(course, code),
                None => texts::certificate_body_no_course(code),
            },
            Message::ExamPassed {
                course,
                score_percent,
            } => match known(course) {
                Some(course) => texts::exam_body(course, *score_percent),
                None => texts::exam_body_no_course(*score_percent),
            },
            Message::PaymentSucceeded {
                plan,
                period,
                amount_tiyin,
            } => texts::payment_body(
                platform::texts::plan_name(*plan),
                period.as_str(),
                Arg::money(*amount_tiyin),
            ),
            Message::PaymentRefunded { amount_tiyin } => {
                texts::refund_body(Arg::money(*amount_tiyin))
            }
            Message::ForumReply {
                replier, thread, ..
            } => {
                let who = replier
                    .as_deref()
                    .map(|n| one_line(n, NAME_MAX))
                    .filter(|n| !n.is_empty());
                match (who, known(thread)) {
                    (Some(who), Some(thread)) => texts::forum_body(who, thread),
                    (Some(who), None) => texts::forum_body_no_thread(who),
                    (None, Some(thread)) => texts::forum_body_no_name(thread),
                    (None, None) => texts::forum_body_bare(),
                }
            }
            Message::ClassAssignment {
                class,
                title: name,
                due_at,
                ..
            } => match due_at {
                Some(due) => {
                    texts::assignment_body_due(title(class), title(name), Arg::date_time(*due))
                }
                None => texts::assignment_body(title(class), title(name)),
            },
            Message::ClassAnnouncement { class, .. } => texts::announcement_body(title(class)),
            Message::ClassDeadline {
                class,
                title: name,
                due_at,
                ..
            } => texts::deadline_body(
                title(class),
                title(name),
                DEADLINE_NOTICE_HOURS,
                Arg::date_time(*due_at),
            ),
            Message::LiveStarting { title: name, .. } => texts::live_body(title(name)),
        }
    }
}

/// The plain-text e-mail for a notification, in `locale` (the recipient's profile language).
pub fn email_body(display_name: &str, body: &Msg, public_web_url: &str, locale: Locale) -> String {
    let name = one_line(display_name, NAME_MAX);
    let web = public_web_url.trim_end_matches('/');
    let greeting = if name.is_empty() {
        texts::email_greeting_anonymous()
    } else {
        texts::email_greeting(name)
    };
    let footer = texts::email_footer(format!("{web}/notifications"), format!("{web}/settings"));
    format!(
        "{}\n\n{}\n\n{}\n",
        greeting.render(locale),
        body.render(locale),
        footer.render(locale)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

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
    fn texts_use_the_event_values_in_every_language() {
        let certificate = Message::CertificateIssued {
            course: Some("Kurs\nnomi".to_owned()),
            code: "KS-AAAA-BBBB-CCCC".to_owned(),
        }
        .body();
        assert_eq!(
            certificate.render(Locale::Uz),
            "«Kurs nomi» kursi uchun sertifikat tayyor. Kod: KS-AAAA-BBBB-CCCC"
        );
        assert_eq!(
            certificate.render(Locale::Ru),
            "Сертификат за курс «Kurs nomi» готов. Код: KS-AAAA-BBBB-CCCC"
        );
        let paid = Message::PaymentSucceeded {
            plan: Plan::Pro,
            period: Period::Yearly,
            amount_tiyin: 1_000_000,
        }
        .body();
        assert_eq!(
            paid.render(Locale::Uz),
            "«Pro» tarifi (yillik) faollashtirildi. Summa: 10\u{a0}000\u{a0}soʻm."
        );
        assert_eq!(
            paid.render(Locale::Ru),
            "Тариф «Pro» (на год) активирован. Сумма: 10\u{a0}000\u{a0}сум."
        );
        assert_eq!(
            paid.render(Locale::En),
            "The Pro plan (yearly) is now active. Amount: UZS\u{a0}10,000."
        );
        let team = Message::PaymentSucceeded {
            plan: Plan::Team,
            period: Period::Monthly,
            amount_tiyin: 150,
        }
        .body();
        assert_eq!(
            team.render(Locale::Ru),
            "Тариф «Команда» (на месяц) активирован. Сумма: 1,50\u{a0}сум."
        );
        let exam = Message::ExamPassed {
            course: None,
            score_percent: 80,
        };
        assert_eq!(exam.body().render(Locale::Uz), "Imtihon natijasi: 80%");
        assert_eq!(exam.title().render(Locale::En), "You passed the exam");
    }

    #[test]
    fn a_deadline_counts_its_hours_the_russian_way() {
        let due = datetime!(2026-12-25 13:00 UTC);
        let body = |hours: u32| texts::deadline_body("K8s-1", "Pods", hours, Arg::date_time(due));
        let ru = |hours| body(hours).render(Locale::Ru);
        assert!(ru(1).contains("осталось меньше 1 часа."), "{}", ru(1));
        assert!(ru(2).contains("осталось меньше 2 часов."), "{}", ru(2));
        assert!(ru(5).contains("осталось меньше 5 часов."), "{}", ru(5));
        assert!(ru(21).contains("осталось меньше 21 часа."), "{}", ru(21));
        assert!(
            body(1)
                .render(Locale::En)
                .starts_with("Less than 1 hour left")
        );
        assert!(
            body(21)
                .render(Locale::En)
                .starts_with("Less than 21 hours left")
        );
        let message = Message::ClassDeadline {
            class_id: Uuid::nil(),
            class: "K8s-1".to_owned(),
            title: "Pods".to_owned(),
            due_at: due,
        };
        assert_eq!(
            message.body().render(Locale::Uz),
            "«K8s-1» sinfidagi «Pods» topshirigʻiga 24 soatdan kam qoldi. \
             Muddat: 25.12.2026 18:00 (Toshkent vaqti)."
        );
        assert_eq!(
            message.body().render(Locale::Ru),
            "До срока задания «Pods» в классе «K8s-1» осталось меньше 24 часов. \
             Срок: 25.12.2026 18:00 (по ташкентскому времени)."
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
            full.body().render(Locale::Uz),
            "Ism Familiya savolingizga javob berdi: «Savol»"
        );
        assert_eq!(
            full.body().render(Locale::En),
            "Ism Familiya replied to your question: “Savol”"
        );
        let bare = Message::ForumReply {
            thread_id,
            replier: Some("  ".to_owned()),
            thread: None,
        };
        assert_eq!(bare.body().render(Locale::Uz), "Savolingizga javob berildi");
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
            message.body().render(Locale::Uz),
            "«Kubernetes tarmoq» jonli darsi efirda. Qoʻshiling!"
        );
        assert_eq!(message.link(), Some(format!("/live/{lecture}")));
        assert_eq!(Message::Welcome.link(), None);
    }

    #[test]
    fn email_has_greeting_and_links_in_the_recipients_language() {
        let body = Message::Welcome.body();
        let uz = email_body(
            "Ism\r\nFamiliya",
            &body,
            "https://kubesec.example/",
            Locale::Uz,
        );
        assert!(uz.starts_with("Assalomu alaykum, Ism Familiya!\n\n"));
        assert!(uz.contains("Barcha bildirishnomalar: https://kubesec.example/notifications"));
        assert!(uz.contains("https://kubesec.example/settings"));
        let ru = email_body("Ism", &body, "https://kubesec.example", Locale::Ru);
        assert!(
            ru.starts_with("Здравствуйте, Ism!\n\nАккаунт создан."),
            "{ru}"
        );
        assert!(ru.contains("Настройка уведомлений: https://kubesec.example/settings"));
        let en = email_body("", &body, "https://k.example", Locale::En);
        assert!(
            en.starts_with("Hello,\n\nYour account has been created."),
            "{en}"
        );
    }
}
