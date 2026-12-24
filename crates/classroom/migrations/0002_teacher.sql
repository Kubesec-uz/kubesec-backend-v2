-- Step 21: a lab or a quiz as an assignment, and the history of edited and deleted
-- announcements.

-- A target is now a course, a lesson, a quiz lesson or a lab template. A lab template's id is a
-- text (`labs.templates.id`), so `target_id` becomes text; the ids of courses and lessons are
-- kept as they were, written as text. A lab belongs to no course.
ALTER TABLE classroom.assignments
    DROP CONSTRAINT assignments_target_kind_check,
    DROP CONSTRAINT assignments_check,
    ALTER COLUMN target_id TYPE text USING target_id::text,
    ALTER COLUMN course_id DROP NOT NULL,
    ADD CONSTRAINT assignments_target_kind_check
        CHECK (target_kind IN ('course', 'lesson', 'quiz', 'lab')),
    ADD CONSTRAINT assignments_target_id_check CHECK (char_length(target_id) BETWEEN 1 AND 100),
    ADD CONSTRAINT assignments_course_check CHECK ((target_kind = 'lab') = (course_id IS NULL)),
    ADD CONSTRAINT assignments_course_target_check
        CHECK (target_kind <> 'course' OR target_id = course_id::text);

ALTER TABLE classroom.announcements ADD COLUMN edited_at timestamptz;

-- What an announcement said before its author changed or deleted it. Rows are never updated or
-- deleted (they go with their class).
CREATE TABLE classroom.announcement_audit (
    id              uuid PRIMARY KEY,
    class_id        uuid NOT NULL REFERENCES classroom.classes (id) ON DELETE CASCADE,
    announcement_id uuid NOT NULL,
    actor_id        uuid NOT NULL,
    action          text NOT NULL CHECK (action IN ('edited', 'deleted')),
    old_body        text NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX announcement_audit_class_idx ON classroom.announcement_audit (class_id, id DESC);
