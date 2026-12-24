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
    /// What an unfinished visual lesson lacks (inside the two texts above): no visual lesson is
    /// chosen, or the chosen one has no published revision.
    missing_visual() = "catalog.missing-visual" {
        uz: "nashr qilingan vizual dars",
        ru: "опубликованный визуальный урок",
        en: "a published visual lesson",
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

    /// Field message (lesson and docs editing): a `tabs` block inside a tab.
    content_nested_tabs() = "catalog.content-nested-tabs" {
        uz: "Tab ichiga tablar qoʻyib boʻlmaydi.",
        ru: "Вкладки нельзя вкладывать во вкладку.",
        en: "Tabs cannot be put inside a tab.",
    }
    /// Field message (lesson and docs editing, `id` of a heading): not an anchor.
    content_anchor_format() = "catalog.content-anchor-format" {
        uz: "Langar kichik lotin harflari, raqamlar va chiziqchadan iborat boʻlishi, harf yoki raqam bilan boshlanishi kerak (koʻpi bilan 80 belgi).",
        ru: "Якорь состоит из строчных латинских букв, цифр и дефисов, начинается с буквы или цифры (не более 80 символов).",
        en: "An anchor is made of lowercase Latin letters, digits and hyphens, and starts with a letter or digit (at most 80 characters).",
    }
    /// Field message (lesson and docs editing, `id` of a heading): another heading of the text
    /// has this anchor.
    content_anchor_taken() = "catalog.content-anchor-taken" {
        uz: "Bu langar matndagi boshqa sarlavhada bor.",
        ru: "Такой якорь уже есть у другого заголовка этого текста.",
        en: "Another heading of this text already has this anchor.",
    }
    /// Field message (lesson and docs editing, `language` of a code block): not one of the
    /// languages a code block may name.
    content_code_language() = "catalog.content-code-language" {
        uz: "Bunday til yoʻq. Mumkin boʻlganlari: bash, sh, yaml, json, hcl, dockerfile, go, python, rust, sql, ini, toml, diff, text.",
        ru: "Такого языка нет. Допустимые: bash, sh, yaml, json, hcl, dockerfile, go, python, rust, sql, ini, toml, diff, text.",
        en: "There is no such language. Allowed: bash, sh, yaml, json, hcl, dockerfile, go, python, rust, sql, ini, toml, diff, text.",
    }
    /// Field message (lesson and docs editing, `tabs`): fewer than two tabs.
    content_tabs_count() = "catalog.content-tabs-count" {
        uz: "Kamida ikkita tab kerak.",
        ru: "Нужно не меньше двух вкладок.",
        en: "At least two tabs are needed.",
    }
    /// Field message (lesson and docs editing, `templateId` of a lab link): not a lab template
    /// id.
    content_template_format() = "catalog.content-template-format" {
        uz: "Lab shabloni identifikatori kichik lotin harflari, raqamlar va chiziqchadan iborat boʻladi.",
        ru: "Идентификатор шаблона лабораторной состоит из строчных латинских букв, цифр и дефисов.",
        en: "A lab template id is made of lowercase Latin letters, digits and hyphens.",
    }
    /// Field message (lesson and docs editing, a `video` block): both `lectureId` and `url`, or
    /// neither.
    content_video_one_source() = "catalog.content-video-one-source" {
        uz: "Videoga aynan bitta manba kerak: jonli dars yozuvi (lectureId) yoki havola (url).",
        ru: "Видео нужен ровно один источник: запись живого урока (lectureId) или ссылка (url).",
        en: "A video needs exactly one source: the recording of a live lesson (lectureId) or an address (url).",
    }
    /// Field message (lesson and docs editing, `url` of a `video` block): not an `https://`
    /// address at a host the server allows.
    content_video_host() = "catalog.content-video-host" {
        uz: "Video manzili https:// bilan boshlanishi va ruxsat etilgan xostda boʻlishi kerak.",
        ru: "Адрес видео должен начинаться с https:// и вести на разрешённый хост.",
        en: "A video address must start with https:// and be at an allowed host.",
    }
    /// Field message (lesson and docs editing, a row of a table): the row has another number of
    /// cells than the header's `cells`.
    content_table_row(cells) = "catalog.content-table-row" {
        uz: "Qatorda sarlavha qatoridagidek {cells} ta katak boʻlishi kerak.",
        ru: "В строке должно быть столько же ячеек, сколько в заголовке: {cells}.",
        en: "The row must have as many cells as the header: {cells}.",
    }
    /// Field message (lesson and docs editing, `blocks`): the text is larger than `max` KiB.
    content_too_large(max) = "catalog.content-too-large" {
        uz: "Matn juda katta: bloklar koʻpi bilan {max} KiB boʻlishi mumkin.",
        ru: "Текст слишком большой: блоки могут занимать не более {max} КиБ.",
        en: "The text is too large: the blocks can take at most {max} KiB.",
    }
    /// Problem detail (409 `stale-draft`, lesson and docs editing): someone else saved the draft
    /// after the editor read it.
    content_stale_draft() = "catalog.content-stale-draft" {
        uz: "Qoralamani siz ochganingizdan keyin boshqa odam oʻzgartirgan. Sahifani yangilab, oʻzgarishlaringizni qayta kiriting.",
        ru: "Черновик изменил другой человек после того, как вы его открыли. Обновите страницу и внесите свои изменения заново.",
        en: "Someone else changed the draft after you opened it. Reload the page and make your changes again.",
    }
    /// Problem detail (409 `submitted`, lesson editing by a teacher): the draft waits for an
    /// administrator and its author cannot change it.
    content_submitted() = "catalog.content-submitted" {
        uz: "Qoralama tekshiruvga yuborilgan. Administrator qaytarmaguncha uni oʻzgartirib boʻlmaydi.",
        ru: "Черновик отправлен на проверку. Пока администратор его не вернёт, изменить его нельзя.",
        en: "The draft is waiting for review. It cannot be changed until an administrator returns it.",
    }
    /// Problem detail (409 `not-submitted`, `POST …/return`): the draft was not sent for review.
    content_not_submitted() = "catalog.content-not-submitted" {
        uz: "Bu qoralama tekshiruvga yuborilmagan.",
        ru: "Этот черновик не отправлен на проверку.",
        en: "This draft has not been sent for review.",
    }
    /// Problem detail (422, lesson and docs editing): sending for review or publishing a text
    /// lesson or a docs page without blocks.
    content_empty() = "catalog.content-empty" {
        uz: "Matnda hali bitta ham blok yoʻq.",
        ru: "В тексте пока нет ни одного блока.",
        en: "The text has no blocks yet.",
    }
    /// Field message (sending for review or publishing; `lessonId` of a `quiz` block): not a
    /// quiz lesson of the same course.
    content_quiz_not_found() = "catalog.content-quiz-not-found" {
        uz: "Bu kursda bunday test darsi yoʻq.",
        ru: "В этом курсе нет такого урока-теста.",
        en: "This course has no such quiz lesson.",
    }
    /// Field message (sending for review or publishing; `templateId` of a `labLink` block, or a
    /// related lab): no such lab template.
    content_lab_not_found() = "catalog.content-lab-not-found" {
        uz: "Bunday lab shabloni yoʻq.",
        ru: "Такого шаблона лабораторной нет.",
        en: "There is no such lab template.",
    }
    /// Field message (sending for review or publishing; `visualId` of a `visual` block): no such
    /// visual lesson.
    content_visual_not_found() = "catalog.content-visual-not-found" {
        uz: "Bunday vizual dars yoʻq.",
        ru: "Такого визуального урока нет.",
        en: "There is no such visual lesson.",
    }
    /// Field message (sending for review or publishing; `lectureId` of a `video` block): no live
    /// lesson with a recording has this id.
    content_lecture_not_found() = "catalog.content-lecture-not-found" {
        uz: "Yozuvi bor bunday jonli dars yoʻq.",
        ru: "Живого урока с записью и таким идентификатором нет.",
        en: "There is no live lesson with a recording and this id.",
    }
    /// Problem detail (409 `lesson-published`, `PATCH /api/v1/teach/content/lessons/{id}/meta`):
    /// a teacher changes the metadata of a lesson learners already see.
    content_meta_locked() = "catalog.content-meta-locked" {
        uz: "Dars nashr qilingan: uning umumiy maʼlumotlarini endi faqat administrator oʻzgartiradi.",
        ru: "Урок опубликован: его общие данные теперь меняет только администратор.",
        en: "The lesson is published: only an administrator changes its shared data now.",
    }
    /// Field message (lesson metadata, `sources[].url`): not an `https://` address.
    content_source_url() = "catalog.content-source-url" {
        uz: "Manba manzili https:// bilan boshlanishi kerak.",
        ru: "Адрес источника должен начинаться с https://.",
        en: "A source address must start with https://.",
    }
    /// Field message (lesson metadata, `prerequisiteLessons`): not another lesson of the same
    /// course.
    content_prerequisite_unknown() = "catalog.content-prerequisite-unknown" {
        uz: "Bu shu kursning boshqa darsi emas.",
        ru: "Это не другой урок этого же курса.",
        en: "This is not another lesson of the same course.",
    }
    /// Problem detail (422, `POST /api/v1/teach/content/courses/{courseId}/lessons`): a teacher
    /// adds a lesson of a kind other than text or visual.
    content_teacher_kind() = "catalog.content-teacher-kind" {
        uz: "Oʻqituvchi faqat matnli yoki vizual dars qoʻsha oladi.",
        ru: "Преподаватель может добавить только текстовый или визуальный урок.",
        en: "A teacher can add a text or a visual lesson only.",
    }
    /// Problem detail (404, docs editing): no such section or page.
    doc_node_not_found() = "catalog.doc-node-not-found" {
        uz: "Hujjatlarda bunday boʻlim yoki sahifa yoʻq.",
        ru: "В документации нет такого раздела или страницы.",
        en: "The docs have no such section or page.",
    }
    /// Problem detail (422, docs editing): the parent of a section or page is not a section.
    doc_parent_not_section() = "catalog.doc-parent-not-section" {
        uz: "Faqat boʻlim ichiga boʻlim yoki sahifa qoʻyish mumkin.",
        ru: "Раздел или страницу можно поместить только в раздел.",
        en: "A section or page can be put into a section only.",
    }
    /// Problem detail (422, docs editing): the tree would get deeper than `max` levels.
    doc_too_deep(max) = "catalog.doc-too-deep" {
        uz: "Hujjatlar daraxti koʻpi bilan {max} darajali boʻladi.",
        ru: "В дереве документации не больше {max} уровней.",
        en: "The docs tree has at most {max} levels.",
    }
    /// Problem detail (422, docs editing): moving a section into itself or under one of its own
    /// sections.
    doc_move_into_itself() = "catalog.doc-move-into-itself" {
        uz: "Boʻlimni oʻzining ichiga koʻchirib boʻlmaydi.",
        ru: "Раздел нельзя переместить внутрь самого себя.",
        en: "A section cannot be moved into itself.",
    }
    /// Problem detail (409 `not-empty`, `DELETE /api/v1/admin/content/docs/nodes/{id}`): the
    /// section has sections or pages in it.
    doc_node_not_empty() = "catalog.doc-node-not-empty" {
        uz: "Boʻlim boʻsh emas. Avval ichidagilarni koʻchiring yoki oʻchiring.",
        ru: "Раздел не пуст. Сначала переместите или удалите его содержимое.",
        en: "The section is not empty. Move or delete what is in it first.",
    }
    /// Problem detail (409 `published`, `DELETE /api/v1/admin/content/docs/nodes/{id}`): the
    /// page has been published, so its address must keep answering.
    doc_node_published() = "catalog.doc-node-published" {
        uz: "Sahifa nashr qilingan, uni oʻchirib boʻlmaydi.",
        ru: "Страница опубликована, удалить её нельзя.",
        en: "The page has been published and cannot be deleted.",
    }
    /// Problem detail (409 `slug-taken`, docs editing): another section or page of the same
    /// section has this slug in this language.
    doc_slug_taken() = "catalog.doc-slug-taken" {
        uz: "Shu boʻlimda bunday slugli boshqa boʻlim yoki sahifa bor.",
        ru: "В этом разделе уже есть раздел или страница с таким слагом.",
        en: "This section already has a section or page with this slug.",
    }
    /// Problem detail (409 `path-taken`, publishing or moving a docs page): the address the page
    /// would get is, or once was, another page's.
    doc_path_taken(path) = "catalog.doc-path-taken" {
        uz: "«{path}» manzili boshqa sahifaga tegishli (yoki ilgari tegishli boʻlgan).",
        ru: "Адрес «{path}» принадлежит (или раньше принадлежал) другой странице.",
        en: "The address “{path}” belongs (or once belonged) to another page.",
    }
    /// Problem detail (422, docs editing): a section on the way to a page has no Uzbek name yet,
    /// so the page has no address; or a section is named in another language before Uzbek.
    doc_section_unnamed() = "catalog.doc-section-unnamed" {
        uz: "Avval boʻlimga oʻzbekcha nom va slug bering.",
        ru: "Сначала дайте разделу узбекское название и слаг.",
        en: "Give the section an Uzbek name and slug first.",
    }
    /// Field message (docs editing, `slug`): the Uzbek text of a page needs a slug and no Latin
    /// letters or digits are in the title to make one from.
    doc_slug_required() = "catalog.doc-slug-required" {
        uz: "Slug kerak: sarlavhadan uni yasab boʻlmadi.",
        ru: "Нужен слаг: составить его из заголовка не удалось.",
        en: "A slug is needed: none could be made from the title.",
    }
    /// Problem detail (422, docs editing): a route for pages was called for a section, or one
    /// for sections for a page.
    doc_wrong_kind() = "catalog.doc-wrong-kind" {
        uz: "Bu amal boʻlim uchun emas, sahifa uchun (yoki aksincha).",
        ru: "Это действие предназначено для страницы, а не для раздела (или наоборот).",
        en: "This action is for a page, not a section (or the other way round).",
    }
    /// Field message (Markdown import, `source`): the file does not start with a `---` front
    /// matter block.
    md_front_matter_missing() = "catalog.md-front-matter-missing" {
        uz: "Fayl --- bilan ajratilgan front matter bilan boshlanishi kerak.",
        ru: "Файл должен начинаться с блока front matter между строками ---.",
        en: "The file must start with a front matter block between --- lines.",
    }
    /// Field message (Markdown import, `source`): the front matter is not YAML the importer can
    /// read; `detail` is the parser's or the importer's reason, in English.
    md_front_matter_invalid(detail) = "catalog.md-front-matter-invalid" {
        uz: "Front matter oʻqilmadi: {detail}",
        ru: "Не удалось прочитать front matter: {detail}",
        en: "The front matter could not be read: {detail}",
    }
    /// Field message (Markdown import, `source`): line `line` has a directive (`::name{…}` or
    /// `:::name`) the importer does not know.
    md_unknown_directive(line, name) = "catalog.md-unknown-directive" {
        uz: "{line}-qator: «{name}» direktivasi yoʻq.",
        ru: "Строка {line}: директивы «{name}» нет.",
        en: "Line {line}: there is no directive “{name}”.",
    }
    /// Field message (Markdown import, `source`): the block that starts at line `line` (a code
    /// fence or `:::tabs`) is never closed.
    md_unclosed(line) = "catalog.md-unclosed" {
        uz: "{line}-qatorda boshlangan blok yopilmagan.",
        ru: "Блок, начатый в строке {line}, не закрыт.",
        en: "The block that starts at line {line} is not closed.",
    }
    /// Field message (Markdown import, `source`): line `line` cannot be read as the block it
    /// starts (a directive without its id, a table row of another length, text before the first
    /// `@tab`).
    md_bad_line(line) = "catalog.md-bad-line" {
        uz: "{line}-qatorni oʻqib boʻlmadi.",
        ru: "Строку {line} не удалось прочитать.",
        en: "Line {line} could not be read.",
    }
    /// Field message (Markdown import, `source`): the front matter names another kind, language
    /// or item than the route.
    md_other_target() = "catalog.md-other-target" {
        uz: "Fayl boshqa tur, til yoki sahifa uchun yozilgan.",
        ru: "Файл написан для другого вида, языка или страницы.",
        en: "The file is written for another kind, language or page.",
    }
    /// Problem detail (404, `GET /api/v1/visual-lessons/{slug}`, admin visual lesson editing): no
    /// such visual lesson, or nothing of it is published, or it is read through its course.
    visual_not_found() = "catalog.visual-not-found" {
        uz: "Vizual dars topilmadi.",
        ru: "Визуальный урок не найден.",
        en: "Visual lesson not found.",
    }
    /// Problem detail (404, admin visual lesson editing): no such revision of the visual lesson.
    visual_revision_not_found() = "catalog.visual-revision-not-found" {
        uz: "Vizual darsning bunday tahriri topilmadi.",
        ru: "Такая версия визуального урока не найдена.",
        en: "No such revision of the visual lesson.",
    }
    /// Problem detail (409 `no-draft`, admin visual lesson editing): submitting, publishing or
    /// discarding when there is no working copy.
    visual_no_draft() = "catalog.visual-no-draft" {
        uz: "Vizual darsning qoralamasi yoʻq.",
        ru: "У визуального урока нет черновика.",
        en: "The visual lesson has no draft.",
    }
    /// Problem detail (409 `stale-draft`, visual lesson editing): the working copy was changed by
    /// someone else after the editor loaded it.
    visual_stale_draft() = "catalog.visual-stale-draft" {
        uz: "Qoralamani siz ochganingizdan keyin boshqa kishi oʻzgartirgan. Sahifani yangilab, oʻzgarishlaringizni qayta kiriting.",
        ru: "После того как вы открыли черновик, его изменил другой человек. Обновите страницу и внесите свои изменения заново.",
        en: "Someone else changed the draft after you opened it. Reload the page and make your changes again.",
    }
    /// Problem detail (409 `submitted`, visual lesson editing): the author changes or submits a
    /// working copy that is waiting for review.
    visual_submitted() = "catalog.visual-submitted" {
        uz: "Qoralama tekshiruvga yuborilgan. Administrator qaytarmaguncha uni oʻzgartirib boʻlmaydi.",
        ru: "Черновик отправлен на проверку. Пока администратор его не вернёт, изменить его нельзя.",
        en: "The draft is in review. It cannot change until an administrator returns it.",
    }
    /// Problem detail (409 `not-submitted`, admin visual lesson editing): returning a working
    /// copy that nobody submitted.
    visual_not_submitted() = "catalog.visual-not-submitted" {
        uz: "Qoralama tekshiruvga yuborilmagan.",
        ru: "Черновик не отправлен на проверку.",
        en: "The draft is not in review.",
    }
    /// Problem detail (409 `slug-taken`, admin visual lesson editing): another visual lesson has
    /// this slug.
    visual_slug_taken() = "catalog.visual-slug-taken" {
        uz: "Bunday havola nomi (slug) boshqa vizual darsda bor.",
        ru: "Такой адрес (slug) уже есть у другого визуального урока.",
        en: "Another visual lesson has this slug.",
    }
    /// Field message (admin visual lesson editing, `slug`): not a slug of a visual lesson.
    visual_slug_format() = "catalog.visual-slug-format" {
        uz: "Kichik lotin harfi bilan boshlanadi; kichik lotin harflari, raqamlar va chiziqcha; 2–60 ta belgi.",
        ru: "Начинается со строчной латинской буквы; строчные латинские буквы, цифры и дефис; от 2 до 60 символов.",
        en: "Starts with a lowercase ASCII letter; lowercase ASCII letters, digits and hyphens; 2 to 60 characters.",
    }
    /// Field message (visual lesson editing, `id` of a group, node, link or step, and the fields
    /// that name one): not an id.
    visual_id_format() = "catalog.visual-id-format" {
        uz: "Kichik lotin harfi bilan boshlanadi; kichik lotin harflari, raqamlar va chiziqcha; koʻpi bilan 40 ta belgi.",
        ru: "Начинается со строчной латинской буквы; строчные латинские буквы, цифры и дефис; не более 40 символов.",
        en: "Starts with a lowercase ASCII letter; lowercase ASCII letters, digits and hyphens; at most 40 characters.",
    }
    /// Field message (visual lesson editing, `id`): another group, node or link of the scene, or
    /// another step, has this id.
    visual_duplicate_id() = "catalog.visual-duplicate-id" {
        uz: "Bu identifikator boshqa elementda ishlatilgan.",
        ru: "Этот идентификатор уже занят другим элементом.",
        en: "Another element has this id.",
    }
    /// Field message (visual lesson editing; `from`, `to`, `group`, a key of a step's `links` or
    /// `nodes`, an item of `walls`): `id` names nothing of that kind in the scene.
    visual_unknown_reference(id) = "catalog.visual-unknown-reference" {
        uz: "Sahnada «{id}» nomli bunday element yoʻq.",
        ru: "В сцене нет такого элемента с именем «{id}».",
        en: "The scene has no such element named “{id}”.",
    }
    /// Field message (visual lesson editing; `x`, `y`, `w`, `h`): the cell or rectangle is not
    /// inside the grid of `cols` columns and `rows` rows.
    visual_outside_grid(cols, rows) = "catalog.visual-outside-grid" {
        uz: "Katakchalar toʻridan tashqarida: toʻr {cols} ustun va {rows} qatordan iborat.",
        ru: "За пределами сетки: в сетке {cols, plural, one {# столбец} few {# столбца} many {# столбцов} other {# столбца}} и {rows, plural, one {# строка} few {# строки} many {# строк} other {# строки}}.",
        en: "Outside the grid: it has {cols, plural, one {# column} other {# columns}} and {rows, plural, one {# row} other {# rows}}.",
    }
    /// Field message (visual lesson editing, `x` of a node): another node is in the same cell.
    visual_cell_taken() = "catalog.visual-cell-taken" {
        uz: "Bu katakchada boshqa tugun turibdi.",
        ru: "В этой клетке уже стоит другой узел.",
        en: "Another node is in this cell.",
    }
    /// Field message (visual lesson editing, `to` of a link): the link ends where it starts.
    visual_link_loop() = "catalog.visual-link-loop" {
        uz: "Bogʻlanish boshlangan tugunida tugashi mumkin emas.",
        ru: "Связь не может заканчиваться в том же узле, где начинается.",
        en: "A link cannot end at the node it starts from.",
    }
    /// Field message (visual lesson editing, `description` of a step in one language): the step
    /// has texts in that language, so screen readers need the description of the picture in it.
    visual_description_required() = "catalog.visual-description-required" {
        uz: "Qadamning bu tildagi matni bor, shuning uchun rasm tavsifi ham shu tilda kerak (ekran oʻquvchi dasturlar uchun).",
        ru: "У шага есть текст на этом языке, поэтому описание картинки тоже нужно на нём (для программ экранного доступа).",
        en: "The step has text in this language, so the description of the picture is needed in it too (for screen readers).",
    }
    /// Field message (visual lesson editing, `url` of a source): not an `https://` address.
    visual_source_https() = "catalog.visual-source-https" {
        uz: "Manba manzili https:// bilan boshlanishi kerak.",
        ru: "Адрес источника должен начинаться с https://.",
        en: "The address of a source must start with https://.",
    }
    /// Field message (visual lesson editing, `lastChecked`): not a day written as `2026-12-23`.
    visual_date_format() = "catalog.visual-date-format" {
        uz: "Sana YYYY-OO-KK koʻrinishida boʻlishi kerak, masalan 2026-12-23.",
        ru: "Дата должна быть в виде ГГГГ-ММ-ДД, например 2026-12-23.",
        en: "The date must be written as YYYY-MM-DD, for example 2026-12-23.",
    }
    /// Field message (visual lesson editing, a number): smaller than `min`.
    visual_at_least(min) = "catalog.visual-at-least" {
        uz: "Kamida {min} boʻlishi kerak.",
        ru: "Должно быть не меньше {min}.",
        en: "Must be at least {min}.",
    }
    /// Field message (visual lesson editing, a number): larger than `max`.
    visual_at_most(max) = "catalog.visual-at-most" {
        uz: "Koʻpi bilan {max} boʻlishi mumkin.",
        ru: "Должно быть не больше {max}.",
        en: "Must be at most {max}.",
    }
    /// Field message (visual lesson editing, a list): fewer than `min` items (a lesson needs two
    /// steps).
    visual_at_least_items(min) = "catalog.visual-at-least-items" {
        uz: "Kamida {min} ta element boʻlishi kerak.",
        ru: "Нужно не меньше {min, plural, one {# элемента} few {# элементов} many {# элементов} other {# элемента}}.",
        en: "At least {min, plural, one {# item} other {# items}} needed.",
    }
    /// Field message (visual lesson editing, `data`): the document is larger than `max` KiB.
    visual_too_large(max) = "catalog.visual-too-large" {
        uz: "Vizual dars hujjati koʻpi bilan {max} KiB boʻlishi mumkin.",
        ru: "Документ визуального урока не может быть больше {max} КиБ.",
        en: "The document of a visual lesson can be at most {max} KiB.",
    }
    /// Field message (visual lesson editing, `labTemplate`, on submitting or publishing): no lab
    /// template has this id.
    visual_lab_unknown() = "catalog.visual-lab-unknown" {
        uz: "Bunday lab shabloni yoʻq.",
        ru: "Такого шаблона лабораторной нет.",
        en: "There is no such lab template.",
    }
    /// Field message (admin course editing, `content.visualId`): no visual lesson has this id.
    visual_id_unknown() = "catalog.visual-id-unknown" {
        uz: "Bunday vizual dars yoʻq.",
        ru: "Такого визуального урока нет.",
        en: "There is no such visual lesson.",
    }
    /// Problem detail (422, `POST /api/v1/admin/visual-lessons/import`): the file is not YAML or
    /// JSON a visual lesson can be read from; `reason` is the parser's message (English).
    visual_source_unreadable(reason) = "catalog.visual-source-unreadable" {
        uz: "Faylni oʻqib boʻlmadi: {reason}",
        ru: "Не удалось прочитать файл: {reason}",
        en: "The file cannot be read: {reason}",
    }
    /// Problem detail (422, `POST /api/v1/admin/visual-lessons/import`): the file is not a
    /// mapping with `slug` and `data`.
    visual_source_shape() = "catalog.visual-source-shape" {
        uz: "Faylda ikkita kalit boʻlishi kerak: slug (havola nomi) va data (dars hujjati).",
        ru: "В файле должно быть два ключа: slug (адрес) и data (документ урока).",
        en: "The file needs two keys: slug and data (the document of the lesson).",
    }
    /// Problem detail (422, publishing the text of a lesson of kind `visual`): the visual lesson
    /// it shows has no published revision, so learners would open an empty lesson.
    visual_lesson_not_ready() = "catalog.visual-lesson-not-ready" {
        uz: "Bu dars koʻrsatadigan vizual dars hali nashr qilinmagan. Avval vizual darsni nashr qiling.",
        ru: "Визуальный урок, который показывает этот урок, ещё не опубликован. Сначала опубликуйте его.",
        en: "The visual lesson this lesson shows is not published yet. Publish the visual lesson first.",
    }
}
