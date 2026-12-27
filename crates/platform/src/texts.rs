//! The platform's texts: problem titles, the details and field messages every module shares
//! (D-200, D-201).

crate::texts! {
    /// Problem title (400): the request is malformed.
    title_bad_request() = "platform.title.bad-request" {
        uz: "Notoʻgʻri soʻrov",
        ru: "Некорректный запрос",
        en: "Bad request",
    }
    /// Problem title (401): no or an invalid access token.
    title_unauthorized() = "platform.title.unauthorized" {
        uz: "Kirish talab qilinadi",
        ru: "Требуется вход",
        en: "Sign-in required",
    }
    /// Problem title (403): signed in, but not allowed.
    title_forbidden() = "platform.title.forbidden" {
        uz: "Ruxsat yoʻq",
        ru: "Доступ запрещён",
        en: "Not allowed",
    }
    /// Problem title (403): an administrator blocked the account.
    title_account_blocked() = "platform.title.account-blocked" {
        uz: "Hisob bloklangan",
        ru: "Аккаунт заблокирован",
        en: "Account blocked",
    }
    /// Problem title (403): the closed beta is on and the account came without an invitation.
    title_invite_only() = "platform.title.invite-only" {
        uz: "Kirish faqat taklif bilan",
        ru: "Доступ только по приглашению",
        en: "By invitation only",
    }
    /// Problem title (403): the email address is not confirmed yet.
    title_email_unverified() = "platform.title.email-unverified" {
        uz: "Email tasdiqlanmagan",
        ru: "Email не подтверждён",
        en: "Email not confirmed",
    }
    /// Problem title (404).
    title_not_found() = "platform.title.not-found" {
        uz: "Topilmadi",
        ru: "Не найдено",
        en: "Not found",
    }
    /// Problem title (410): gone for good.
    title_gone() = "platform.title.gone" {
        uz: "Endi mavjud emas",
        ru: "Больше недоступно",
        en: "No longer available",
    }
    /// Problem title (409): the current state does not allow it.
    title_conflict() = "platform.title.conflict" {
        uz: "Hozir buni bajarib boʻlmaydi",
        ru: "Сейчас это невозможно",
        en: "Not possible right now",
    }
    /// Problem title (413): the request body is larger than the route takes.
    title_payload_too_large() = "platform.title.payload-too-large" {
        uz: "Soʻrov hajmi juda katta",
        ru: "Запрос слишком большой",
        en: "Request too large",
    }
    /// Problem title (415): the body is not of a type the route takes.
    title_unsupported_media_type() = "platform.title.unsupported-media-type" {
        uz: "Fayl turi qabul qilinmaydi",
        ru: "Тип файла не принимается",
        en: "File type not accepted",
    }
    /// Problem title (422): fields are invalid (`errors` lists them).
    title_validation() = "platform.title.validation" {
        uz: "Maʼlumotlar notoʻgʻri",
        ru: "Данные заполнены неверно",
        en: "Invalid data",
    }
    /// Problem title (422): a business rule refuses the request.
    title_unprocessable() = "platform.title.unprocessable" {
        uz: "Soʻrovni bajarib boʻlmaydi",
        ru: "Запрос невозможно выполнить",
        en: "Request cannot be processed",
    }
    /// Problem title (402): the plan does not include this.
    title_plan_required() = "platform.title.plan-required" {
        uz: "Tarifingizga kirmaydi",
        ru: "Не входит в ваш тариф",
        en: "Not included in your plan",
    }
    /// Problem title (429).
    title_rate_limited() = "platform.title.rate-limited" {
        uz: "Soʻrovlar juda koʻp",
        ru: "Слишком много запросов",
        en: "Too many requests",
    }
    /// Problem title (501): a part a later step builds.
    title_not_implemented() = "platform.title.not-implemented" {
        uz: "Hali tayyor emas",
        ru: "Пока не готово",
        en: "Not available yet",
    }
    /// Problem title (503): a service the request needs does not answer or is not set up.
    title_unavailable() = "platform.title.unavailable" {
        uz: "Xizmat vaqtincha ishlamayapti",
        ru: "Сервис временно недоступен",
        en: "Service unavailable",
    }
    /// Problem title (500).
    title_internal() = "platform.title.internal" {
        uz: "Ichki xatolik",
        ru: "Внутренняя ошибка",
        en: "Internal error",
    }

    /// Problem detail (422): the fields in `errors` are invalid.
    fields_invalid() = "platform.fields-invalid" {
        uz: "Baʼzi maydonlar notoʻgʻri toʻldirilgan.",
        ru: "Некоторые поля заполнены неверно.",
        en: "One or more fields are invalid.",
    }
    /// Problem detail (403): any request of a blocked account.
    account_blocked() = "platform.account-blocked" {
        uz: "Bu hisob bloklangan. Qoʻllab-quvvatlash xizmatiga murojaat qiling.",
        ru: "Этот аккаунт заблокирован. Обратитесь в поддержку.",
        en: "This account is blocked. Contact support.",
    }
    /// Problem detail (403): any request of a new account that nobody invited, while the closed
    /// beta is on.
    invite_only() = "platform.invite-only" {
        uz: "KubeSec yopiq beta sinovida. Bu hisob uchun taklif yoʻq: taklif kodi bilan roʻyxatdan oʻting.",
        ru: "KubeSec в режиме закрытой беты. У этого аккаунта нет приглашения: зарегистрируйтесь с кодом приглашения.",
        en: "KubeSec is in a closed beta. This account has no invitation: sign up with an invite code.",
    }
    /// Problem detail (403): something that needs a confirmed email address (labs).
    email_unverified() = "platform.email-unverified" {
        uz: "Email manzilingizni biz yuborgan havola orqali tasdiqlang.",
        ru: "Подтвердите email по ссылке из нашего письма.",
        en: "Confirm your email address with the link we sent you.",
    }
    /// Problem detail (404): a row the request names does not exist.
    resource_not_found() = "platform.resource-not-found" {
        uz: "Soʻralgan maʼlumot topilmadi.",
        ru: "Запрошенные данные не найдены.",
        en: "The requested item was not found.",
    }
    /// Problem detail (404): an address the API does not have.
    no_such_endpoint() = "platform.no-such-endpoint" {
        uz: "APIʼda bunday manzil yoʻq.",
        ru: "В API нет такого адреса.",
        en: "The API has no such address.",
    }
    /// Problem detail (400): a JSON body sent without `Content-Type: application/json`.
    json_content_type() = "platform.json-content-type" {
        uz: "Soʻrov tanasi JSON boʻlishi kerak (Content-Type: application/json).",
        ru: "Тело запроса должно быть в формате JSON (Content-Type: application/json).",
        en: "The request body must be JSON (Content-Type: application/json).",
    }
    /// Problem detail (400): a body that is not JSON; `reason` is the parser's message.
    body_unreadable(reason) = "platform.body-unreadable" {
        uz: "Soʻrov tanasini oʻqib boʻlmadi: {reason}",
        ru: "Не удалось прочитать тело запроса: {reason}",
        en: "The request body cannot be read: {reason}",
    }
    /// Field message (`body`): JSON of the wrong shape; `reason` is the parser's message.
    body_wrong_shape(reason) = "platform.body-wrong-shape" {
        uz: "Maʼlumotlar tuzilishi notoʻgʻri: {reason}",
        ru: "Неверная структура данных: {reason}",
        en: "The data has the wrong shape: {reason}",
    }
    /// Problem detail (400): a query string that does not fit; `reason` is the parser's message.
    query_invalid(reason) = "platform.query-invalid" {
        uz: "Soʻrov parametrlari notoʻgʻri: {reason}",
        ru: "Неверные параметры запроса: {reason}",
        en: "Invalid query parameters: {reason}",
    }
    /// Problem detail (400): a path parameter that does not fit; `reason` is the parser's
    /// message.
    path_invalid(reason) = "platform.path-invalid" {
        uz: "Manzildagi parametrlar notoʻgʻri: {reason}",
        ru: "Неверные параметры в адресе: {reason}",
        en: "Invalid path parameters: {reason}",
    }
    /// Problem detail (413): a request body over the route's limit; `max` is the limit in bytes.
    body_too_large(max) = "platform.body-too-large" {
        uz: "Soʻrov tanasi koʻpi bilan {max} bayt boʻlishi mumkin.",
        ru: "Тело запроса не может быть больше {max} байт.",
        en: "The request body can be at most {max} bytes.",
    }
    /// Field message (`Idempotency-Key`): a purchase or lab start without the header.
    idempotency_key_required() = "platform.idempotency-key-required" {
        uz: "Idempotency-Key sarlavhasi majburiy.",
        ru: "Заголовок Idempotency-Key обязателен.",
        en: "The Idempotency-Key header is required.",
    }
    /// Field message (`Idempotency-Key`): characters outside visible ASCII.
    idempotency_key_ascii() = "platform.idempotency-key-ascii" {
        uz: "Faqat koʻrinadigan ASCII belgilar boʻlishi mumkin.",
        ru: "Допустимы только видимые символы ASCII.",
        en: "Only visible ASCII characters are allowed.",
    }
    /// Field message (`Idempotency-Key`): wrong length or characters.
    idempotency_key_format(min, max) = "platform.idempotency-key-format" {
        uz: "{min}–{max} ta belgi: A–Z, a–z, 0–9, «-», «_», «.».",
        ru: "От {min} до {max} символов: A–Z, a–z, 0–9, «-», «_», «.».",
        en: "{min} to {max} characters from A–Z, a–z, 0–9, “-”, “_”, “.”.",
    }
    /// Problem detail (503): the sign-in keys cannot be fetched, so no token can be checked.
    sign_in_check_unavailable() = "platform.sign-in-check-unavailable" {
        uz: "Kirishni hozir tekshirib boʻlmadi. Birozdan keyin qayta urinib koʻring.",
        ru: "Сейчас не удаётся проверить вход. Повторите попытку чуть позже.",
        en: "Your sign-in cannot be checked right now. Try again in a moment.",
    }

    /// Field message: a text of the wrong length (forms everywhere).
    length_between(min, max) = "platform.length-between" {
        uz: "Uzunligi {min}–{max} belgi boʻlishi kerak.",
        ru: "Длина должна быть от {min} до {max, plural, one {# символа} few {# символов} many {# символов} other {# символа}}.",
        en: "Must be {min} to {max} characters long.",
    }
    /// Field message: a text that is too long (forms everywhere).
    at_most_chars(max) = "platform.at-most-chars" {
        uz: "Koʻpi bilan {max} ta belgi boʻlishi mumkin.",
        ru: "Не более {max, plural, one {# символа} few {# символов} many {# символов} other {# символа}}.",
        en: "At most {max, plural, one {# character} other {# characters}}.",
    }
    /// Field message: a list that is too long (forms everywhere).
    at_most_items(max) = "platform.at-most-items" {
        uz: "Koʻpi bilan {max} ta element boʻlishi mumkin.",
        ru: "Не более {max, plural, one {# элемента} few {# элементов} many {# элементов} other {# элемента}}.",
        en: "At most {max, plural, one {# item} other {# items}}.",
    }
    /// Field message: a number out of range (forms and query parameters everywhere).
    between(min, max) = "platform.between" {
        uz: "{min} va {max} oraligʻida boʻlishi kerak.",
        ru: "Должно быть от {min} до {max}.",
        en: "Must be between {min} and {max}.",
    }
    /// Field message: a required text left empty.
    not_empty() = "platform.not-empty" {
        uz: "Boʻsh boʻlmasligi kerak.",
        ru: "Не может быть пустым.",
        en: "Must not be empty.",
    }
    /// Field message: a value no rule describes better.
    invalid_value() = "platform.invalid-value" {
        uz: "Qiymat notoʻgʻri.",
        ru: "Неверное значение.",
        en: "Invalid value.",
    }
    /// Field message (`cursor`): a page cursor from another list or a changed filter.
    cursor_invalid() = "platform.cursor-invalid" {
        uz: "Kursor bu roʻyxatga mos emas. Roʻyxatni boshidan oching.",
        ru: "Курсор не подходит для этого списка. Откройте список с начала.",
        en: "The cursor does not fit this list. Open the list from the start.",
    }
    /// Field message (any time field): not an RFC 3339 date and time.
    rfc3339_expected() = "platform.rfc3339-expected" {
        uz: "Sana va vaqt RFC 3339 formatida boʻlishi kerak (2026-12-25T18:00:00+05:00).",
        ru: "Дата и время должны быть в формате RFC 3339 (2026-12-25T18:00:00+05:00).",
        en: "Must be a date and time in RFC 3339 format (2026-12-25T18:00:00+05:00).",
    }

    /// A plan's name (in problem details, notifications and the admin overview): Free.
    plan_free() = "platform.plan.free" {
        uz: "Bepul",
        ru: "Бесплатный",
        en: "Free",
    }
    /// A plan's name: Pro (a product name in every language).
    plan_pro() = "platform.plan.pro" {
        uz: "Pro",
        ru: "Pro",
        en: "Pro",
    }
    /// A plan's name: Team.
    plan_team() = "platform.plan.team" {
        uz: "Jamoa",
        ru: "Команда",
        en: "Team",
    }
}

/// A plan's name, in the reader's language.
pub fn plan_name(plan: crate::vocab::Plan) -> crate::text::Msg {
    match plan {
        crate::vocab::Plan::Free => plan_free(),
        crate::vocab::Plan::Pro => plan_pro(),
        crate::vocab::Plan::Team => plan_team(),
    }
}
