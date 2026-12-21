//! The texts of notifications and their e-mails (D-200, D-203). Course, class, thread and lesson
//! titles and people's names are arguments: they stay as their authors wrote them.

platform::texts! {
    /// Notification title (in-app list, e-mail subject): the account was created.
    welcome_title() = "notifications.welcome.title" {
        uz: "Xush kelibsiz!",
        ru: "Добро пожаловать!",
        en: "Welcome!",
    }
    /// Notification text: the account was created.
    welcome_body() = "notifications.welcome.body" {
        uz: "Hisobingiz yaratildi. Oʻqishni kurslar boʻlimidan boshlang.",
        ru: "Аккаунт создан. Начните обучение в разделе курсов.",
        en: "Your account has been created. Start learning in the courses section.",
    }
    /// Notification title: a certificate was issued.
    certificate_title() = "notifications.certificate.title" {
        uz: "Sertifikat berildi",
        ru: "Сертификат выдан",
        en: "Certificate issued",
    }
    /// Notification text: a certificate was issued; `course` is the course title, `code` the
    /// certificate's verification code.
    certificate_body(course, code) = "notifications.certificate.body" {
        uz: "«{course}» kursi uchun sertifikat tayyor. Kod: {code}",
        ru: "Сертификат за курс «{course}» готов. Код: {code}",
        en: "Your certificate for the “{course}” course is ready. Code: {code}",
    }
    /// Notification text: a certificate was issued for a course that no longer exists.
    certificate_body_no_course(code) = "notifications.certificate.body-no-course" {
        uz: "Sertifikat tayyor. Kod: {code}",
        ru: "Сертификат готов. Код: {code}",
        en: "Your certificate is ready. Code: {code}",
    }
    /// Notification title: an exam was passed.
    exam_title() = "notifications.exam.title" {
        uz: "Imtihondan oʻtdingiz",
        ru: "Экзамен сдан",
        en: "You passed the exam",
    }
    /// Notification text: an exam was passed; `score` is the result in per cent.
    exam_body(course, score) = "notifications.exam.body" {
        uz: "«{course}» imtihoni natijasi: {score}%",
        ru: "Результат экзамена по курсу «{course}»: {score}\u{a0}%",
        en: "Your result in the “{course}” exam: {score}%",
    }
    /// Notification text: an exam was passed in a course that no longer exists.
    exam_body_no_course(score) = "notifications.exam.body-no-course" {
        uz: "Imtihon natijasi: {score}%",
        ru: "Результат экзамена: {score}\u{a0}%",
        en: "Your exam result: {score}%",
    }
    /// Notification title: a payment was received.
    payment_title() = "notifications.payment.title" {
        uz: "Toʻlov qabul qilindi",
        ru: "Платёж получен",
        en: "Payment received",
    }
    /// Notification text: a payment was received; `plan` is the plan's name, `period` the billing
    /// period's code (`monthly`, `yearly`), `amount` the sum paid.
    payment_body(plan, period, amount) = "notifications.payment.body" {
        uz: "«{plan}» tarifi ({period, select, yearly {yillik} other {oylik}}) faollashtirildi. Summa: {amount}.",
        ru: "Тариф «{plan}» ({period, select, yearly {на год} other {на месяц}}) активирован. Сумма: {amount}.",
        en: "The {plan} plan ({period, select, yearly {yearly} other {monthly}}) is now active. Amount: {amount}.",
    }
    /// Notification title: a payment was refunded.
    refund_title() = "notifications.refund.title" {
        uz: "Toʻlov qaytarildi",
        ru: "Платёж возвращён",
        en: "Payment refunded",
    }
    /// Notification text: a payment was refunded; `amount` is the sum returned.
    refund_body(amount) = "notifications.refund.body" {
        uz: "{amount} qaytarildi. Tarifingiz holati yangilandi.",
        ru: "Возвращено: {amount}. Статус вашего тарифа обновлён.",
        en: "{amount} has been refunded. Your plan status has been updated.",
    }
    /// Notification title: someone replied to the user's forum thread.
    forum_title() = "notifications.forum.title" {
        uz: "Forumda javob",
        ru: "Ответ на форуме",
        en: "Reply in the forum",
    }
    /// Notification text: `who` (a display name) replied to the user's thread `thread`.
    forum_body(who, thread) = "notifications.forum.body" {
        uz: "{who} savolingizga javob berdi: «{thread}»",
        ru: "{who} ответил(а) на ваш вопрос: «{thread}»",
        en: "{who} replied to your question: “{thread}”",
    }
    /// Notification text: `who` replied; the thread's title is not known.
    forum_body_no_thread(who) = "notifications.forum.body-no-thread" {
        uz: "{who} savolingizga javob berdi",
        ru: "{who} ответил(а) на ваш вопрос",
        en: "{who} replied to your question",
    }
    /// Notification text: a reply to the thread `thread`; the replier's name is not known.
    forum_body_no_name(thread) = "notifications.forum.body-no-name" {
        uz: "Savolingizga javob berildi: «{thread}»",
        ru: "На ваш вопрос ответили: «{thread}»",
        en: "Your question has a reply: “{thread}”",
    }
    /// Notification text: a reply; neither the replier nor the thread is known.
    forum_body_bare() = "notifications.forum.body-bare" {
        uz: "Savolingizga javob berildi",
        ru: "На ваш вопрос ответили",
        en: "Your question has a reply",
    }
    /// Notification title: a teacher assigned a course or lesson to the user's class.
    assignment_title() = "notifications.assignment.title" {
        uz: "Yangi topshiriq",
        ru: "Новое задание",
        en: "New assignment",
    }
    /// Notification text: a new assignment `title` in the class `class`, due at `due`.
    assignment_body_due(class, title, due) = "notifications.assignment.body-due" {
        uz: "«{class}» sinfida yangi topshiriq: «{title}». Muddat: {due} (Toshkent vaqti).",
        ru: "Новое задание в классе «{class}»: «{title}». Срок: {due} (по ташкентскому времени).",
        en: "New assignment in the “{class}” class: “{title}”. Due: {due} (Tashkent time).",
    }
    /// Notification text: a new assignment without a deadline.
    assignment_body(class, title) = "notifications.assignment.body" {
        uz: "«{class}» sinfida yangi topshiriq: «{title}».",
        ru: "Новое задание в классе «{class}»: «{title}».",
        en: "New assignment in the “{class}” class: “{title}”.",
    }
    /// Notification title: a teacher posted an announcement in the user's class.
    announcement_title() = "notifications.announcement.title" {
        uz: "Yangi eʼlon",
        ru: "Новое объявление",
        en: "New announcement",
    }
    /// Notification text: an announcement in the class `class`.
    announcement_body(class) = "notifications.announcement.body" {
        uz: "«{class}» sinfida oʻqituvchi yangi eʼlon joyladi.",
        ru: "Преподаватель опубликовал объявление в классе «{class}».",
        en: "The teacher posted an announcement in the “{class}” class.",
    }
    /// Notification title: an assignment is due soon and the user has not completed it.
    deadline_title() = "notifications.deadline.title" {
        uz: "Topshiriq muddati yaqin",
        ru: "Скоро срок сдачи задания",
        en: "Assignment due soon",
    }
    /// Notification text: the assignment `title` in `class` is due at `due`, less than `hours`
    /// hours from now.
    deadline_body(class, title, hours, due) = "notifications.deadline.body" {
        uz: "«{class}» sinfidagi «{title}» topshirigʻiga {hours} soatdan kam qoldi. Muddat: {due} (Toshkent vaqti).",
        ru: "До срока задания «{title}» в классе «{class}» осталось меньше {hours, plural, one {# часа} few {# часов} many {# часов} other {# часа}}. Срок: {due} (по ташкентскому времени).",
        en: "Less than {hours, plural, one {# hour} other {# hours}} left for the “{title}” assignment in the “{class}” class. Due: {due} (Tashkent time).",
    }
    /// Notification title: a live lesson the user set a reminder for went on air.
    live_title() = "notifications.live.title" {
        uz: "Jonli dars boshlandi",
        ru: "Живой урок начался",
        en: "Live lesson started",
    }
    /// Notification text: the live lesson `title` is on air.
    live_body(title) = "notifications.live.body" {
        uz: "«{title}» jonli darsi efirda. Qoʻshiling!",
        ru: "Живой урок «{title}» в эфире. Присоединяйтесь!",
        en: "The live lesson “{title}” is on air. Join in!",
    }
    /// E-mail of a notification: the first line, to the user `name`.
    email_greeting(name) = "notifications.email.greeting" {
        uz: "Assalomu alaykum, {name}!",
        ru: "Здравствуйте, {name}!",
        en: "Hello {name},",
    }
    /// E-mail of a notification: the first line when the user has no name.
    email_greeting_anonymous() = "notifications.email.greeting-anonymous" {
        uz: "Assalomu alaykum!",
        ru: "Здравствуйте!",
        en: "Hello,",
    }
    /// E-mail of a notification: the closing lines; `all` and `settings` are links to the
    /// notifications page and the settings page.
    email_footer(all, settings) = "notifications.email.footer" {
        uz: "Barcha bildirishnomalar: {all}\nBildirishnomalarni sozlash: {settings}\n\n— KubeSec",
        ru: "Все уведомления: {all}\nНастройка уведомлений: {settings}\n\n— KubeSec",
        en: "All notifications: {all}\nNotification settings: {settings}\n\n— KubeSec",
    }
    /// Problem detail: `PUT /api/v1/me/notification-preferences` lists the key `key` twice.
    duplicate_key(key) = "notifications.duplicate-key" {
        uz: "{key} kaliti bir necha marta berilgan.",
        ru: "Ключ {key} указан несколько раз.",
        en: "The key {key} is given more than once.",
    }
}

/// The texts a stored notification may name (its own and the platform's plan names).
pub fn stored() -> [&'static [&'static platform::text::Text]; 2] {
    [ALL, platform::texts::ALL]
}
