//! The learning module's texts (D-200): problems of enrolments, lessons, progress and activity.
//! A missing course or lesson uses the catalog's texts.

platform::texts! {
    /// Problem detail (404, the caller's course and lesson routes, e.g.
    /// `GET /api/v1/me/learning/courses/{slug}`; also the exam and quiz routes): the caller is
    /// not enrolled in the course.
    not_enrolled() = "learning.not-enrolled" {
        uz: "Siz bu kursga yozilmagansiz.",
        ru: "Вы не записаны на этот курс.",
        en: "You are not enrolled in this course.",
    }
    /// Problem detail (402, `POST /api/v1/enrollments`, the caller's course and lesson routes;
    /// also the exam routes): the caller's plan does not include the course. `plan` is the
    /// course's plan's name (`platform::texts::plan_name`).
    course_plan_required(plan) = "learning.course-plan-required" {
        uz: "Bu kurs uchun «{plan}» tarifi kerak.",
        ru: "Для этого курса нужен тариф «{plan}».",
        en: "This course needs the {plan} plan.",
    }
    /// Problem detail (404, `GET /api/v1/courses/{slug}/labs/{lab_slug}`): no such lab in the
    /// course.
    lab_not_found() = "learning.lab-not-found" {
        uz: "Lab topilmadi.",
        ru: "Лабораторная не найдена.",
        en: "Lab not found.",
    }

    /// Field message (`GET /api/v1/me/activity`, `from` and `to`): not a `YYYY-MM-DD` date.
    date_format() = "learning.date-format" {
        uz: "Sana YYYY-MM-DD koʻrinishida boʻlishi kerak (2026-12-25).",
        ru: "Дата должна быть в формате YYYY-MM-DD (2026-12-25).",
        en: "Must be a date as YYYY-MM-DD (2026-12-25).",
    }
    /// Field message (`GET /api/v1/me/activity`, `from`): the first day comes after the last.
    activity_reversed() = "learning.activity-reversed" {
        uz: "Oxirgi kundan keyin boʻlmasligi kerak.",
        ru: "Не может быть позже последнего дня.",
        en: "Must not be after the last day.",
    }
    /// Field message (`GET /api/v1/me/activity`, `from`): the range covers too many days.
    activity_too_long(days) = "learning.activity-too-long" {
        uz: "Oraliq koʻpi bilan {days} kunni qamrashi mumkin.",
        ru: "Период может охватывать не более {days, plural, one {# дня} few {# дней} many {# дней} other {# дня}}.",
        en: "The range may cover at most {days, plural, one {# day} other {# days}}.",
    }
}
