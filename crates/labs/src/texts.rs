//! The labs module's texts (D-200). The web app shows its own texts for the lab problem codes
//! (`lab-queue-full` and the others); these are the API's `title` and `detail` for every other
//! client. The check names and check results further down are what the lab page shows.

platform::texts! {
    /// Problem detail (404, lab routes): no lab session with this id for the caller.
    session_not_found() = "labs.session-not-found" {
        uz: "Lab sessiyasi topilmadi.",
        ru: "Сессия лабораторной не найдена.",
        en: "Lab session not found.",
    }
    /// Problem detail (404, `GET /api/v1/lessons/{id}/labs`, `POST /api/v1/labs/sessions`): the
    /// lesson is not a lab lesson of a published course.
    lesson_not_found() = "labs.lesson-not-found" {
        uz: "Dars topilmadi.",
        ru: "Урок не найден.",
        en: "Lesson not found.",
    }
    /// Problem detail (404, starting a lesson's lab): the caller is not enrolled in the course.
    enrollment_not_found() = "labs.enrollment-not-found" {
        uz: "Siz bu kursga yozilmagansiz.",
        ru: "Вы не записаны на этот курс.",
        en: "You are not enrolled in this course.",
    }
    /// Problem detail (404, `POST /api/v1/labs/sessions`): no template with this id.
    template_not_found() = "labs.template-not-found" {
        uz: "Lab shabloni topilmadi.",
        ru: "Шаблон лабораторной не найден.",
        en: "Lab template not found.",
    }
    /// Problem detail (404, admin lab template routes): no such version of the template.
    template_version_not_found() = "labs.template-version-not-found" {
        uz: "Lab shablonining bu versiyasi topilmadi.",
        ru: "Эта версия шаблона лабораторной не найдена.",
        en: "This version of the lab template was not found.",
    }
    /// Problem detail (404, `lab-template-unpublished`, `POST /api/v1/labs/sessions`): the
    /// template exists but has no published version.
    template_unpublished() = "labs.template-unpublished" {
        uz: "Bu lab hali nashr qilinmagan.",
        ru: "Эта лабораторная ещё не опубликована.",
        en: "This lab is not published yet.",
    }
    /// Problem detail (402, starting a lab): the caller's plan does not include it. `plan` is
    /// the plan's name (`platform::texts::plan_name`).
    plan_required(plan) = "labs.plan-required" {
        uz: "Bu lab «{plan}» tarifiga kiradi.",
        ru: "Эта лабораторная входит в тариф «{plan}».",
        en: "This lab is part of the {plan} plan.",
    }
    /// Problem detail (503, `lab-paused`, `POST /api/v1/labs/sessions`): an administrator
    /// paused new sessions.
    starts_paused() = "labs.starts-paused" {
        uz: "Yangi lab sessiyalari vaqtincha toʻxtatilgan. Keyinroq urinib koʻring.",
        ru: "Запуск новых сессий лабораторных временно приостановлен. Попробуйте позже.",
        en: "New lab sessions are paused for now. Try again later.",
    }
    /// Problem detail (503, `lab-queue-full`, `POST /api/v1/labs/sessions`).
    queue_full() = "labs.queue-full" {
        uz: "Lab navbati toʻla. Birozdan keyin qayta urinib koʻring.",
        ru: "Очередь лабораторных заполнена. Повторите попытку чуть позже.",
        en: "The lab queue is full. Try again in a moment.",
    }
    /// Problem detail (409, `lab-active-exists`, `POST /api/v1/labs/sessions`).
    active_session_exists() = "labs.active-session-exists" {
        uz: "Sizda ishlab turgan lab sessiyasi bor. Avval uni yakunlang.",
        ru: "У вас уже есть активная сессия лабораторной. Сначала завершите её.",
        en: "You already have a running lab session. End it first.",
    }
    /// Problem detail (422, `lab-lesson-mismatch`, `POST /api/v1/labs/sessions`): the lesson's
    /// lab is another template.
    lesson_mismatch() = "labs.lesson-mismatch" {
        uz: "Bu darsning labi boshqa shablondan.",
        ru: "У этого урока лабораторная из другого шаблона.",
        en: "This lesson's lab uses another template.",
    }
    /// Problem detail (422, starting the instance of a CTF challenge): the challenge gives the
    /// session a value for a seed its lab template does not declare. `name` is the seed.
    instance_seed_unknown(name) = "labs.instance-seed-unknown" {
        uz: "Lab shablonida «{name}» nomli seed yoʻq.",
        ru: "В шаблоне лабораторной нет seed с именем «{name}».",
        en: "The lab template has no seed named \"{name}\".",
    }
    /// Problem detail (422, `lab-lesson-required`, `POST /api/v1/labs/sessions`): a lesson's lab
    /// started without `lessonId`.
    lesson_required() = "labs.lesson-required" {
        uz: "Bu lab darsga tegishli: lessonId majburiy.",
        ru: "Эта лабораторная относится к уроку: укажите lessonId.",
        en: "This lab belongs to a lesson: lessonId is required.",
    }
    /// Problem detail (409, `lab-not-usable`, extend and terminal): the session is not ready or
    /// has ended.
    session_not_usable() = "labs.session-not-usable" {
        uz: "Sessiyadan hozir foydalanib boʻlmaydi: u hali tayyor emas yoki yakunlangan.",
        ru: "Сессией сейчас нельзя пользоваться: она ещё не готова или уже завершена.",
        en: "The session cannot be used now: it is not ready yet, or it has ended.",
    }
    /// Problem detail (409, `lab-passed`, `POST /api/v1/labs/sessions/{id}/extend`).
    passed_cannot_extend() = "labs.passed-cannot-extend" {
        uz: "Topshirilgan lab vaqtini uzaytirib boʻlmaydi.",
        ru: "Время пройденной лабораторной продлить нельзя.",
        en: "A passed lab cannot be extended.",
    }
    /// Problem detail (409, `lab-no-extensions`, `POST /api/v1/labs/sessions/{id}/extend`).
    no_extensions_left() = "labs.no-extensions-left" {
        uz: "Vaqtni uzaytirish imkoniyatlari tugagan.",
        ru: "Продления закончились.",
        en: "No extensions are left.",
    }
    /// Problem detail (409, `lab-no-checks`, `POST /api/v1/labs/sessions/{id}/checks`): a
    /// playground has nothing to check.
    playground_has_no_checks() = "labs.playground-has-no-checks" {
        uz: "Mashq muhitida tekshiruvlar yoʻq.",
        ru: "В песочнице нет проверок.",
        en: "A playground has no checks.",
    }
    /// Problem detail (409, `lab-check-running`, `POST /api/v1/labs/sessions/{id}/checks`).
    check_running() = "labs.check-running" {
        uz: "Tekshiruv allaqachon ishlayapti. Natijasini kuting.",
        ru: "Проверка уже идёт. Дождитесь результата.",
        en: "A check is running already. Wait for its result.",
    }
    /// Problem detail (409, `lab-passed`, `POST /api/v1/labs/sessions/{id}/checks`).
    passed_no_checks() = "labs.passed-no-checks" {
        uz: "Lab topshirilgan: tekshiruvlar endi ishga tushmaydi.",
        ru: "Лабораторная пройдена: проверки больше не запускаются.",
        en: "The lab is passed: checks do not run any more.",
    }
    /// Problem detail (409, `lab-not-usable`, `POST /api/v1/labs/sessions/{id}/checks`): the
    /// session is neither ready nor failed.
    checks_need_ready_session() = "labs.checks-need-ready-session" {
        uz: "Tekshiruvlar faqat sessiya tayyor boʻlganda ishlaydi.",
        ru: "Проверки запускаются, только когда сессия готова.",
        en: "Checks run only when the session is ready.",
    }
    /// Field message (`POST /api/v1/labs/sessions/{id}/checks`, `answers.<id>`): the lab has no
    /// answer check with this id.
    unknown_answer_check() = "labs.unknown-answer-check" {
        uz: "Bu labda bunday javob tekshiruvi yoʻq.",
        ru: "В этой лабораторной нет такой проверки ответа.",
        en: "This lab has no answer check with this id.",
    }
    /// Problem detail (503, lab check routes): checks are not set up on this server.
    checks_not_configured() = "labs.checks-not-configured" {
        uz: "Bu serverda lab tekshiruvlari sozlanmagan.",
        ru: "На этом сервере проверки лабораторных не настроены.",
        en: "Lab checks are not set up on this server.",
    }
    /// Problem detail (501, `POST /api/v1/labs/sessions/{id}/terminal`): terminals are not set
    /// up on this server.
    terminal_not_configured() = "labs.terminal-not-configured" {
        uz: "Bu serverda lab terminali sozlanmagan.",
        ru: "На этом сервере терминал лабораторных не настроен.",
        en: "Lab terminals are not set up on this server.",
    }
    /// Problem detail (409, `lab-template-exists`, admin: creating a lab template).
    template_exists() = "labs.template-exists" {
        uz: "Bu identifikatorli lab shabloni allaqachon bor.",
        ru: "Шаблон лабораторной с таким идентификатором уже есть.",
        en: "A lab template with this id exists already.",
    }
    /// Problem detail (409, `lab-template-transition`, admin: changing a version's status).
    /// `from` and `to` are the statuses' names ([`template_status`]).
    template_transition(from, to) = "labs.template-transition" {
        uz: "«{from}» holatidagi versiyani «{to}» holatiga oʻtkazib boʻlmaydi.",
        ru: "Версию в статусе «{from}» нельзя перевести в статус «{to}».",
        en: "A version that is “{from}” cannot become “{to}”.",
    }
    /// A lab template version's status, inside [`template_transition`]: `draft`, `testing`,
    /// `published` or `disabled`.
    template_status(status) = "labs.template-status" {
        uz: "{status, select, draft {qoralama} testing {sinovda} published {nashr qilingan} disabled {oʻchirilgan} other {{status}}}",
        ru: "{status, select, draft {черновик} testing {тестирование} published {опубликована} disabled {отключена} other {{status}}}",
        en: "{status, select, draft {draft} testing {testing} published {published} disabled {disabled} other {{status}}}",
    }

    // A check's name in the lab page's task list when the template gives the check no `title`
    // (`kind` and `unit` are names from the template, never translated).

    /// Lab page, task list: name of a `k8s_resource` check without a title.
    check_k8s_resource(kind) = "labs.check.k8s-resource" {
        uz: "{kind} mavjud",
        ru: "{kind} существует",
        en: "{kind} exists",
    }
    /// Lab page, task list: name of a `behaviour_probe` check without a title.
    check_behaviour_probe() = "labs.check.behaviour-probe" {
        uz: "Xatti-harakat tekshiruvi",
        ru: "Проверка поведения",
        en: "Behaviour check",
    }
    /// Lab page, task list: name of an `http` check without a title.
    check_http() = "labs.check.http" {
        uz: "HTTP javob beradi",
        ru: "HTTP отвечает",
        en: "HTTP responds",
    }
    /// Lab page, task list: name of a `tcp` check without a title.
    check_tcp() = "labs.check.tcp" {
        uz: "TCP ulanish",
        ru: "TCP-подключение",
        en: "TCP connection",
    }
    /// Lab page, task list: name of a `dns` check without a title.
    check_dns() = "labs.check.dns" {
        uz: "DNS ishlaydi",
        ru: "DNS работает",
        en: "DNS works",
    }
    /// Lab page, task list: name of a `service` check (a systemd unit) without a title.
    check_service(unit) = "labs.check.service" {
        uz: "{unit} xizmati holati",
        ru: "Состояние службы {unit}",
        en: "State of the {unit} service",
    }
    /// Lab page, task list: name of a `file` check without a title.
    check_file() = "labs.check.file" {
        uz: "Fayl holati",
        ru: "Состояние файла",
        en: "File state",
    }
    /// Lab page, task list: name of a `script_test` check without a title.
    check_script_test() = "labs.check.script-test" {
        uz: "Skript testlardan oʻtadi",
        ru: "Скрипт проходит тесты",
        en: "The script passes its tests",
    }
    /// Lab page, task list: name of a `probe_script` check without a title.
    check_probe_script() = "labs.check.probe-script" {
        uz: "Natija tashqaridan tekshiriladi",
        ru: "Результат проверяется снаружи",
        en: "The result is checked from outside",
    }
    /// Lab page, task list: name of a `policy` check without a title.
    check_policy() = "labs.check.policy" {
        uz: "Siyosat talablari",
        ru: "Требования политики",
        en: "Policy requirements",
    }

    // What a failed check says to the learner on the lab page (written by the lab-checker, shown
    // in the reader's language). Each says what is wrong and never the expected value. Hosts,
    // ports, URLs, names, paths, units and kinds come from the template or the environment and
    // are never translated. A template's own `fail_message` replaces these and is shown as written.

    /// Lab page, a check in `error`: the checker could not run it (the environment did not answer).
    result_could_not_run() = "labs.result.could-not-run" {
        uz: "Tekshiruvni bajarib boʻlmadi: muhit javob bermadi. Bu sizning xatoingiz emas, birozdan soʻng qayta tekshiring.",
        ru: "Не удалось выполнить проверку: среда не ответила. Это не ваша ошибка, проверьте ещё раз чуть позже.",
        en: "The check could not run: the environment did not respond. This is not your fault; check again in a moment.",
    }
    /// Lab page, failed `answer` check: the learner sent no value for it. `prompt` is the
    /// template's question.
    result_answer_missing(prompt) = "labs.result.answer-missing" {
        uz: "Javob kiritilmagan: «{prompt}» maydonini toʻldiring.",
        ru: "Ответ не введён: заполните поле «{prompt}».",
        en: "No answer given: fill in “{prompt}”.",
    }
    /// Lab page, failed `answer` check: the value is wrong. `prompt` is the template's question.
    result_answer_wrong(prompt) = "labs.result.answer-wrong" {
        uz: "«{prompt}» uchun javob notoʻgʻri. Qayta tekshirib koʻring.",
        ru: "Неверный ответ на «{prompt}». Проверьте и попробуйте ещё раз.",
        en: "The answer to “{prompt}” is wrong. Check it and try again.",
    }
    /// Lab page, failed `service` check: the unit should be running and is not.
    result_service_not_running(unit) = "labs.result.service-not-running" {
        uz: "{unit} xizmati ishlamayapti.",
        ru: "Служба {unit} не работает.",
        en: "The {unit} service is not running.",
    }
    /// Lab page, failed `service` check: the unit should be stopped and is running.
    result_service_still_running(unit) = "labs.result.service-still-running" {
        uz: "{unit} xizmati hali ham ishlayapti.",
        ru: "Служба {unit} всё ещё работает.",
        en: "The {unit} service is still running.",
    }
    /// Lab page, failed `service` check: the unit should start at boot and does not.
    result_service_not_enabled(unit) = "labs.result.service-not-enabled" {
        uz: "{unit} xizmati tizim yuklanganda avtomatik ishga tushmaydi.",
        ru: "Служба {unit} не запускается автоматически при загрузке системы.",
        en: "The {unit} service does not start automatically at boot.",
    }
    /// Lab page, failed `service` check: the unit should not start at boot and does.
    result_service_still_enabled(unit) = "labs.result.service-still-enabled" {
        uz: "{unit} xizmati hali ham avtomatik ishga tushadi.",
        ru: "Служба {unit} всё ещё запускается автоматически.",
        en: "The {unit} service still starts automatically.",
    }
    /// Lab page, failed `tcp` check or connect probe: `target` (`host:port`) should accept a
    /// connection and does not.
    result_connect_failed(target) = "labs.result.connect-failed" {
        uz: "{target} ga ulanib boʻlmadi.",
        ru: "Не удалось подключиться к {target}.",
        en: "Could not connect to {target}.",
    }
    /// Lab page, failed `tcp` check or connect probe: `target` (`host:port`) should refuse
    /// connections and accepts them.
    result_connect_still_open(target) = "labs.result.connect-still-open" {
        uz: "{target} ga ulanish hali ham ochiq.",
        ru: "Подключение к {target} всё ещё открыто.",
        en: "Connections to {target} are still open.",
    }
    /// Lab page, failed `http` check: no HTTP answer from `url`.
    result_http_no_answer(url) = "labs.result.http-no-answer" {
        uz: "{url} manzili javob bermadi.",
        ru: "Адрес {url} не ответил.",
        en: "{url} did not respond.",
    }
    /// Lab page, failed `http` check: `url` answered with another status code (`status`, e.g. 404).
    result_http_status(url, status) = "labs.result.http-status" {
        uz: "{url} soʻroviga kutilgan javob kelmadi (holat kodi {status}).",
        ru: "Запрос к {url} не получил ожидаемого ответа (код состояния {status}).",
        en: "The request to {url} did not get the expected response (status code {status}).",
    }
    /// Lab page, failed `http` check: `url` answered, but its body does not match.
    result_http_body(url) = "labs.result.http-body" {
        uz: "{url} javob berdi, lekin javob mazmuni talabga mos emas.",
        ru: "{url} ответил, но содержимое ответа не соответствует требованиям.",
        en: "{url} responded, but the response body does not meet the requirements.",
    }
    /// Lab page, failed `dns` check: `name` should resolve and the DNS query got no answer.
    result_dns_unresolved(name) = "labs.result.dns-unresolved" {
        uz: "{name} nomi aniqlanmadi: DNS soʻrovi javobsiz qoldi.",
        ru: "Имя {name} не разрешилось: DNS-запрос остался без ответа.",
        en: "{name} did not resolve: the DNS query got no answer.",
    }
    /// Lab page, failed `dns` check or resolve probe: `name` should not resolve and does.
    result_dns_still_resolves(name) = "labs.result.dns-still-resolves" {
        uz: "{name} nomi hali ham aniqlanyapti.",
        ru: "Имя {name} всё ещё разрешается.",
        en: "{name} still resolves.",
    }
    /// Lab page, failed `dns` check: `name` resolves, but not to the expected address.
    result_dns_wrong_address(name) = "labs.result.dns-wrong-address" {
        uz: "{name} nomi aniqlandi, lekin kutilgan manzilga emas.",
        ru: "Имя {name} разрешилось, но не в ожидаемый адрес.",
        en: "{name} resolved, but not to the expected address.",
    }
    /// Lab page, failed resolve probe: `name` should resolve and does not.
    result_name_unresolved(name) = "labs.result.name-unresolved" {
        uz: "{name} nomi aniqlanmadi.",
        ru: "Имя {name} не разрешилось.",
        en: "{name} did not resolve.",
    }
    /// Lab page, failed `file` check: `file` (a path) should exist and does not.
    result_file_missing(file) = "labs.result.file-missing" {
        uz: "{file} fayli topilmadi.",
        ru: "Файл {file} не найден.",
        en: "The file {file} was not found.",
    }
    /// Lab page, failed `file` check: `file` (a path) should be gone and still exists.
    result_file_still_exists(file) = "labs.result.file-still-exists" {
        uz: "{file} fayli hali ham mavjud.",
        ru: "Файл {file} всё ещё существует.",
        en: "The file {file} still exists.",
    }
    /// Lab page, failed `file` check: the file's permissions are not the required ones.
    result_file_mode(file) = "labs.result.file-mode" {
        uz: "{file} faylining ruxsatlari talabga mos emas.",
        ru: "Права доступа к файлу {file} не соответствуют требованиям.",
        en: "The permissions of {file} do not meet the requirements.",
    }
    /// Lab page, failed `file` check: the file's owner or group is not the required one.
    result_file_owner(file) = "labs.result.file-owner" {
        uz: "{file} faylining egasi talabga mos emas.",
        ru: "Владелец файла {file} не соответствует требованиям.",
        en: "The owner of {file} does not meet the requirements.",
    }
    /// Lab page, failed `file` check: the file's content does not match.
    result_file_content(file) = "labs.result.file-content" {
        uz: "{file} faylining mazmuni talabga mos emas.",
        ru: "Содержимое файла {file} не соответствует требованиям.",
        en: "The content of {file} does not meet the requirements.",
    }
    /// Lab page, failed `k8s_resource` check: `object` (a kind, or a kind and a name, e.g.
    /// `Deployment web`) should exist and does not.
    result_object_missing(object) = "labs.result.object-missing" {
        uz: "{object} topilmadi.",
        ru: "Объект {object} не найден.",
        en: "{object} was not found.",
    }
    /// Lab page, failed `k8s_resource` check: `object` should be gone and still exists.
    result_object_still_exists(object) = "labs.result.object-still-exists" {
        uz: "{object} hali ham mavjud.",
        ru: "Объект {object} всё ещё существует.",
        en: "{object} still exists.",
    }
    /// Lab page, failed `k8s_resource` check: the number of `kind` objects is not the required one.
    result_object_count(kind) = "labs.result.object-count" {
        uz: "{kind} obyektlari soni talabga mos emas.",
        ru: "Количество объектов {kind} не соответствует требованиям.",
        en: "The number of {kind} objects does not meet the requirements.",
    }
    /// Lab page, failed `k8s_resource` check: a field (`field`, a JSONPath) of `object` does not
    /// match.
    result_object_field(object, field) = "labs.result.object-field" {
        uz: "{object}: {field} maydoni talabga mos emas.",
        ru: "{object}: поле {field} не соответствует требованиям.",
        en: "{object}: the field {field} does not meet the requirements.",
    }
    /// Lab page, failed create probe: the object was refused, but the refusal does not give the
    /// expected reason.
    result_refused_otherwise() = "labs.result.refused-otherwise" {
        uz: "Obyekt rad etildi, lekin kutilgan sabab bilan emas.",
        ru: "Объект отклонён, но не по ожидаемой причине.",
        en: "The object was refused, but not for the expected reason.",
    }
    /// Lab page, failed create probe: an object that should be refused was created.
    result_created_anyway() = "labs.result.created-anyway" {
        uz: "Talabga zid obyekt yaratildi: himoya ishlamayapti.",
        ru: "Создан объект, нарушающий требования: защита не работает.",
        en: "An object that breaks the requirements was created: the protection is not working.",
    }
    /// Lab page, failed create probe: an object that should be accepted was refused.
    result_create_refused() = "labs.result.create-refused" {
        uz: "Obyektni yaratib boʻlmadi: u rad etildi.",
        ru: "Не удалось создать объект: он был отклонён.",
        en: "The object could not be created: it was refused.",
    }
    /// Lab page, failed access probe: `subject` (a user or ServiceAccount) can still do `action`
    /// (e.g. `get secrets`).
    result_access_still_allowed(subject, action) = "labs.result.access-still-allowed" {
        uz: "{subject} hali ham `{action}` amalini bajara oladi.",
        ru: "{subject} всё ещё может выполнить `{action}`.",
        en: "{subject} can still do `{action}`.",
    }
    /// Lab page, failed access probe: `subject` should be able to do `action` and cannot.
    result_access_denied(subject, action) = "labs.result.access-denied" {
        uz: "{subject} `{action}` amalini bajara olmayapti.",
        ru: "{subject} не может выполнить `{action}`.",
        en: "{subject} cannot do `{action}`.",
    }
    /// Lab page, failed `script_test` check: the learner's script at `path` is larger than `kib`
    /// KiB.
    result_script_too_large(path, kib) = "labs.result.script-too-large" {
        uz: "{path} skripti juda katta ({kib} KiB dan ortiq).",
        ru: "Скрипт {path} слишком большой (более {kib} KiB).",
        en: "The script {path} is too large (over {kib} KiB).",
    }
    /// Lab page, failed `script_test` check: the script at `path` is missing or cannot run.
    result_script_not_runnable(path) = "labs.result.script-not-runnable" {
        uz: "{path} skripti topilmadi yoki ishga tushirib boʻlmadi.",
        ru: "Скрипт {path} не найден или не запускается.",
        en: "The script {path} was not found or could not be run.",
    }
    /// Lab page, failed `script_test` check: the script ran out of time in test case `number`
    /// (1, 2, …).
    result_script_timed_out(path, number) = "labs.result.script-timed-out" {
        uz: "{path} skripti {number}-sinovda vaqt chegarasidan oshib ketdi.",
        ru: "Скрипт {path} превысил лимит времени в тесте № {number}.",
        en: "The script {path} ran out of time in test {number}.",
    }
    /// Lab page, failed `script_test` check: test case `number` (1, 2, …) did not give the
    /// expected result.
    result_script_wrong(path, number) = "labs.result.script-wrong" {
        uz: "{path} skripti {number}-sinovda kutilgan natijani bermadi.",
        ru: "Скрипт {path} не дал ожидаемого результата в тесте № {number}.",
        en: "The script {path} did not give the expected result in test {number}.",
    }
    /// Lab page, failed `probe_script` check: the lab's own probe got no result in time.
    result_probe_timed_out() = "labs.result.probe-timed-out" {
        uz: "Tekshiruv vaqt chegarasida natija olmadi: xizmat javob bermayapti.",
        ru: "Проверка не получила результат вовремя: сервис не отвечает.",
        en: "The check got no result in time: the service is not responding.",
    }
    /// Lab page, failed `probe_script` check: the probe's result is not the expected one.
    result_probe_wrong() = "labs.result.probe-wrong" {
        uz: "Natija kutilganidek emas.",
        ru: "Результат не такой, как ожидалось.",
        en: "The result is not what was expected.",
    }
    /// Lab page, failed `policy` check: the template's Rego rules found `count` violations.
    result_policy_violations(count) = "labs.result.policy-violations" {
        uz: "Siyosat tekshiruvi {count} ta qoidabuzarlik topdi.",
        ru: "Проверка политики нашла {count, plural, one {# нарушение} few {# нарушения} many {# нарушений} other {# нарушения}}.",
        en: "The policy check found {count, plural, one {# violation} other {# violations}}.",
    }
}

/// The texts a stored check result may name: the lab-checker writes them, core-api renders them
/// in the reader's language ([`crate::check::CheckRun::localize`]).
pub fn stored() -> [&'static [&'static platform::text::Text]; 2] {
    [ALL, platform::texts::ALL]
}
