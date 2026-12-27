//! The admin module's texts (D-200).

platform::texts! {
    /// Problem detail (404, admin article routes).
    article_not_found() = "admin.article-not-found" {
        uz: "Maqola topilmadi.",
        ru: "Статья не найдена.",
        en: "Article not found.",
    }
    /// Problem detail (404, admin course and exam routes).
    course_not_found() = "admin.course-not-found" {
        uz: "Kurs topilmadi.",
        ru: "Курс не найден.",
        en: "Course not found.",
    }
    /// Problem detail (404, admin lesson and progress routes).
    lesson_not_found() = "admin.lesson-not-found" {
        uz: "Dars topilmadi.",
        ru: "Урок не найден.",
        en: "Lesson not found.",
    }
    /// Problem detail (404, admin exam routes).
    exam_not_found() = "admin.exam-not-found" {
        uz: "Imtihon topilmadi.",
        ru: "Экзамен не найден.",
        en: "Exam not found.",
    }
    /// Problem detail (404, admin exam question routes).
    question_not_found() = "admin.question-not-found" {
        uz: "Savol topilmadi.",
        ru: "Вопрос не найден.",
        en: "Question not found.",
    }
    /// Field message (`POST /api/v1/admin/exams`, `courseId`): no course has this id.
    no_such_course() = "admin.no-such-course" {
        uz: "Bunday kurs yoʻq.",
        ru: "Такого курса нет.",
        en: "There is no such course.",
    }
    /// Problem detail (404, admin user routes): no account with this id.
    user_not_found() = "admin.user-not-found" {
        uz: "Foydalanuvchi topilmadi.",
        ru: "Пользователь не найден.",
        en: "User not found.",
    }
    /// Problem detail (404, admin feedback routes).
    feedback_not_found() = "admin.feedback-not-found" {
        uz: "Fikr topilmadi.",
        ru: "Отзыв не найден.",
        en: "Feedback not found.",
    }
    /// Problem detail (404, `GET /api/v1/admin/feedback/{id}/screenshot`): the message has no
    /// image, or it never arrived.
    feedback_without_screenshot() = "admin.feedback-without-screenshot" {
        uz: "Bu fikrda rasm yoʻq.",
        ru: "К этому отзыву нет изображения.",
        en: "This feedback has no image.",
    }
    /// Problem detail (404, admin invite code routes): no code with this id, or it is revoked
    /// already.
    invite_code_not_found() = "admin.invite-code-not-found" {
        uz: "Taklif kodi topilmadi yoki allaqachon bekor qilingan.",
        ru: "Код приглашения не найден или уже отозван.",
        en: "Invite code not found, or already revoked.",
    }
    /// Problem detail (404, `POST /api/v1/admin/certificates/{id}/revoke`).
    certificate_not_found() = "admin.certificate-not-found" {
        uz: "Sertifikat topilmadi.",
        ru: "Сертификат не найден.",
        en: "Certificate not found.",
    }
    /// Problem detail (404, `POST /api/v1/admin/threads/{id}/hide`): no forum thread with this id.
    thread_not_found() = "admin.thread-not-found" {
        uz: "Mavzu topilmadi.",
        ru: "Тема не найдена.",
        en: "Thread not found.",
    }
    /// Problem detail (404, `POST /api/v1/admin/comments/{id}/hide`).
    comment_not_found() = "admin.comment-not-found" {
        uz: "Izoh topilmadi.",
        ru: "Комментарий не найден.",
        en: "Comment not found.",
    }
    /// Problem detail (404, admin live lesson routes).
    live_lesson_not_found() = "admin.live-lesson-not-found" {
        uz: "Jonli dars topilmadi.",
        ru: "Живой урок не найден.",
        en: "Live lesson not found.",
    }
    /// Problem detail (404, admin payment routes).
    payment_not_found() = "admin.payment-not-found" {
        uz: "Toʻlov topilmadi.",
        ru: "Платёж не найден.",
        en: "Payment not found.",
    }
    /// Problem detail (404, `POST /api/v1/admin/users/{id}/lessons/{lesson_id}/complete`): the
    /// user is not enrolled in the lesson's course.
    enrollment_not_found() = "admin.enrollment-not-found" {
        uz: "Foydalanuvchi bu kursga yozilmagan.",
        ru: "Пользователь не записан на этот курс.",
        en: "The user is not enrolled in this course.",
    }
    /// Field message (`POST /api/v1/admin/live`, `PATCH /api/v1/admin/live/{id}`, `classId`): no
    /// class has this id.
    no_such_class() = "admin.no-such-class" {
        uz: "Bunday sinf yoʻq.",
        ru: "Такого класса нет.",
        en: "There is no such class.",
    }
    /// Field message (`POST /api/v1/admin/live`, `teacherId`): no account has this id.
    no_such_account() = "admin.no-such-account" {
        uz: "Bunday hisob yoʻq.",
        ru: "Такого аккаунта нет.",
        en: "There is no such account.",
    }
    /// Problem detail (503, admin user routes): the sign-in service's user administration is not
    /// set up on this server.
    user_management_off() = "admin.user-management-off" {
        uz: "Bu serverda foydalanuvchilarni boshqarish sozlanmagan.",
        ru: "На этом сервере управление пользователями не настроено.",
        en: "User management is not set up on this server.",
    }
    /// Problem detail (409, `POST /api/v1/admin/users`): the email belongs to an account.
    email_taken() = "admin.email-taken" {
        uz: "Bu email bilan hisob allaqachon bor.",
        ru: "Аккаунт с этим email уже есть.",
        en: "An account with this email exists already.",
    }
    /// Problem detail (422, admin user routes): the sign-in service refused the data; `reason` is
    /// its own message.
    identity_rejected(reason) = "admin.identity-rejected" {
        uz: "Kirish xizmati maʼlumotlarni qabul qilmadi: {reason}",
        ru: "Сервис входа не принял данные: {reason}",
        en: "The sign-in service refused the data: {reason}",
    }
    /// Problem detail (503, admin user routes): the sign-in service did not answer.
    identity_unavailable() = "admin.identity-unavailable" {
        uz: "Kirish xizmati javob bermadi. Qayta urinib koʻring.",
        ru: "Сервис входа не ответил. Повторите попытку.",
        en: "The sign-in service did not answer. Try again.",
    }
    /// Field message (`POST /api/v1/admin/users`, `email`): not an email address.
    email_invalid() = "admin.email-invalid" {
        uz: "Bu email manzili emas.",
        ru: "Это не адрес email.",
        en: "This is not an email address.",
    }
    /// Problem detail (422, `POST /api/v1/admin/users/{id}/block`): an administrator's own account.
    cannot_block_self() = "admin.cannot-block-self" {
        uz: "Administrator oʻzini bloklay olmaydi.",
        ru: "Администратор не может заблокировать сам себя.",
        en: "Administrators cannot block themselves.",
    }
    /// Problem detail (422, `PUT /api/v1/admin/users/{id}/roles`): an administrator's own admin role.
    cannot_drop_own_admin() = "admin.cannot-drop-own-admin" {
        uz: "Administrator oʻzidan administrator rolini ololmaydi.",
        ru: "Администратор не может снять с себя роль администратора.",
        en: "Administrators cannot take away their own administrator role.",
    }
    /// Problem detail (409, `POST /api/v1/admin/users/{id}/invite`): the person has signed in.
    not_waiting_for_first_sign_in() = "admin.not-waiting-for-first-sign-in" {
        uz: "Bu hisob birinchi kirishni kutmayapti.",
        ru: "Этот аккаунт не ожидает первого входа.",
        en: "This account is not waiting for its first sign-in.",
    }
    /// Problem detail (503, admin page and media routes): editable pages are not set up here.
    pages_off() = "admin.pages-off" {
        uz: "Bu serverda sahifalar tahriri sozlanmagan.",
        ru: "На этом сервере редактирование страниц не настроено.",
        en: "Page editing is not set up on this server.",
    }
    /// Problem detail (503, content routes of administrators and teachers): lessons and docs
    /// editing is not set up here.
    content_off() = "admin.content-off" {
        uz: "Bu serverda darslar va hujjatlar tahriri sozlanmagan.",
        ru: "На этом сервере редактирование уроков и документации не настроено.",
        en: "Editing of lessons and docs is not set up on this server.",
    }
    /// Problem detail (503, admin visual lesson routes): visual lessons are not set up here.
    visual_lessons_off() = "admin.visual-lessons-off" {
        uz: "Bu serverda vizual darslar tahriri sozlanmagan.",
        ru: "На этом сервере редактирование визуальных уроков не настроено.",
        en: "Editing of visual lessons is not set up on this server.",
    }
    /// Problem detail (503, the teacher's home page and the teachers' public pages): they are
    /// not set up here.
    teaching_off() = "admin.teaching-off" {
        uz: "Bu serverda oʻqituvchi sahifalari sozlanmagan.",
        ru: "На этом сервере страницы преподавателя не настроены.",
        en: "The teacher pages are not set up on this server.",
    }
    /// Problem detail (503, admin lab template routes): lab templates are not set up here.
    lab_templates_off() = "admin.lab-templates-off" {
        uz: "Bu serverda lab shablonlari sozlanmagan.",
        ru: "На этом сервере шаблоны лабораторных не настроены.",
        en: "Lab templates are not set up on this server.",
    }
    /// Field message (admin lab template routes): an error in the template at a position;
    /// `reason` is the validator's message.
    template_error_at(line, column, reason) = "admin.template-error-at" {
        uz: "{line}-qator, {column}-ustun: {reason}",
        ru: "Строка {line}, столбец {column}: {reason}",
        en: "Line {line}, column {column}: {reason}",
    }
    /// Field message (admin lab template routes): an error in the template; `reason` is the
    /// validator's message.
    template_error(reason) = "admin.template-error" {
        uz: "Shablonda xato: {reason}",
        ru: "Ошибка в шаблоне: {reason}",
        en: "Template error: {reason}",
    }
    /// Problem detail (409, admin YouTube routes): YouTube is not set up on this server.
    youtube_off() = "admin.youtube-off" {
        uz: "Bu serverda YouTube sozlanmagan (YOUTUBE_CLIENT_ID, YOUTUBE_CLIENT_SECRET).",
        ru: "На этом сервере YouTube не настроен (YOUTUBE_CLIENT_ID, YOUTUBE_CLIENT_SECRET).",
        en: "YouTube is not set up on this server (YOUTUBE_CLIENT_ID, YOUTUBE_CLIENT_SECRET).",
    }
    /// Problem detail (503, admin YouTube routes): Google cannot be reached.
    google_unreachable() = "admin.google-unreachable" {
        uz: "Google bilan bogʻlanib boʻlmadi. Keyinroq urinib koʻring.",
        ru: "Не удаётся связаться с Google. Попробуйте позже.",
        en: "Google cannot be reached. Try again later.",
    }
    /// Field message (`GET /api/v1/admin/comments/rights`, `target`): the format of a target.
    target_format() = "admin.target-format" {
        uz: "article:'{slug}', doc:'{group}/{slug}', thread:'{id}' yoki lesson:'{id}' boʻlishi kerak.",
        ru: "Должно быть article:'{slug}', doc:'{group}/{slug}', thread:'{id}' или lesson:'{id}'.",
        en: "Must be article:'{slug}', doc:'{group}/{slug}', thread:'{id}' or lesson:'{id}'.",
    }
    /// Problem detail (409, `POST /api/v1/admin/users/{id}/lessons/{lesson_id}/complete`).
    lesson_finished_already() = "admin.lesson-finished-already" {
        uz: "Bu dars allaqachon tugatilgan deb hisoblanadi.",
        ru: "Этот урок уже засчитан как пройденный.",
        en: "This lesson counts as finished already.",
    }
    /// Problem detail (409, `POST /api/v1/admin/payments/{id}/refund`): the order is not paid.
    refund_only_paid() = "admin.refund-only-paid" {
        uz: "Faqat toʻlangan buyurtmani qaytarish mumkin.",
        ru: "Вернуть можно только оплаченный заказ.",
        en: "Only a paid order can be refunded.",
    }
    /// Problem detail (409, `POST /api/v1/admin/payments/{id}/refund`): refunds through the API
    /// work in sandbox mode only.
    refund_sandbox_only() = "admin.refund-sandbox-only" {
        uz: "Bu yerdan faqat sinov rejimida qaytarish mumkin. Bu toʻlovni provayder kabinetida qaytaring.",
        ru: "Отсюда вернуть платёж можно только в тестовом режиме. Верните этот платёж в кабинете провайдера.",
        en: "Refunds from here work in sandbox mode only. Refund this payment in the provider's dashboard.",
    }
    /// Problem detail (409, `POST /api/v1/admin/payments/{id}/refund`): the provider refused;
    /// `reason` is one of the `refusal_*` texts (D-217).
    refund_refused(reason) = "admin.refund-refused" {
        uz: "Provayder qaytarishni rad etdi: {reason}",
        ru: "Провайдер отклонил возврат: {reason}",
        en: "The provider refused the refund: {reason}",
    }
    /// `refund_refused`'s reason: the merchant's balance at the provider is too low.
    refusal_insufficient_funds() = "admin.refusal-insufficient-funds" {
        uz: "provayderdagi hisobda mablagʻ yetarli emas.",
        ru: "на счёте у провайдера недостаточно средств.",
        en: "the balance at the provider is too low.",
    }
    /// `refund_refused`'s reason: the payment is too old to refund.
    refusal_too_late() = "admin.refusal-too-late" {
        uz: "toʻlovni qaytarish muddati oʻtgan.",
        ru: "срок возврата этого платежа истёк.",
        en: "the payment is too old to refund.",
    }
    /// `refund_refused`'s reason: the provider does not refund this payment.
    refusal_not_refundable() = "admin.refusal-not-refundable" {
        uz: "bu toʻlovni qaytarib boʻlmaydi.",
        ru: "этот платёж нельзя вернуть.",
        en: "this payment cannot be refunded.",
    }
    /// `refund_refused`'s reason: any other answer (the provider's words are in the log).
    refusal_other() = "admin.refusal-other" {
        uz: "sabab nomaʼlum (provayder javobi server jurnalida).",
        ru: "причина неизвестна (ответ провайдера — в журнале сервера).",
        en: "unknown reason (the provider's answer is in the server log).",
    }
    /// Problem detail (503, `POST /api/v1/admin/payments/{id}/refund`): the outcome is unknown.
    refund_unknown() = "admin.refund-unknown" {
        uz: "Provayder javob bermadi. Qaytarishni yakunlash uchun qayta urinib koʻring.",
        ru: "Провайдер не ответил. Повторите попытку, чтобы завершить возврат.",
        en: "The provider did not answer. Try again to finish the refund.",
    }

    /// Problem detail (404, `GET /api/v1/admin/exports/{id}` and its file): unknown, expired
    /// or another administrator's export.
    export_not_found() = "admin.export-not-found" {
        uz: "Eksport topilmadi.",
        ru: "Экспорт не найден.",
        en: "Export not found.",
    }
    /// Problem detail (409, `GET /api/v1/admin/exports/{id}/file`): the worker has not made it
    /// yet.
    export_not_ready() = "admin.export-not-ready" {
        uz: "Eksport hali tayyor emas.",
        ru: "Экспорт ещё не готов.",
        en: "The export is not ready yet.",
    }

    /// CSV header (payments and accounts exports): the row's id.
    csv_id() = "admin.csv.id" {
        uz: "ID",
        ru: "ID",
        en: "ID",
    }
    /// CSV header (payments export): when the order was made.
    csv_created_at() = "admin.csv.created-at" {
        uz: "Yaratilgan vaqti",
        ru: "Дата создания",
        en: "Created",
    }
    /// CSV header (payments export): the buyer's account id.
    csv_user_id() = "admin.csv.user-id" {
        uz: "Foydalanuvchi ID",
        ru: "ID пользователя",
        en: "User ID",
    }
    /// CSV header (payments export): the buyer's display name.
    csv_user_name() = "admin.csv.user-name" {
        uz: "Foydalanuvchi",
        ru: "Пользователь",
        en: "User",
    }
    /// CSV header (payments and accounts exports): the email address.
    csv_email() = "admin.csv.email" {
        uz: "Email",
        ru: "Email",
        en: "Email",
    }
    /// CSV header (payments and accounts exports): the plan.
    csv_plan() = "admin.csv.plan" {
        uz: "Tarif",
        ru: "Тариф",
        en: "Plan",
    }
    /// CSV header (payments export): monthly or yearly.
    csv_period() = "admin.csv.period" {
        uz: "Davr",
        ru: "Период",
        en: "Period",
    }
    /// CSV header (payments export): Payme or Click.
    csv_provider() = "admin.csv.provider" {
        uz: "Toʻlov tizimi",
        ru: "Платёжная система",
        en: "Payment provider",
    }
    /// CSV header (payments export): the sum, in soʻm with two decimals.
    csv_amount() = "admin.csv.amount" {
        uz: "Summa (soʻm)",
        ru: "Сумма (сум)",
        en: "Amount (UZS)",
    }
    /// CSV header (payments and accounts exports): the order's or account's status.
    csv_status() = "admin.csv.status" {
        uz: "Holat",
        ru: "Статус",
        en: "Status",
    }
    /// CSV header (accounts export): when the profile was created.
    csv_registered_at() = "admin.csv.registered-at" {
        uz: "Roʻyxatdan oʻtgan vaqti",
        ru: "Дата регистрации",
        en: "Signed up",
    }
    /// CSV header (accounts export): the display name.
    csv_name() = "admin.csv.name" {
        uz: "Ism",
        ru: "Имя",
        en: "Name",
    }

    /// Admin overview (`GET /api/v1/admin/overview`, recent events): a paid subscription;
    /// `who` is the buyer's display name as stored, `plan` the plan's name.
    recent_subscription(who, plan) = "admin.recent-subscription" {
        uz: "{who} «{plan}» tarifiga obuna boʻldi",
        ru: "{who}: оформлена подписка «{plan}»",
        en: "{who} subscribed to the {plan} plan",
    }
    /// Admin overview (`GET /api/v1/admin/overview`, recent events): a paid subscription of an
    /// account without a profile.
    recent_subscription_someone(plan) = "admin.recent-subscription-someone" {
        uz: "Foydalanuvchi «{plan}» tarifiga obuna boʻldi",
        ru: "Оформлена подписка «{plan}»",
        en: "Someone subscribed to the {plan} plan",
    }
}
