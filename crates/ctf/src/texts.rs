//! The ctf module's texts (D-200): the details of its problems, for learners and administrators.

platform::texts! {
    /// Problem detail (503, `ctf-off`): a CTF route that needs flags while `KUBESEC_CTF_FLAG_KEY`
    /// is not set.
    ctf_off() = "ctf.off" {
        uz: "CTF bu serverda sozlanmagan.",
        ru: "CTF на этом сервере не настроен.",
        en: "CTF is not configured on this server.",
    }
    /// Problem detail (404, CTF routes): no such event, or it is not published.
    event_not_found() = "ctf.event-not-found" {
        uz: "Musobaqa topilmadi.",
        ru: "Соревнование не найдено.",
        en: "Competition not found.",
    }
    /// Problem detail (404, CTF routes): no such challenge in the event, or it is hidden.
    challenge_not_found() = "ctf.challenge-not-found" {
        uz: "Topshiriq topilmadi.",
        ru: "Задание не найдено.",
        en: "Challenge not found.",
    }
    /// Problem detail (404, hint unlock): no such hint of the challenge.
    hint_not_found() = "ctf.hint-not-found" {
        uz: "Maslahat topilmadi.",
        ru: "Подсказка не найдена.",
        en: "Hint not found.",
    }
    /// Problem detail (404, attachments): no such file of the challenge.
    attachment_not_found() = "ctf.attachment-not-found" {
        uz: "Fayl topilmadi.",
        ru: "Файл не найден.",
        en: "File not found.",
    }
    /// Problem detail (404, `POST …/teams/join`): no team with this code in the event.
    team_not_found() = "ctf.team-not-found" {
        uz: "Bunday kodli jamoa topilmadi.",
        ru: "Команда с таким кодом не найдена.",
        en: "No team has this code.",
    }
    /// Problem detail (404, admin disqualify and reinstate): no such participant or team in the
    /// event.
    participant_not_found() = "ctf.participant-not-found" {
        uz: "Bunday ishtirokchi yoki jamoa bu musobaqada yoʻq.",
        ru: "Такого участника или команды в этом соревновании нет.",
        en: "No such participant or team in this competition.",
    }
    /// Problem detail (409, `ctf-not-running`): a flag, a hint or an instance was asked for
    /// before the start or after the end of the event.
    event_not_running() = "ctf.event-not-running" {
        uz: "Musobaqa hozir oʻtkazilmayapti.",
        ru: "Соревнование сейчас не идёт.",
        en: "The competition is not running now.",
    }
    /// Problem detail (409, `ctf-finished`, joining an event or a team): the event has ended.
    event_finished() = "ctf.event-finished" {
        uz: "Musobaqa tugagan.",
        ru: "Соревнование завершено.",
        en: "The competition has ended.",
    }
    /// Problem detail (409, `ctf-challenge-hidden`, submit): an administrator hid the challenge.
    challenge_hidden() = "ctf.challenge-hidden" {
        uz: "Bu topshiriq vaqtincha yopilgan.",
        ru: "Это задание временно закрыто.",
        en: "This challenge is closed for now.",
    }
    /// Problem detail (409, `ctf-disqualified`): the caller or their team is disqualified.
    disqualified() = "ctf.disqualified" {
        uz: "Siz bu musobaqadan chetlatilgansiz.",
        ru: "Вы дисквалифицированы в этом соревновании.",
        en: "You are disqualified from this competition.",
    }
    /// Problem detail (409, `ctf-already-solved`, submit): the caller or their team has solved
    /// the challenge.
    already_solved() = "ctf.already-solved" {
        uz: "Bu topshiriq allaqachon yechilgan.",
        ru: "Это задание уже решено.",
        en: "This challenge is already solved.",
    }
    /// Problem detail (409, `ctf-team-required`): a team event, and the caller has no team yet.
    team_required() = "ctf.team-required" {
        uz: "Avval jamoa tuzing yoki jamoaga qoʻshiling.",
        ru: "Сначала создайте команду или вступите в неё.",
        en: "Create or join a team first.",
    }
    /// Problem detail (409, `ctf-solo-event`, team routes): the event has no teams.
    solo_event() = "ctf.solo-event" {
        uz: "Bu musobaqada jamoalar yoʻq.",
        ru: "В этом соревновании нет команд.",
        en: "This competition has no teams.",
    }
    /// Problem detail (409, `ctf-in-team`, team routes): the caller is in a team already.
    already_in_team() = "ctf.already-in-team" {
        uz: "Siz allaqachon jamoadasiz.",
        ru: "Вы уже состоите в команде.",
        en: "You are already in a team.",
    }
    /// Problem detail (409, `ctf-team-full`, `POST …/teams/join`).
    team_full() = "ctf.team-full" {
        uz: "Jamoa toʻlgan.",
        ru: "Команда заполнена.",
        en: "The team is full.",
    }
    /// Problem detail (409, `ctf-team-locked`, `POST …/teams/join`): a team cannot change after
    /// its first solve.
    team_locked() = "ctf.team-locked" {
        uz: "Jamoa birinchi topshiriqni yechgandan keyin unga qoʻshilib boʻlmaydi.",
        ru: "После первого решённого задания вступить в команду нельзя.",
        en: "A team cannot take new members after its first solve.",
    }
    /// Problem detail (409, `ctf-team-name-taken`, `POST …/teams`).
    team_name_taken() = "ctf.team-name-taken" {
        uz: "Bu nomli jamoa bor.",
        ru: "Команда с таким названием уже есть.",
        en: "A team with this name exists.",
    }
    /// Problem detail (409, `ctf-hint-not-yet`, hint unlock): the hint opens later.
    hint_not_available() = "ctf.hint-not-available" {
        uz: "Bu maslahat hali ochilmagan.",
        ru: "Эта подсказка ещё не доступна.",
        en: "This hint is not available yet.",
    }
    /// Problem detail (422, starting an instance): the challenge has no lab environment.
    not_an_instance() = "ctf.not-an-instance" {
        uz: "Bu topshiriqda lab muhiti yoʻq.",
        ru: "У этого задания нет лабораторной среды.",
        en: "This challenge has no lab environment.",
    }
    /// Problem detail (503, `ctf-instances-off`, starting an instance): the labs are not wired.
    instances_off() = "ctf.instances-off" {
        uz: "Lab muhitlari bu serverda sozlanmagan.",
        ru: "Лабораторные среды на этом сервере не настроены.",
        en: "Lab environments are not configured on this server.",
    }
    /// Problem detail (503, `storage-off`, attachments): object storage is not configured.
    storage_off() = "ctf.storage-off" {
        uz: "Fayl ombori sozlanmagan.",
        ru: "Файловое хранилище не настроено.",
        en: "File storage is not configured.",
    }
    /// Field message (422, descriptions): a link that is not http, https, mailto, an anchor or
    /// a site path.
    unsafe_link() = "ctf.unsafe-link" {
        uz: "Havola http, https, mailto, # yoki sayt yoʻli boʻlishi kerak.",
        ru: "Ссылка должна быть http, https, mailto, # или путём на сайте.",
        en: "A link must be http, https, mailto, # or a path on the site.",
    }
    /// Field message (422, admin): a slug that is not lower-case words joined by hyphens.
    slug_invalid() = "ctf.slug-invalid" {
        uz: "Slug kichik lotin harflari, raqamlar va chiziqchadan iborat boʻlishi kerak.",
        ru: "Slug состоит из строчных латинских букв, цифр и дефисов.",
        en: "A slug is lower-case letters, digits and hyphens.",
    }
    /// Problem detail (409, `ctf-slug-taken`, admin create): the slug is in use.
    slug_taken() = "ctf.slug-taken" {
        uz: "Bu slug band.",
        ru: "Этот slug уже занят.",
        en: "This slug is taken.",
    }
    /// Field message (422, admin flag): a static flag or a pattern without its value.
    flag_value_required() = "ctf.flag-value-required" {
        uz: "Bayroq qiymati kerak.",
        ru: "Нужно значение флага.",
        en: "The flag's value is required.",
    }
    /// Field message (422, admin flag): a dynamic flag was given a value.
    flag_value_unused() = "ctf.flag-value-unused" {
        uz: "Dinamik bayroq qiymat olmaydi: u har bir ishtirokchi uchun hisoblanadi.",
        ru: "Динамический флаг не принимает значение: он вычисляется для каждого участника.",
        en: "A dynamic flag takes no value: it is computed for each participant.",
    }
    /// Field message (422, admin flag): a dynamic flag on a challenge without an instance.
    dynamic_needs_instance() = "ctf.dynamic-needs-instance" {
        uz: "Dinamik bayroq faqat lab muhitli topshiriqda ishlaydi.",
        ru: "Динамический флаг работает только в задании с лабораторной средой.",
        en: "A dynamic flag needs a challenge with a lab environment.",
    }
    /// Field message (422, admin flag): a pattern while `KUBESEC_SEALER_KEY` is not set.
    regex_needs_sealer() = "ctf.regex-needs-sealer" {
        uz: "Regex bayroq uchun serverda KUBESEC_SEALER_KEY sozlangan boʻlishi kerak.",
        ru: "Для флага-шаблона на сервере должен быть задан KUBESEC_SEALER_KEY.",
        en: "A regex flag needs KUBESEC_SEALER_KEY on the server.",
    }
    /// Field message (422, admin flag): the pattern does not compile. `reason` is the regex
    /// engine's message (English).
    regex_invalid(reason) = "ctf.regex-invalid" {
        uz: "Regex notoʻgʻri: {reason}",
        ru: "Неверный шаблон: {reason}",
        en: "Invalid pattern: {reason}",
    }
    /// Field message (422, admin challenge): an instance challenge without a lab template.
    template_required() = "ctf.template-required" {
        uz: "Lab muhitli topshiriq uchun lab shabloni kerak.",
        ru: "Заданию с лабораторной средой нужен шаблон лабораторной.",
        en: "A challenge with a lab environment needs a lab template.",
    }
    /// Field message (422, admin challenge): no lab template with this id. `id` is the id.
    template_missing(id) = "ctf.template-missing" {
        uz: "«{id}» lab shabloni topilmadi.",
        ru: "Шаблон лабораторной «{id}» не найден.",
        en: "Lab template \"{id}\" was not found.",
    }
    /// Field message (422, publishing a challenge): the lab template has no published version.
    /// `id` is the template.
    template_unpublished(id) = "ctf.template-unpublished" {
        uz: "«{id}» lab shabloni nashr qilinmagan.",
        ru: "Шаблон лабораторной «{id}» не опубликован.",
        en: "Lab template \"{id}\" is not published.",
    }
    /// Field message (422, admin challenge): a dynamic flag, but the lab template does not
    /// declare the seed `flag` or does not place `{{flag}}` in its setup. `id` is the template.
    template_needs_flag(id) = "ctf.template-needs-flag" {
        uz: "«{id}» shablonida «flag» seed eʼlon qilinishi va setup ichida ishlatilishi kerak.",
        ru: "В шаблоне «{id}» должен быть объявлен seed «flag», и setup должен его использовать.",
        en: "Template \"{id}\" must declare the seed \"flag\" and use it in its setup.",
    }
    /// Field message (422, admin challenge): dynamic scoring whose lowest value is above the
    /// points.
    min_points_range() = "ctf.min-points-range" {
        uz: "Eng kam ball 1 dan ball qiymatigacha boʻlishi kerak.",
        ru: "Минимум очков должен быть от 1 до значения очков.",
        en: "The lowest value must be between 1 and the points.",
    }
    /// Problem detail (422, `ctf-flag-missing`, publishing a challenge): it has no flag yet.
    flag_missing() = "ctf.flag-missing" {
        uz: "Topshiriqni nashr qilish uchun bayroq oʻrnatilishi kerak.",
        ru: "Чтобы опубликовать задание, задайте флаг.",
        en: "Set the flag before publishing the challenge.",
    }
    /// Field message (422, admin event): a time that is not RFC 3339.
    time_invalid() = "ctf.time-invalid" {
        uz: "Vaqt RFC 3339 koʻrinishida boʻlishi kerak.",
        ru: "Время должно быть в формате RFC 3339.",
        en: "A time must be RFC 3339.",
    }
    /// Field message (422, admin event): the end is not after the start.
    ends_before_start() = "ctf.ends-before-start" {
        uz: "Tugash vaqti boshlanishdan keyin boʻlishi kerak.",
        ru: "Окончание должно быть позже начала.",
        en: "The end must be after the start.",
    }
    /// Field message (422, admin event): the freeze is not between the start and the end.
    freeze_outside() = "ctf.freeze-outside" {
        uz: "Muzlatish vaqti boshlanish va tugash orasida boʻlishi kerak.",
        ru: "Заморозка должна быть между началом и окончанием.",
        en: "The freeze must be between the start and the end.",
    }
    /// Field message (422, admin event): a class event without a class.
    class_required() = "ctf.class-required" {
        uz: "Sinf uchun musobaqada sinf tanlanishi kerak.",
        ru: "Для соревнования класса нужно выбрать класс.",
        en: "A class competition needs a class.",
    }
    /// Field message (422, admin event): a team event needs 2 to 20 members a team, a solo event
    /// none.
    team_size_invalid() = "ctf.team-size-invalid" {
        uz: "Jamoaviy musobaqada jamoa hajmi 2 dan 20 gacha, yakkalikda esa boʻsh boʻlishi kerak.",
        ru: "В командном соревновании размер команды от 2 до 20, в личном его нет.",
        en: "A team competition needs a team size of 2 to 20; a solo one has none.",
    }
    /// Problem detail (409, `ctf-event-started`, admin): the start, the access, the mode or the
    /// team size of an event that has started cannot change, and it cannot be unpublished.
    event_started() = "ctf.event-started" {
        uz: "Musobaqa boshlangan: buni oʻzgartirib boʻlmaydi.",
        ru: "Соревнование уже началось: это изменить нельзя.",
        en: "The competition has started: this cannot change.",
    }
    /// Problem detail (422, `ctf-event-empty`, publishing an event): it has no challenges.
    event_empty() = "ctf.event-empty" {
        uz: "Musobaqaga kamida bitta topshiriq qoʻshing.",
        ru: "Добавьте в соревнование хотя бы одно задание.",
        en: "Add at least one challenge to the competition.",
    }
    /// Problem detail (422, `ctf-challenge-unpublished`, publishing an event or adding a
    /// challenge to a published one): a challenge is not published. `slug` is the challenge.
    challenge_unpublished(slug) = "ctf.challenge-unpublished" {
        uz: "«{slug}» topshirigʻi nashr qilinmagan.",
        ru: "Задание «{slug}» не опубликовано.",
        en: "Challenge \"{slug}\" is not published.",
    }
    /// Problem detail (422, `ctf-invite-missing`, publishing an invite event): no invite code
    /// was made yet.
    invite_missing() = "ctf.invite-missing" {
        uz: "Avval taklif kodini yarating.",
        ru: "Сначала создайте код приглашения.",
        en: "Make an invite code first.",
    }
    /// Problem detail (409, `ctf-challenge-in-event`, admin `PUT …/challenges`): a challenge
    /// cannot be removed from an event that has started.
    challenge_in_started_event() = "ctf.challenge-in-started-event" {
        uz: "Boshlangan musobaqadan topshiriqni olib tashlab boʻlmaydi: uni yashiring.",
        ru: "Из начавшегося соревнования задание убрать нельзя: скройте его.",
        en: "A challenge cannot be removed from a competition that has started: hide it.",
    }
    /// Field message (422, admin extend): the new end is not after the current one.
    extend_not_later() = "ctf.extend-not-later" {
        uz: "Yangi tugash vaqti hozirgisidan keyin boʻlishi kerak.",
        ru: "Новое окончание должно быть позже текущего.",
        en: "The new end must be after the current one.",
    }
    /// Problem detail (422, admin disqualify and reinstate): exactly one of `userId` and
    /// `teamId` is needed.
    whom_required() = "ctf.whom-required" {
        uz: "userId yoki teamId dan bittasini koʻrsating.",
        ru: "Укажите одно из двух: userId или teamId.",
        en: "Give exactly one of userId and teamId.",
    }
    /// Field message (422, attachments): the file is empty or larger than the limit. `mib` is
    /// the limit in MiB.
    attachment_size(mib) = "ctf.attachment-size" {
        uz: "Fayl boʻsh boʻlmasligi va {mib} MiB dan oshmasligi kerak.",
        ru: "Файл не должен быть пустым и больше {mib} МиБ.",
        en: "The file must not be empty or larger than {mib} MiB.",
    }
    /// Field message (422, attachments): a file name with a path, control characters or more
    /// than 120 characters.
    attachment_name() = "ctf.attachment-name" {
        uz: "Fayl nomi 1–120 belgi boʻlishi va yoʻl belgilarisiz yozilishi kerak.",
        ru: "Имя файла: от 1 до 120 символов, без символов пути.",
        en: "A file name has 1 to 120 characters and no path characters.",
    }
    /// Problem detail (409, `ctf-attachment-exists`, attachments): the challenge has a file with
    /// this name.
    attachment_exists() = "ctf.attachment-exists" {
        uz: "Bu nomli fayl bor.",
        ru: "Файл с таким именем уже есть.",
        en: "A file with this name exists.",
    }
    /// Field message (422, admin hints): a hint id that is not a hint of this challenge.
    hint_unknown() = "ctf.hint-unknown" {
        uz: "Bu maslahat ushbu topshiriqqa tegishli emas.",
        ru: "Эта подсказка не принадлежит этому заданию.",
        en: "This hint does not belong to this challenge.",
    }
}
