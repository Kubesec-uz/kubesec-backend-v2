//! The catalog module's texts (D-200): problems of the public catalogue and of course and
//! article editing in the admin app.

platform::texts! {
    /// Problem detail (404, `GET /api/v1/courses/{slug}`, admin course editing): no such course.
    course_not_found() = "catalog.course-not-found" {
        uz: "Kurs topilmadi.",
        ru: "Курс не найден.",
        en: "Course not found.",
    }
    /// Problem detail (404, admin course editing): no such module.
    module_not_found() = "catalog.module-not-found" {
        uz: "Modul topilmadi.",
        ru: "Модуль не найден.",
        en: "Module not found.",
    }
    /// Problem detail (404, admin course editing): no such lesson.
    lesson_not_found() = "catalog.lesson-not-found" {
        uz: "Dars topilmadi.",
        ru: "Урок не найден.",
        en: "Lesson not found.",
    }
    /// Problem detail (404, `GET /api/v1/articles/{slug}`, admin article editing): no such
    /// article.
    article_not_found() = "catalog.article-not-found" {
        uz: "Maqola topilmadi.",
        ru: "Статья не найдена.",
        en: "Article not found.",
    }
    /// Problem detail (404, `GET /api/v1/docs/{group}/{slug}`): no such docs page.
    docs_page_not_found() = "catalog.docs-page-not-found" {
        uz: "Darslik sahifasi topilmadi.",
        ru: "Страница документации не найдена.",
        en: "Docs page not found.",
    }

    /// Field message (`GET /api/v1/courses`, `level`; admin course editing, `level`): not a
    /// course level.
    level_range() = "catalog.level-range" {
        uz: "1, 2 yoki 3 boʻlishi kerak.",
        ru: "Допустимо 1, 2 или 3.",
        en: "Must be 1, 2 or 3.",
    }
    /// Field message (admin course, lesson and article editing, `slug`): not a slug.
    slug_format(max) = "catalog.slug-format" {
        uz: "Kichik lotin harflari va raqamlardan iborat, chiziqcha bilan ajratilgan soʻzlar; koʻpi bilan {max} ta belgi.",
        ru: "Слова из строчных латинских букв и цифр через дефис, не более {max, plural, one {# символа} few {# символов} many {# символов} other {# символа}}.",
        en: "Lowercase ASCII words joined by hyphens, at most {max, plural, one {# character} other {# characters}}.",
    }
    /// Field message (admin course, lesson and article editing, `slug`): no slug given, and the
    /// title has nothing to make one from (a Cyrillic title).
    slug_from_title() = "catalog.slug-from-title" {
        uz: "Sarlavhada havola nomi (slug) yasash uchun lotin harflari yoki raqamlar yoʻq. Havola nomini oʻzingiz kiriting.",
        ru: "В названии нет латинских букв или цифр, из которых можно составить адрес (slug). Укажите адрес сами.",
        en: "The title has no Latin letters or digits to make a slug from. Enter a slug.",
    }
    /// Field message (admin course editing, `code`): not a course code such as `KS-101`.
    course_code_format(max) = "catalog.course-code-format" {
        uz: "Bosh lotin harflari va raqamlar, chiziqcha bilan ajratilgan; koʻpi bilan {max} ta belgi.",
        ru: "Заглавные латинские буквы и цифры через дефис, не более {max, plural, one {# символа} few {# символов} many {# символов} other {# символа}}.",
        en: "Capital letters and digits joined by hyphens, at most {max, plural, one {# character} other {# characters}}.",
    }
    /// Field message (admin lesson editing, a link in a text lesson): not a link a reader may
    /// follow.
    href_format() = "catalog.href-format" {
        uz: "Veb yoki email manzil, saytdagi yoʻl yoki sahifa ichidagi langar (#…) boʻlishi kerak.",
        ru: "Нужен веб-адрес или email, путь на этом сайте или якорь (#…).",
        en: "Must be a web or email address, a path on this site or an anchor (#…).",
    }
    /// Field message (admin lesson editing, a heading's `id`): not a slug, or the same as another
    /// heading's.
    heading_id_format() = "catalog.heading-id-format" {
        uz: "Kichik lotin harflari va raqamlardan iborat, chiziqcha bilan ajratilgan soʻzlar; har bir sarlavhada boshqacha.",
        ru: "Слова из строчных латинских букв и цифр через дефис, у каждого заголовка свои.",
        en: "Lowercase ASCII words joined by hyphens, different for each heading.",
    }
    /// Field message (admin lesson editing, `content.template`): not a lab template name.
    template_name_format() = "catalog.template-name-format" {
        uz: "Kichik lotin harflari va raqamlardan iborat, chiziqcha bilan ajratilgan soʻzlar boʻlishi kerak.",
        ru: "Нужны слова из строчных латинских букв и цифр через дефис.",
        en: "Must be lowercase ASCII words joined by hyphens.",
    }
    /// Field message (admin lesson editing, `content` of a lab lesson): too many steps or files.
    lab_too_big(steps, files) = "catalog.lab-too-big" {
        uz: "Koʻpi bilan {steps} ta qadam va {files} ta fayl boʻlishi mumkin.",
        ru: "Не более {steps, plural, one {# шага} few {# шагов} many {# шагов} other {# шага}} и {files, plural, one {# файла} few {# файлов} many {# файлов} other {# файла}}.",
        en: "At most {steps, plural, one {# step} other {# steps}} and {files, plural, one {# file} other {# files}}.",
    }
    /// Field message (admin lesson editing, a lab file's `name`): not a plain file name, or the
    /// same as another file's.
    file_name_format() = "catalog.file-name-format" {
        uz: "Oddiy fayl nomi boʻlishi kerak (lotin harflari, raqamlar, «.», «_», «-»), har bir fayl uchun boshqacha.",
        ru: "Нужно простое имя файла (латинские буквы, цифры, «.», «_», «-»), у каждого файла своё.",
        en: "Must be a plain file name (Latin letters, digits, “.”, “_”, “-”), different for each file.",
    }
    /// Field message (`PUT /api/v1/admin/courses/{id}/outline`, `modules`): the new order leaves
    /// out or repeats a module or a lesson.
    order_mismatch() = "catalog.order-mismatch" {
        uz: "Kursning har bir moduli va darsi bir martadan koʻrsatilishi kerak.",
        ru: "Каждый модуль и каждый урок курса нужно указать ровно один раз.",
        en: "Must name every module and every lesson of the course exactly once.",
    }
    /// Field message (admin article editing, `publishedAt`): a scheduled article without a time
    /// in the future.
    schedule_in_future() = "catalog.schedule-in-future" {
        uz: "Rejalashtirilgan maqola uchun kelajakdagi vaqtni kiriting.",
        ru: "Для запланированной статьи укажите время в будущем.",
        en: "A scheduled article needs a time in the future.",
    }
    /// Field message (admin article editing, `publishedAt`): a time without the status
    /// "scheduled".
    schedule_only_when_scheduled() = "catalog.schedule-only-when-scheduled" {
        uz: "Vaqt faqat «Rejalashtirilgan» holati bilan birga beriladi.",
        ru: "Время указывается только вместе со статусом «Запланирована».",
        en: "A time can only be set together with the status “Scheduled”.",
    }

    /// Problem detail (409, admin course editing): deleting a module or lesson of a published
    /// course.
    course_published_no_delete() = "catalog.course-published-no-delete" {
        uz: "Kurs nashr qilingan. Qismlarini oʻchirishdan oldin uni qoralama yoki koʻrib chiqish holatiga oʻtkazing.",
        ru: "Курс опубликован. Прежде чем удалять его части, переведите его в черновик или на проверку.",
        en: "The course is published. Set it to draft or review before deleting parts of it.",
    }
    /// Problem detail (409, admin course editing): the course code is taken.
    course_code_taken() = "catalog.course-code-taken" {
        uz: "Bu kod boshqa kursda bor.",
        ru: "Этот код уже есть у другого курса.",
        en: "Another course has this code.",
    }
    /// Problem detail (409, admin course editing): the course slug is taken.
    course_slug_taken() = "catalog.course-slug-taken" {
        uz: "Bu havola nomi (slug) boshqa kursda bor.",
        ru: "Этот адрес (slug) уже есть у другого курса.",
        en: "Another course has this slug.",
    }
    /// Problem detail (409, admin lesson editing): the lesson slug is taken in the course.
    lesson_slug_taken() = "catalog.lesson-slug-taken" {
        uz: "Bu kursning boshqa darsida shu havola nomi (slug) bor.",
        ru: "Этот адрес (slug) уже есть у другого урока этого курса.",
        en: "Another lesson of this course has this slug.",
    }
    /// Problem detail (409, admin article editing): the article slug is taken.
    article_slug_taken() = "catalog.article-slug-taken" {
        uz: "Bu havola nomi (slug) boshqa maqolada bor.",
        ru: "Этот адрес (slug) уже есть у другой статьи.",
        en: "Another article has this slug.",
    }
    /// Problem detail (409, admin course editing): a new slug for a course that was published.
    course_slug_fixed() = "catalog.course-slug-fixed" {
        uz: "Havola nomi (slug) nashr qilingan kurs manzilida turibdi, uni oʻzgartirib boʻlmaydi.",
        ru: "Адрес (slug) уже входит в ссылку на опубликованный курс, его нельзя изменить.",
        en: "The slug is in the address of a course that has been published; it cannot change.",
    }
    /// Problem detail (409, admin lesson editing): a new slug for a lesson of a course that was
    /// published.
    lesson_slug_fixed() = "catalog.lesson-slug-fixed" {
        uz: "Havola nomi (slug) nashr qilingan dars manzilida turibdi, uni oʻzgartirib boʻlmaydi.",
        ru: "Адрес (slug) уже входит в ссылку на опубликованный урок, его нельзя изменить.",
        en: "The slug is in the address of a lesson that has been published; it cannot change.",
    }
    /// Problem detail (409, admin article editing): a new slug for an article readers have seen.
    article_slug_fixed() = "catalog.article-slug-fixed" {
        uz: "Havola nomi (slug) oʻquvchilar koʻrgan maqola manzilida turibdi, uni oʻzgartirib boʻlmaydi.",
        ru: "Адрес (slug) уже входит в ссылку на статью, которую видели читатели, его нельзя изменить.",
        en: "The slug is in the address of an article readers have seen; it cannot change.",
    }
    /// Problem detail (409, admin lesson editing): content of another kind than the lesson's.
    lesson_kind_fixed() = "catalog.lesson-kind-fixed" {
        uz: "Dars turini oʻzgartirib boʻlmaydi. Yangi dars yarating.",
        ru: "Тип урока нельзя изменить. Создайте новый урок.",
        en: "The kind of a lesson cannot change. Create another lesson.",
    }

    /// Problem detail (422, admin course editing): publishing a course without lessons.
    course_without_lessons() = "catalog.course-without-lessons" {
        uz: "Darssiz kursni nashr qilib boʻlmaydi.",
        ru: "Курс без уроков нельзя опубликовать.",
        en: "A course without lessons cannot be published.",
    }
    /// Problem detail (422, admin course editing): publishing a course with unfinished lessons.
    /// `lesson` is the first one's title, `missing` what it lacks, `others` how many more are
    /// unfinished.
    course_unfinished(lesson, missing, others) = "catalog.course-unfinished" {
        uz: "Kurs hali tugallanmagan: «{lesson}» darsiga {missing} kerak{others, plural, =0 {.} other {; yana # ta dars ham tugallanmagan.}}",
        ru: "Курс ещё не готов: в уроке «{lesson}» нужно добавить {missing}{others, plural, =0 {.} one {; не готов ещё # урок.} few {; не готовы ещё # урока.} many {; не готовы ещё # уроков.} other {; не готовы ещё # урока.}}",
        en: "The course is not finished: the lesson “{lesson}” needs {missing}{others, plural, =0 {.} one {; # more lesson is not finished either.} other {; # more lessons are not finished either.}}",
    }
    /// Problem detail (422, admin lesson editing): saving an incomplete lesson of a published
    /// course; `missing` is what it lacks.
    published_lesson_incomplete(missing) = "catalog.published-lesson-incomplete" {
        uz: "Kurs nashr qilingan, bu darsga esa {missing} kerak.",
        ru: "Курс опубликован, а в этом уроке нужно добавить {missing}.",
        en: "The course is published, and this lesson needs {missing}.",
    }
    /// What an unfinished video lesson lacks (inside the two texts above).
    missing_video_length() = "catalog.missing-video-length" {
        uz: "video davomiyligi",
        ru: "длительность видео",
        en: "the video length",
    }
    /// What an unfinished text lesson lacks (inside the two texts above).
    missing_text() = "catalog.missing-text" {
        uz: "matn",
        ru: "текст",
        en: "text",
    }
    /// What an unfinished lab lesson lacks (inside the two texts above).
    missing_steps() = "catalog.missing-steps" {
        uz: "qadamlar",
        ru: "шаги",
        en: "steps",
    }
    /// What an unfinished quiz lacks (inside the two texts above).
    missing_questions() = "catalog.missing-questions" {
        uz: "savollar",
        ru: "вопросы",
        en: "questions",
    }
    /// Problem detail (422, admin article editing): publishing an article without text.
    article_without_text() = "catalog.article-without-text" {
        uz: "Matnsiz maqolani nashr qilib boʻlmaydi.",
        ru: "Статью без текста нельзя опубликовать.",
        en: "An article without text cannot be published.",
    }
    /// Problem detail (404, `GET /api/v1/pages/{slug}`, admin page editing): no such page, or
    /// nothing of it is published.
    page_not_found() = "catalog.page-not-found" {
        uz: "Sahifa topilmadi.",
        ru: "Страница не найдена.",
        en: "Page not found.",
    }
    /// Problem detail (404, admin page editing): no such revision of the page in this language.
    page_revision_not_found() = "catalog.page-revision-not-found" {
        uz: "Sahifaning bunday tahriri topilmadi.",
        ru: "Такая версия страницы не найдена.",
        en: "No such revision of the page.",
    }
    /// Problem detail (409 `no-draft`, admin page editing): publishing or discarding when the
    /// page has no draft in this language.
    page_no_draft() = "catalog.page-no-draft" {
        uz: "Bu tilda sahifaning qoralamasi yoʻq.",
        ru: "У страницы нет черновика на этом языке.",
        en: "The page has no draft in this language.",
    }
    /// Problem detail (422, admin page editing): publishing a draft with no blocks.
    page_empty() = "catalog.page-empty" {
        uz: "Boʻsh sahifani nashr qilib boʻlmaydi. Kamida bitta blok qoʻshing.",
        ru: "Пустую страницу нельзя опубликовать. Добавьте хотя бы один блок.",
        en: "An empty page cannot be published. Add at least one block.",
    }
    /// Field message (admin page editing, a block or a part of it): a field the block does not
    /// have (`style`, `html`).
    page_unknown_field() = "catalog.page-unknown-field" {
        uz: "Bunday maydon yoʻq.",
        ru: "Такого поля нет.",
        en: "There is no such field.",
    }
    /// Field message (admin page editing, `type` of a block or `kind` of a text node): not one
    /// of the known kinds (`iframe`).
    page_unknown_kind() = "catalog.page-unknown-kind" {
        uz: "Bunday blok turi yoʻq.",
        ru: "Такого типа блока нет.",
        en: "There is no such kind of block.",
    }
    /// Field message (admin page editing): a value of the wrong JSON type (a number where a
    /// text belongs).
    page_wrong_type() = "catalog.page-wrong-type" {
        uz: "Qiymat turi notoʻgʻri.",
        ru: "Неверный тип значения.",
        en: "Wrong type of value.",
    }
    /// Field message (admin page editing): a field that must be given (`alt` of an image).
    page_field_required() = "catalog.page-field-required" {
        uz: "Bu maydon majburiy.",
        ru: "Это поле обязательно.",
        en: "This field is required.",
    }
    /// Field message (admin page editing, `mediaId` or `photoMediaId`): no uploaded image has
    /// this id.
    page_media_not_found() = "catalog.page-media-not-found" {
        uz: "Bunday rasm yuklanmagan.",
        ru: "Такое изображение не загружено.",
        en: "No such uploaded image.",
    }
    /// Field message (admin page editing, a list): fewer items than the block needs.
    page_at_least_one() = "catalog.page-at-least-one" {
        uz: "Kamida bitta element boʻlishi kerak.",
        ru: "Нужен хотя бы один элемент.",
        en: "At least one item is needed.",
    }
    /// Field message (admin page editing, `level` of a heading).
    page_heading_level() = "catalog.page-heading-level" {
        uz: "2 yoki 3 boʻlishi kerak.",
        ru: "Допустимо 2 или 3.",
        en: "Must be 2 or 3.",
    }

    /// Problem detail (404, `GET /api/v1/media/{id}`): no such image.
    media_not_found() = "catalog.media-not-found" {
        uz: "Rasm topilmadi.",
        ru: "Изображение не найдено.",
        en: "Image not found.",
    }
    /// Problem detail (503 `storage-off`, `POST /api/v1/admin/media`, `GET /api/v1/media/{id}`):
    /// the server has no object storage.
    storage_off() = "catalog.storage-off" {
        uz: "Fayl ombori sozlanmagan, shuning uchun rasmlar ishlamaydi.",
        ru: "Хранилище файлов не настроено, поэтому изображения недоступны.",
        en: "File storage is not set up, so images are not available.",
    }
    /// Problem detail (503, `POST /api/v1/admin/media`, `GET /api/v1/media/{id}`): the object
    /// storage does not answer.
    storage_unavailable() = "catalog.storage-unavailable" {
        uz: "Fayl ombori javob bermayapti. Birozdan keyin qayta urinib koʻring.",
        ru: "Хранилище файлов не отвечает. Повторите попытку чуть позже.",
        en: "File storage does not answer. Try again in a moment.",
    }
    /// Problem detail (415, `POST /api/v1/admin/media`): the file is not a PNG, JPEG or WebP
    /// image, or `Content-Type` names another type than the file is.
    image_type() = "catalog.image-type" {
        uz: "Faqat PNG, JPEG yoki WebP rasm yuklash mumkin, Content-Type esa fayl turiga mos boʻlishi kerak.",
        ru: "Можно загрузить только изображение PNG, JPEG или WebP, и Content-Type должен совпадать с типом файла.",
        en: "Only a PNG, JPEG or WebP image can be uploaded, and Content-Type must match the file.",
    }
    /// Problem detail (413, `POST /api/v1/admin/media`): the image is larger than `max` bytes.
    image_too_large(max) = "catalog.image-too-large" {
        uz: "Rasm hajmi koʻpi bilan {max} bayt boʻlishi mumkin.",
        ru: "Изображение не может быть больше {max} байт.",
        en: "The image can be at most {max} bytes.",
    }
    /// Problem detail (422, `POST /api/v1/admin/media`): the image is wider or taller than `max`
    /// pixels, or its size cannot be read.
    image_dimensions(max) = "catalog.image-dimensions" {
        uz: "Rasmning eni va boʻyi 1 dan {max} pikselgacha boʻlishi kerak.",
        ru: "Ширина и высота изображения должны быть от 1 до {max} пикселей.",
        en: "The image must be 1 to {max} pixels wide and tall.",
    }
}
