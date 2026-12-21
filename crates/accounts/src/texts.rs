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
}
