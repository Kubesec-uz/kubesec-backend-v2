//! The assessment module's texts (D-200): problems of exams, attempts and quizzes, and of exam
//! and quiz editing in the admin app. Enrolment and plan problems use the learning module's texts.

platform::texts! {
    /// Problem detail (404, `GET /api/v1/courses/{slug}/exam`, `POST /api/v1/exams/{id}/attempts`,
    /// admin exam editing): no such exam, or it is not published.
    exam_not_found() = "assessment.exam-not-found" {
        uz: "Imtihon topilmadi.",
        ru: "Экзамен не найден.",
        en: "Exam not found.",
    }
    /// Problem detail (404, the `/api/v1/attempts/{id}/…` routes): no such attempt of the caller.
    attempt_not_found() = "assessment.attempt-not-found" {
        uz: "Urinish topilmadi.",
        ru: "Попытка не найдена.",
        en: "Attempt not found.",
    }
    /// Problem detail (404, `PUT` and `DELETE /api/v1/admin/exams/{id}/questions/{qid}`): no
    /// such question in the exam.
    question_not_found() = "assessment.question-not-found" {
        uz: "Savol topilmadi.",
        ru: "Вопрос не найден.",
        en: "Question not found.",
    }
    /// Problem detail (404, `GET /api/v1/lessons/{id}/quiz`,
    /// `POST /api/v1/lessons/{id}/quiz/attempts`): no such quiz lesson the caller may open.
    quiz_not_found() = "assessment.quiz-not-found" {
        uz: "Test topilmadi.",
        ru: "Тест не найден.",
        en: "Quiz not found.",
    }

    /// Problem detail (409, `POST /api/v1/exams/{id}/attempts`): every attempt is used.
    no_attempts_left() = "assessment.no-attempts-left" {
        uz: "Bu imtihon uchun urinishlaringiz qolmadi.",
        ru: "У вас не осталось попыток для этого экзамена.",
        en: "You have no attempts left for this exam.",
    }
    /// Problem detail (409, `PUT /api/v1/attempts/{id}/answers/{question_id}`): the attempt no
    /// longer takes answers.
    attempt_closed() = "assessment.attempt-closed" {
        uz: "Urinish topshirilgan yoki uning vaqti tugagan.",
        ru: "Попытка уже отправлена, или её время истекло.",
        en: "The attempt is submitted or its time is over.",
    }
    /// Problem detail (409, `GET /api/v1/attempts/{id}/result`): the attempt has no result yet.
    attempt_not_submitted() = "assessment.attempt-not-submitted" {
        uz: "Urinish hali topshirilmagan.",
        ru: "Попытка ещё не отправлена.",
        en: "The attempt is not submitted yet.",
    }
    /// Field message (`PUT /api/v1/attempts/{id}/answers/{question_id}`, `optionId`): the option
    /// belongs to another question.
    option_not_in_question() = "assessment.option-not-in-question" {
        uz: "Bu variant imtihonning shu savoliga tegishli emas.",
        ru: "Этот вариант не относится к этому вопросу экзамена.",
        en: "This option does not belong to this question of the exam.",
    }

    /// Field message (`POST /api/v1/lessons/{id}/quiz/attempts`, `answers`): one question is
    /// answered twice. `number` is its number in the quiz, from 1.
    quiz_answered_twice(number) = "assessment.quiz-answered-twice" {
        uz: "{number}-savolga ikki marta javob berilgan.",
        ru: "На вопрос {number} дан ответ дважды.",
        en: "Question {number} is answered twice.",
    }
    /// Field message (`POST /api/v1/lessons/{id}/quiz/attempts`, `answers`): an answer names a
    /// question of another quiz.
    quiz_unknown_question() = "assessment.quiz-unknown-question" {
        uz: "Javoblardan biri bu testda yoʻq savolga berilgan.",
        ru: "Один из ответов дан на вопрос не из этого теста.",
        en: "One answer is for a question that is not in this quiz.",
    }
    /// Field message (`POST /api/v1/lessons/{id}/quiz/attempts`, `answers`): the answer to a
    /// question is an option of another question. `number` is the question's number, from 1.
    quiz_unknown_option(number) = "assessment.quiz-unknown-option" {
        uz: "{number}-savolga berilgan javob uning variantlaridan emas.",
        ru: "Ответ на вопрос {number} не входит в его варианты.",
        en: "The answer to question {number} is not one of its options.",
    }

    /// Field message (admin exam and quiz editing, a question's `options`): too few or too many
    /// options.
    options_count(min, max) = "assessment.options-count" {
        uz: "{min} tadan {max} tagacha variant boʻlishi kerak.",
        ru: "Нужно от {min} до {max, plural, one {# варианта} few {# вариантов} many {# вариантов} other {# варианта}}.",
        en: "Must have {min} to {max} options.",
    }
    /// Field message (admin exam and quiz editing, `options[i]`): the same option twice.
    option_duplicate() = "assessment.option-duplicate" {
        uz: "Bunday variant allaqachon bor.",
        ru: "Такой вариант уже есть.",
        en: "This option is already in the list.",
    }
    /// Field message (admin exam and quiz editing, `correctIndex`): not the index of an option.
    correct_index_range() = "assessment.correct-index-range" {
        uz: "Toʻgʻri variantning indeksi boʻlishi kerak.",
        ru: "Должно быть индексом правильного варианта.",
        en: "Must be the index of the right option.",
    }
    /// Field message (`PUT /api/v1/admin/exams/{id}/question-order`, `questionIds`): the list
    /// misses a question or names one twice or from elsewhere.
    question_order_mismatch() = "assessment.question-order-mismatch" {
        uz: "Imtihonning har bir savoli bir martadan koʻrsatilishi kerak.",
        ru: "Каждый вопрос экзамена должен быть указан ровно один раз.",
        en: "Must name every question of the exam exactly once.",
    }
    /// Problem detail (409, adding or deleting questions or options in admin exam editing): the
    /// exam is published.
    exam_published() = "assessment.exam-published" {
        uz: "Imtihon nashr qilingan. Savol yoki variant qoʻshish yoki oʻchirishdan oldin uni qoralama holatiga oʻtkazing.",
        ru: "Экзамен опубликован. Прежде чем добавлять или удалять вопросы и варианты, переведите его в черновик.",
        en: "The exam is published. Set it to draft before adding or deleting questions or options.",
    }
    /// Problem detail (422, publishing in `PATCH /api/v1/admin/exams/{id}`): the exam has no
    /// questions.
    exam_without_questions() = "assessment.exam-without-questions" {
        uz: "Savollarsiz imtihonni nashr qilib boʻlmaydi.",
        ru: "Экзамен без вопросов нельзя опубликовать.",
        en: "An exam without questions cannot be published.",
    }
    /// Problem detail (422, publishing in `PATCH /api/v1/admin/exams/{id}`): `count` questions
    /// have no right option.
    questions_without_key(count) = "assessment.questions-without-key" {
        uz: "{count} ta savolda toʻgʻri variant belgilanmagan.",
        ru: "Правильный вариант не отмечен у {count, plural, one {# вопроса} few {# вопросов} many {# вопросов} other {# вопроса}}.",
        en: "{count, plural, one {# question has} other {# questions have}} no right option.",
    }
    /// Problem detail (409, `POST /api/v1/admin/exams`): the course already has an exam.
    course_has_exam() = "assessment.course-has-exam" {
        uz: "Bu kursda imtihon allaqachon bor.",
        ru: "У этого курса уже есть экзамен.",
        en: "This course already has an exam.",
    }
    /// Problem detail (409, `POST /api/v1/admin/exams/{id}/questions`): the exam is full.
    exam_full(max) = "assessment.exam-full" {
        uz: "Imtihonda koʻpi bilan {max} ta savol boʻlishi mumkin.",
        ru: "В экзамене может быть не более {max, plural, one {# вопроса} few {# вопросов} many {# вопросов} other {# вопроса}}.",
        en: "An exam has at most {max, plural, one {# question} other {# questions}}.",
    }
}
