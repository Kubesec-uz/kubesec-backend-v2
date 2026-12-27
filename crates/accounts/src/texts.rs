//! The accounts module's texts (D-200).

platform::texts! {
    /// Field message (`PATCH /api/v1/me`, `githubUsername`): not a GitHub username.
    github_username_invalid() = "accounts.github-username-invalid" {
        uz: "Bu GitHub foydalanuvchi nomi emas.",
        ru: "Это не имя пользователя GitHub.",
        en: "This is not a GitHub username.",
    }
    /// Field message (`PATCH /api/v1/me`, a name, headline, city or skill): control characters
    /// such as a line break.
    no_control_characters() = "accounts.no-control-characters" {
        uz: "Qator koʻchirish va boshqa boshqaruv belgilari boʻlmasligi kerak.",
        ru: "Не должно быть переносов строк и других управляющих символов.",
        en: "Must not contain line breaks or other control characters.",
    }
    /// Field message (`PUT /api/v1/teach/profile`, `slug`): not an address for a teacher's page.
    teacher_slug_invalid() = "accounts.teacher-slug-invalid" {
        uz: "Manzil 3–41 ta belgidan iborat boʻlishi kerak: kichik lotin harflari, raqamlar va chiziqcha; chiziqcha bilan boshlanmaydi.",
        ru: "Адрес должен состоять из 3–41 символа: строчные латинские буквы, цифры и дефис; не начинается с дефиса.",
        en: "The address must be 3 to 41 characters: lowercase Latin letters, digits and hyphens; it cannot start with a hyphen.",
    }
    /// Problem detail (409 `slug-taken`, `PUT /api/v1/teach/profile`): another teacher's page has
    /// the address.
    teacher_slug_taken() = "accounts.teacher-slug-taken" {
        uz: "Bu manzil band. Boshqasini tanlang.",
        ru: "Этот адрес занят. Выберите другой.",
        en: "This address is taken. Choose another one.",
    }
    /// Problem detail (404, `GET /api/v1/teachers/{slug}`, `POST
    /// /api/v1/admin/teachers/{user_id}/hide`): no teacher's page is there.
    teacher_profile_not_found() = "accounts.teacher-profile-not-found" {
        uz: "Oʻqituvchi sahifasi topilmadi.",
        ru: "Страница преподавателя не найдена.",
        en: "Teacher page not found.",
    }
    /// Field message (`PUT /api/v1/teach/profile`, `photoMediaId`): no uploaded image has the id.
    teacher_photo_unknown() = "accounts.teacher-photo-unknown" {
        uz: "Bu id bilan yuklangan rasm yoʻq.",
        ru: "Загруженного изображения с таким id нет.",
        en: "There is no uploaded image with this id.",
    }
    /// Problem detail (409, `POST /api/v1/me/email-verification`): the address is confirmed.
    email_confirmed_already() = "accounts.email-confirmed-already" {
        uz: "Email manzilingiz allaqachon tasdiqlangan.",
        ru: "Ваш email уже подтверждён.",
        en: "Your email address is confirmed already.",
    }
    /// Problem detail (503, `POST /api/v1/me/email-verification`): no sign-in service is set up
    /// to send the message.
    email_confirmation_off() = "accounts.email-confirmation-off" {
        uz: "Bu serverda email tasdiqlash sozlanmagan.",
        ru: "На этом сервере подтверждение email не настроено.",
        en: "Email confirmation is not set up on this server.",
    }
    /// Problem detail (503, `POST /api/v1/me/email-verification`): the sign-in service did not
    /// answer.
    email_confirmation_unavailable() = "accounts.email-confirmation-unavailable" {
        uz: "Tasdiqlash xatini hozir yuborib boʻlmadi. Birozdan keyin qayta urinib koʻring.",
        ru: "Сейчас не удаётся отправить письмо для подтверждения. Повторите попытку чуть позже.",
        en: "The confirmation email cannot be sent right now. Try again in a moment.",
    }
    /// Problem detail (503, starting a lab): whether the email is confirmed cannot be asked.
    email_confirmation_check_unavailable() = "accounts.email-confirmation-check-unavailable" {
        uz: "Email tasdiqlanganini hozir tekshirib boʻlmadi. Birozdan keyin qayta urinib koʻring.",
        ru: "Сейчас не удаётся проверить, подтверждён ли email. Повторите попытку чуть позже.",
        en: "Whether your email address is confirmed cannot be checked right now. Try again in a moment.",
    }
    /// Problem detail (422 `invite-code-invalid`, `POST /api/v1/sign-up`): the code is unknown,
    /// used up, expired or revoked; the text does not say which.
    invite_code_invalid() = "accounts.invite-code-invalid" {
        uz: "Taklif kodi yaroqsiz: u xato yozilgan, muddati tugagan yoki allaqachon ishlatilgan boʻlishi mumkin.",
        ru: "Код приглашения не подходит: возможно, в нём опечатка, срок истёк или он уже использован.",
        en: "This invite code does not work: it may be mistyped, expired or already used.",
    }
    /// Problem detail (404 `sign-up-off`, `POST /api/v1/sign-up`): the closed beta is off, people
    /// register on the sign-in page.
    sign_up_by_code_off() = "accounts.sign-up-by-code-off" {
        uz: "Hozir taklif kodi kerak emas: odatdagidek roʻyxatdan oʻting.",
        ru: "Код приглашения сейчас не нужен: зарегистрируйтесь обычным способом.",
        en: "No invite code is needed now: sign up the usual way.",
    }
    /// Problem detail (503, `POST /api/v1/sign-up`, and any request of a new account during the
    /// closed beta): the sign-in service does not answer.
    sign_up_unavailable() = "accounts.sign-up-unavailable" {
        uz: "Hozir hisob ochib boʻlmadi. Birozdan keyin qayta urinib koʻring.",
        ru: "Сейчас не удаётся создать аккаунт. Повторите попытку чуть позже.",
        en: "An account cannot be created right now. Try again in a moment.",
    }
    /// Problem detail (422, `POST /api/v1/sign-up`): the sign-in service refused the name or the
    /// email address.
    sign_up_refused() = "accounts.sign-up-refused" {
        uz: "Ism yoki email manzili qabul qilinmadi. Ularni tekshirib, qayta urinib koʻring.",
        ru: "Имя или email не приняты. Проверьте их и попробуйте ещё раз.",
        en: "The name or the email address was not accepted. Check them and try again.",
    }
    /// Field message (`POST /api/v1/sign-up`, `name`): a character a name cannot have.
    name_invalid() = "accounts.name-invalid" {
        uz: "Ismda maxsus belgilar boʻlmasligi kerak.",
        ru: "В имени не должно быть специальных символов.",
        en: "A name cannot contain special characters.",
    }
    /// Field message (`POST /api/v1/sign-up`, `email`): not an email address.
    email_invalid() = "accounts.email-invalid" {
        uz: "Bu email manzili emas.",
        ru: "Это не email.",
        en: "This is not an email address.",
    }
}
