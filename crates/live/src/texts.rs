//! The live module's texts (D-200).

platform::texts! {
    /// Problem detail (404, `/api/v1/live/{id}/…`): no such live lesson, or not visible to the
    /// caller.
    live_lesson_not_found() = "live.live-lesson-not-found" {
        uz: "Jonli dars topilmadi.",
        ru: "Живой урок не найден.",
        en: "Live lesson not found.",
    }
    /// Field message (`GET /api/v1/live`, `GET /api/v1/live/attendance`, `to`): the period ends
    /// before it starts or is too long.
    period_too_long(days) = "live.period-too-long" {
        uz: "Davr boshlanishidan keyin tugashi va {days} kundan oshmasligi kerak.",
        ru: "Конец периода должен быть позже начала, но не дальше чем через {days, plural, one {# день} few {# дня} many {# дней} other {# дня}}.",
        en: "Must be after the start of the period and at most {days, plural, one {# day} other {# days}} later.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/start`): the lesson is not scheduled.
    start_needs_scheduled() = "live.start-needs-scheduled" {
        uz: "Faqat rejalashtirilgan jonli darsni boshlash mumkin.",
        ru: "Начать можно только запланированный живой урок.",
        en: "Only a scheduled live lesson can be started.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/end`): the lesson is not on air.
    end_needs_live() = "live.end-needs-live" {
        uz: "Faqat efirdagi jonli darsni yakunlash mumkin.",
        ru: "Завершить можно только живой урок, который идёт в эфире.",
        en: "Only a live lesson that is on air can be ended.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/cancel`): the lesson is not scheduled.
    cancel_needs_scheduled() = "live.cancel-needs-scheduled" {
        uz: "Faqat rejalashtirilgan jonli darsni bekor qilish mumkin.",
        ru: "Отменить можно только запланированный живой урок.",
        en: "Only a scheduled live lesson can be cancelled.",
    }
    /// Problem detail (409, a call to the video provider): the provider does not know the
    /// session.
    provider_session_unknown() = "live.provider-session-unknown" {
        uz: "Video xizmati bu sessiyani tanimaydi.",
        ru: "Видеосервис не знает этой сессии.",
        en: "The video provider does not know this session.",
    }
    /// Problem detail (409, a call to the video provider): the provider refused; `reason` is
    /// the provider's own message.
    provider_refused(reason) = "live.provider-refused" {
        uz: "Video xizmati soʻrovni rad etdi: {reason}",
        ru: "Видеосервис отклонил запрос: {reason}",
        en: "The video provider refused the request: {reason}",
    }
    /// Problem detail (503, a call to the video provider): no answer.
    provider_unavailable() = "live.provider-unavailable" {
        uz: "Video xizmati hozir javob bermayapti. Birozdan keyin qayta urinib koʻring.",
        ru: "Видеосервис сейчас не отвечает. Повторите попытку чуть позже.",
        en: "The video provider is not answering right now. Try again in a moment.",
    }
    /// Problem detail (503) and field message (`provider`, `POST`/`PATCH /api/v1/live`): this
    /// server has no such provider; `provider` is its code (`youtube`, `bbb`, …).
    provider_not_set_up(provider) = "live.provider-not-set-up" {
        uz: "Bu serverda {provider} video xizmati sozlanmagan.",
        ru: "На этом сервере видеосервис {provider} не настроен.",
        en: "The video provider {provider} is not set up on this server.",
    }
    /// Problem detail (404, `POST /api/v1/live/callbacks/bbb/recording-ready`): BigBlueButton is
    /// not configured.
    bbb_not_set_up() = "live.bbb-not-set-up" {
        uz: "Bu serverda BigBlueButton sozlanmagan.",
        ru: "На этом сервере BigBlueButton не настроен.",
        en: "BigBlueButton is not set up on this server.",
    }
    /// Problem detail (410, `POST /api/v1/live/callbacks/bbb/recording-ready`): no live lesson
    /// has the meeting.
    bbb_meeting_unknown() = "live.bbb-meeting-unknown" {
        uz: "Bu uchrashuvga tegishli jonli dars yoʻq.",
        ru: "Живого урока с этой встречей нет.",
        en: "No live lesson has this meeting.",
    }
    /// Problem detail (503, `POST /api/v1/live/callbacks/bbb/recording-ready`): the recording is
    /// not in BigBlueButton's list yet.
    bbb_recording_not_listed() = "live.bbb-recording-not-listed" {
        uz: "BigBlueButton bu yozuvni hali koʻrsatmayapti.",
        ru: "BigBlueButton пока не показывает эту запись.",
        en: "BigBlueButton does not list the recording yet.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/chat/ticket`): the lesson was cancelled.
    lesson_cancelled() = "live.lesson-cancelled" {
        uz: "Jonli dars bekor qilingan.",
        ru: "Живой урок отменён.",
        en: "The live lesson was cancelled.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/chat/ticket`): the lesson has no chat.
    no_chat() = "live.no-chat" {
        uz: "Bu jonli darsda chat yoʻq.",
        ru: "В этом живом уроке нет чата.",
        en: "This live lesson has no chat.",
    }
    /// Problem detail (400, `GET /api/v1/live/{id}/chat/ws`): not a WebSocket request; `reason`
    /// is the server library's message.
    socket_refused(reason) = "live.socket-refused" {
        uz: "WebSocket ulanishini ochib boʻlmadi: {reason}",
        ru: "Не удалось открыть соединение WebSocket: {reason}",
        en: "The WebSocket connection cannot be opened: {reason}",
    }
    /// Problem detail (409, `PUT /api/v1/live/{id}/chat/mutes/{user_id}`): the person is the
    /// teacher or the moderator who asks.
    cannot_mute_moderator() = "live.cannot-mute-moderator" {
        uz: "Oʻqituvchi yoki moderatorga chatda yozishni taqiqlab boʻlmaydi.",
        ru: "Преподавателю или модератору нельзя запретить писать в чат.",
        en: "The teacher or a moderator cannot be muted.",
    }
    /// Field message (`PUT /api/v1/live/{id}/questions/{question_id}/status`, `status`): back to
    /// pending.
    question_not_back_to_pending() = "live.question-not-back-to-pending" {
        uz: "Savolni yana kutilayotgan holatiga qaytarib boʻlmaydi.",
        ru: "Вопрос нельзя вернуть в ожидание.",
        en: "A question cannot go back to pending.",
    }
    /// Problem detail (404, deleting or pinning a chat message).
    chat_message_not_found() = "live.chat-message-not-found" {
        uz: "Chat xabari topilmadi.",
        ru: "Сообщение чата не найдено.",
        en: "Chat message not found.",
    }
    /// Problem detail (404, `PUT /api/v1/live/{id}/questions/{question_id}/status`).
    question_not_found() = "live.question-not-found" {
        uz: "Savol topilmadi.",
        ru: "Вопрос не найден.",
        en: "Question not found.",
    }
    /// Field message (`POST`/`PATCH /api/v1/live`, `classId`): a class-only lesson without a
    /// class.
    class_required() = "live.class-required" {
        uz: "Faqat sinf uchun ochiq jonli darsga sinfni tanlang.",
        ru: "Для живого урока только для класса выберите класс.",
        en: "Choose the class of a class-only live lesson.",
    }
    /// Field message (`POST`/`PATCH /api/v1/live`, `startsAt`): the start is not in the future.
    start_in_past() = "live.start-in-past" {
        uz: "Boshlanish vaqti kelajakda boʻlishi kerak.",
        ru: "Время начала должно быть в будущем.",
        en: "The start time must be in the future.",
    }
    /// Problem detail (409, `PATCH /api/v1/live/{id}`): the lesson is not scheduled.
    only_scheduled_changes() = "live.only-scheduled-changes" {
        uz: "Faqat rejalashtirilgan jonli darsni oʻzgartirish mumkin.",
        ru: "Изменить можно только запланированный живой урок.",
        en: "Only a scheduled live lesson can be changed.",
    }
    /// Problem detail (409, `PATCH /api/v1/live/{id}` with another provider): the old provider
    /// has a session.
    provider_session_exists() = "live.provider-session-exists" {
        uz: "Jonli darsning video xizmatida sessiyasi bor. Darsni bekor qiling va yangisini rejalashtiring.",
        ru: "У живого урока уже есть сессия в видеосервисе. Отмените урок и запланируйте новый.",
        en: "The live lesson already has a session at its video provider. Cancel it and plan a new one.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/start`): the provider's session is over.
    provider_session_ended() = "live.provider-session-ended" {
        uz: "Video xizmatidagi sessiya allaqachon tugagan.",
        ru: "Сессия в видеосервисе уже завершилась.",
        en: "The session at the video provider has already ended.",
    }
    /// Field message (`POST`/`PATCH /api/v1/live`, `classId`): a class the teacher does not
    /// teach.
    class_not_taught() = "live.class-not-taught" {
        uz: "Faqat oʻzingiz dars beradigan sinfni tanlash mumkin.",
        ru: "Можно выбрать только класс, в котором вы преподаёте.",
        en: "You can only choose a class you teach.",
    }
    /// Problem detail (409, `GET /api/v1/live/{id}/join`): the lesson is not on air.
    not_on_air() = "live.not-on-air" {
        uz: "Jonli dars hozir efirda emas.",
        ru: "Живой урок сейчас не в эфире.",
        en: "The live lesson is not on air.",
    }
    /// Problem detail (409, `GET /api/v1/live/{id}/recording`): the lesson has not ended.
    not_ended() = "live.not-ended" {
        uz: "Jonli dars hali tugamagan.",
        ru: "Живой урок ещё не закончился.",
        en: "The live lesson has not ended yet.",
    }
    /// Problem detail (409, `PUT /api/v1/live/{id}/reminder`): the lesson is no longer scheduled.
    no_longer_scheduled() = "live.no-longer-scheduled" {
        uz: "Jonli dars endi rejalashtirilgan emas.",
        ru: "Живой урок больше не запланирован.",
        en: "The live lesson is no longer scheduled.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/stream-key`): too early for the stream key.
    stream_key_later(minutes) = "live.stream-key-later" {
        uz: "Translyatsiya kaliti boshlanishdan {minutes} daqiqa oldin ochiladi.",
        ru: "Ключ трансляции доступен за {minutes, plural, one {# минуту} few {# минуты} many {# минут} other {# минуты}} до начала.",
        en: "The stream key is available {minutes, plural, one {# minute} other {# minutes}} before the start.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/stream-key`): the lesson is over.
    lesson_over() = "live.lesson-over" {
        uz: "Jonli dars tugagan yoki bekor qilingan.",
        ru: "Живой урок закончился или отменён.",
        en: "The live lesson has ended or was cancelled.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/stream-key/rotate`): on air.
    stream_key_fixed_on_air() = "live.stream-key-fixed-on-air" {
        uz: "Efir vaqtida translyatsiya kalitini almashtirib boʻlmaydi.",
        ru: "Во время эфира ключ трансляции заменить нельзя.",
        en: "The stream key cannot be replaced on air.",
    }
    /// Problem detail (409, `POST /api/v1/live/{id}/stream-key`): the provider takes no stream
    /// from the teacher.
    no_stream() = "live.no-stream" {
        uz: "Bu video xizmati translyatsiya qabul qilmaydi.",
        ru: "Этот видеосервис не принимает трансляцию.",
        en: "This video provider does not take a stream.",
    }
    /// Problem detail (409 `video-not-unlisted`, `POST /api/v1/live/{id}/stream-key`): the video
    /// is not unlisted on YouTube, so the stream key is not handed out.
    video_not_unlisted() = "live.video-not-unlisted" {
        uz: "Darsning YouTube videosi «havola orqali» holatida emas, shuning uchun translyatsiya kaliti berilmaydi. Dars hali boshlanmagan boʻlsa, uni qayta saqlang: video toʻgʻri holatga qaytadi.",
        ru: "Видео на YouTube не в режиме «Доступ по ссылке», поэтому ключ трансляции не выдаётся. Если урок ещё не начался, сохраните его заново: видео вернётся в нужный режим.",
        en: "The video on YouTube is not unlisted, so the stream key is not handed out. If the lesson has not started, save it again: that puts the video right.",
    }
    /// Problem detail (409, `PUT …/live/{id}/video`, `POST …/live/{id}/video/hide`): the lesson is
    /// not on YouTube.
    no_video_privacy() = "live.no-video-privacy" {
        uz: "Buni faqat YouTube darslari uchun tanlash mumkin.",
        ru: "Это можно выбрать только для уроков на YouTube.",
        en: "This can be chosen only for lessons on YouTube.",
    }
    /// Problem detail (409, `POST …/live/{id}/video/hide`): the lesson has not started.
    nothing_to_hide() = "live.nothing-to-hide" {
        uz: "Dars hali boshlanmagan, yashiradigan video yoʻq. Dars boʻlmasa, uni bekor qiling.",
        ru: "Урок ещё не начался, скрывать нечего. Если он не состоится, отмените его.",
        en: "The lesson has not started, so there is no video to hide. If it will not take place, cancel it.",
    }
    /// Problem detail (409 `lesson-on-air`, `POST …/live/{id}/video/hide` without `confirmLive`).
    hide_on_air() = "live.hide-on-air" {
        uz: "Dars hozir efirda. Videoni yashirsangiz, oʻquvchilar uni koʻra olmay qoladi.",
        ru: "Урок сейчас в эфире. Если скрыть видео, ученики перестанут его видеть.",
        en: "The lesson is on air. If you hide the video, learners can no longer see it.",
    }
    /// Problem detail (409, `POST …/admin/live/{id}/video/retry`): no change of the video failed.
    nothing_to_retry() = "live.nothing-to-retry" {
        uz: "Bu darsda qayta urinib koʻriladigan narsa yoʻq.",
        ru: "У этого урока нечего повторять.",
        en: "There is nothing to try again for this lesson.",
    }
    /// Problem detail (409, `PUT …/live/{id}/video`, `POST …/live/{id}/video/hide`): the lesson
    /// started or ended while the request was handled.
    lesson_changed_meanwhile() = "live.lesson-changed-meanwhile" {
        uz: "Dars holati hozirgina oʻzgardi. Qayta urinib koʻring.",
        ru: "Состояние урока только что изменилось. Повторите попытку.",
        en: "The state of the lesson has just changed. Try again.",
    }
    /// Problem detail (409, `GET /api/v1/live/{id}/join`): on air, and its video was hidden.
    video_not_available() = "live.video-not-available" {
        uz: "Bu darsning videosi hozir mavjud emas.",
        ru: "Видео этого урока сейчас недоступно.",
        en: "The video of this lesson is not available right now.",
    }
}
