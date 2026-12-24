//! The classroom module's texts (D-200).

platform::texts! {
    /// Problem detail (409, changing an archived class, or `POST /api/v1/classes/join` with its
    /// code).
    class_archived() = "classroom.class-archived" {
        uz: "Bu sinf arxivlangan.",
        ru: "Этот класс в архиве.",
        en: "This class is archived.",
    }
    /// Problem detail (404, `/api/v1/classes/{id}/…`): no such class, or not the caller's.
    class_not_found() = "classroom.class-not-found" {
        uz: "Sinf topilmadi.",
        ru: "Класс не найден.",
        en: "Class not found.",
    }
    /// Problem detail (404, `POST /api/v1/classes/join`, `GET /api/v1/classes/join/{code}`): no
    /// class has the code.
    class_code_not_found() = "classroom.class-code-not-found" {
        uz: "Bunday kodli sinf topilmadi.",
        ru: "Класс с таким кодом не найден.",
        en: "No class has this code.",
    }
    /// Problem detail (404, `/api/v1/classes/{id}/members/{user_id}`): not a member of the class.
    member_not_found() = "classroom.member-not-found" {
        uz: "Sinf aʼzosi topilmadi.",
        ru: "Участник класса не найден.",
        en: "Class member not found.",
    }
    /// Problem detail (409, `PUT /api/v1/classes/{id}/members/{user_id}/role`): the member is the
    /// owner.
    owner_role_fixed() = "classroom.owner-role-fixed" {
        uz: "Sinf egasining rolini oʻzgartirib boʻlmaydi.",
        ru: "Роль владельца класса изменить нельзя.",
        en: "The class owner's role cannot change.",
    }
    /// Problem detail (409, `DELETE /api/v1/classes/{id}/members/{user_id}`): the member is the
    /// owner.
    owner_cannot_be_removed() = "classroom.owner-cannot-be-removed" {
        uz: "Sinf egasini sinfdan chiqarib boʻlmaydi.",
        ru: "Владельца класса нельзя удалить из класса.",
        en: "The class owner cannot be removed from the class.",
    }
    /// Problem detail (409, `POST /api/v1/classes/{id}/leave`): the caller owns the class.
    owner_cannot_leave() = "classroom.owner-cannot-leave" {
        uz: "Sinf egasi sinfni tark eta olmaydi.",
        ru: "Владелец класса не может покинуть класс.",
        en: "The class owner cannot leave the class.",
    }
    /// Field message (`dueAt` of an assignment, `POST`/`PATCH /api/v1/classes/{id}/assignments`):
    /// the deadline is not in the future.
    deadline_in_past() = "classroom.deadline-in-past" {
        uz: "Muddat kelajakdagi vaqt boʻlishi kerak.",
        ru: "Срок должен быть в будущем.",
        en: "The deadline must be in the future.",
    }
    /// Field message (`POST /api/v1/classes/{id}/assignments`, `targetId`): no published course
    /// has the id.
    no_published_course() = "classroom.no-published-course" {
        uz: "Bu id bilan nashr qilingan kurs yoʻq.",
        ru: "Опубликованного курса с таким id нет.",
        en: "There is no published course with this id.",
    }
    /// Field message (`POST /api/v1/classes/{id}/assignments`, `targetId`): no lesson of a
    /// published course has the id.
    no_published_lesson() = "classroom.no-published-lesson" {
        uz: "Bu id bilan nashr qilingan dars yoʻq.",
        ru: "Опубликованного урока с таким id нет.",
        en: "There is no published lesson with this id.",
    }
    /// Field message (`POST /api/v1/classes/{id}/assignments`, `targetId` of kind `quiz`): no
    /// quiz lesson of a published course has the id.
    no_published_quiz() = "classroom.no-published-quiz" {
        uz: "Bu id bilan nashr qilingan test darsi yoʻq.",
        ru: "Опубликованного урока-теста с таким id нет.",
        en: "There is no published quiz lesson with this id.",
    }
    /// Field message (`POST /api/v1/classes/{id}/assignments`, `targetId` of kind `lab`): no
    /// published lab has the id.
    no_published_lab() = "classroom.no-published-lab" {
        uz: "Bu id bilan nashr qilingan laboratoriya yoʻq.",
        ru: "Опубликованной лабораторной с таким id нет.",
        en: "There is no published lab with this id.",
    }
    /// Problem detail (404, `GET /api/v1/classes/{id}/students/{user_id}/progress`): the user is
    /// not a student of the class.
    student_not_found() = "classroom.student-not-found" {
        uz: "Sinfda bunday talaba yoʻq.",
        ru: "В классе нет такого ученика.",
        en: "The class has no such student.",
    }
    /// Problem detail (409, `POST /api/v1/classes/{id}/assignments`): the course or lesson is
    /// assigned to the class already.
    already_assigned() = "classroom.already-assigned" {
        uz: "Bu sinfga allaqachon topshiriq qilib berilgan.",
        ru: "Это уже задано классу.",
        en: "This is already assigned to the class.",
    }
    /// Problem detail (404, `/api/v1/classes/{id}/assignments/{assignment_id}`).
    assignment_not_found() = "classroom.assignment-not-found" {
        uz: "Topshiriq topilmadi.",
        ru: "Задание не найдено.",
        en: "Assignment not found.",
    }
    /// Problem detail (404, `PATCH` and `DELETE
    /// /api/v1/classes/{id}/announcements/{announcement_id}`).
    announcement_not_found() = "classroom.announcement-not-found" {
        uz: "Eʼlon topilmadi.",
        ru: "Объявление не найдено.",
        en: "Announcement not found.",
    }
    /// Gradebook CSV (`GET /api/v1/classes/{id}/gradebook.csv`), first column: the student's name.
    csv_name() = "classroom.csv-name" {
        uz: "Ism",
        ru: "Имя",
        en: "Name",
    }
    /// Gradebook CSV, second column: how much of the class's work the student has done.
    csv_progress() = "classroom.csv-progress" {
        uz: "Progress (%)",
        ru: "Прогресс (%)",
        en: "Progress (%)",
    }
    /// Gradebook CSV, an assignment's cell: done in time.
    csv_done() = "classroom.csv-done" {
        uz: "Bajarildi",
        ru: "Выполнено",
        en: "Done",
    }
    /// Gradebook CSV, an assignment's cell: done after the due date.
    csv_late() = "classroom.csv-late" {
        uz: "Kechikdi",
        ru: "С опозданием",
        en: "Late",
    }
    /// Gradebook CSV, an assignment's cell: not done, the due date not passed (or none).
    csv_pending() = "classroom.csv-pending" {
        uz: "Kutilmoqda",
        ru: "Ожидается",
        en: "Pending",
    }
    /// Gradebook CSV, an assignment's cell: not done and the due date has passed.
    csv_overdue() = "classroom.csv-overdue" {
        uz: "Muddat oʻtdi",
        ru: "Просрочено",
        en: "Overdue",
    }
}
