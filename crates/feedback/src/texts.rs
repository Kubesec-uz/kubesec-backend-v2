//! The feedback module's texts (D-200).

platform::texts! {
    /// Field message (`POST /api/v1/feedback`, `page`): the address belongs to another site.
    page_elsewhere() = "feedback.page-elsewhere" {
        uz: "Bu manzil saytimiz sahifasi emas.",
        ru: "Этот адрес не принадлежит нашему сайту.",
        en: "This address is not a page of this site.",
    }
    /// Field message (`POST /api/v1/feedback`, `screenshot.data`): not base64.
    screenshot_unreadable() = "feedback.screenshot-unreadable" {
        uz: "Rasmni oʻqib boʻlmadi.",
        ru: "Не удалось прочитать изображение.",
        en: "The image could not be read.",
    }
    /// Problem detail (503 `storage-off`, `POST /api/v1/feedback` with a screenshot): the server
    /// has no object storage.
    storage_off() = "feedback.storage-off" {
        uz: "Hozir rasm biriktirib boʻlmaydi. Fikringizni rasmsiz yuboring.",
        ru: "Сейчас нельзя приложить изображение. Отправьте отзыв без него.",
        en: "Images cannot be attached right now. Send your feedback without one.",
    }
    /// Problem detail (503 `storage-unavailable`, `POST /api/v1/feedback` with a screenshot): the
    /// object storage does not answer.
    screenshot_not_stored() = "feedback.screenshot-not-stored" {
        uz: "Rasm saqlanmadi. Fikringizni rasmsiz yuboring yoki birozdan keyin qayta urinib koʻring.",
        ru: "Изображение не сохранилось. Отправьте отзыв без него или повторите попытку чуть позже.",
        en: "The image was not saved. Send your feedback without it, or try again in a moment.",
    }
    /// Problem detail (503 `storage-unavailable`, `GET /api/v1/admin/feedback/{id}/screenshot`):
    /// the object storage does not answer.
    storage_unavailable() = "feedback.storage-unavailable" {
        uz: "Fayl ombori javob bermayapti. Birozdan keyin qayta urinib koʻring.",
        ru: "Хранилище файлов не отвечает. Повторите попытку чуть позже.",
        en: "File storage does not answer. Try again in a moment.",
    }
    /// Problem detail (503 `screenshot-not-deleted`, `DELETE /api/v1/admin/feedback/{id}`): the
    /// object storage did not delete the screenshot.
    screenshot_not_deleted() = "feedback.screenshot-not-deleted" {
        uz: "Rasmni oʻchirib boʻlmadi, shuning uchun xabar ham oʻchirilmadi. Birozdan keyin qayta urinib koʻring.",
        ru: "Не удалось удалить изображение, поэтому сообщение тоже не удалено. Повторите попытку чуть позже.",
        en: "The image could not be deleted, so the message was not deleted either. Try again in a moment.",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn texts_are_complete() {
        let problems = platform::text::check(super::ALL);
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
