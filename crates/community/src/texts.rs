//! The community module's texts (D-200).

platform::texts! {
    /// Field message (`GET`/`POST /api/v1/threads`, `tag`): not a valid tag.
    tag_invalid(min, max) = "community.tag-invalid" {
        uz: "Uzunligi {min}–{max} belgi boʻlishi kerak: lotin harflari, raqamlar va «-».",
        ru: "Должно быть от {min} до {max, plural, one {# символа} few {# символов} many {# символов} other {# символа}}: латинские буквы, цифры и «-».",
        en: "Must be {min} to {max} characters: Latin letters, digits and “-”.",
    }
    /// Field message (`GET`/`POST /api/v1/comments`, `target`): not a known target form.
    target_format() = "community.target-format" {
        uz: "article:<slug>, doc:<group>/<slug>, thread:<id> yoki lesson:<id> koʻrinishida boʻlishi kerak.",
        ru: "Должно иметь вид article:<slug>, doc:<group>/<slug>, thread:<id> или lesson:<id>.",
        en: "Must be article:<slug>, doc:<group>/<slug>, thread:<id> or lesson:<id>.",
    }
    /// Problem detail (404, `GET /api/v1/threads/{id}`, `POST /api/v1/comments`): no such forum
    /// question, or it is hidden.
    thread_not_found() = "community.thread-not-found" {
        uz: "Forumdagi savol topilmadi.",
        ru: "Вопрос на форуме не найден.",
        en: "Forum question not found.",
    }
    /// Problem detail (404, `POST /api/v1/comments`): no such published article.
    article_not_found() = "community.article-not-found" {
        uz: "Maqola topilmadi.",
        ru: "Статья не найдена.",
        en: "Article not found.",
    }
    /// Problem detail (404, `POST /api/v1/comments`): no such published docs page.
    docs_page_not_found() = "community.docs-page-not-found" {
        uz: "Darslik sahifasi topilmadi.",
        ru: "Страница документации не найдена.",
        en: "Docs page not found.",
    }
    /// Problem detail (404, `POST /api/v1/comments`): no such published lesson.
    lesson_not_found() = "community.lesson-not-found" {
        uz: "Dars topilmadi.",
        ru: "Урок не найден.",
        en: "Lesson not found.",
    }
}
