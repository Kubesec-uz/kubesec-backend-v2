-- Only verified completions count (docs/decisions.md D-47). Video and text lessons are verified by
-- the learner's own report; quizzes by server grading; labs by the lab checker (later); an admin
-- can verify a single lesson.

ALTER TABLE learning.lesson_progress
    ADD COLUMN verified_at timestamptz,
    ADD COLUMN verified_by text CHECK (verified_by IN ('client', 'quiz', 'lab', 'override'));

UPDATE learning.lesson_progress SET verified_at = completed_at, verified_by = 'client'
WHERE status = 'completed' AND lesson_kind IN ('video', 'text');

-- Courses finished with the help of an unverified lab or quiz are open again.
UPDATE learning.enrollments e SET completed_at = NULL
WHERE e.completed_at IS NOT NULL AND EXISTS (
    SELECT 1 FROM learning.lesson_progress p
    WHERE p.user_id = e.user_id AND p.course_id = e.course_id
      AND p.status = 'completed' AND p.verified_at IS NULL
);

ALTER TABLE learning.lesson_progress
    ADD CONSTRAINT lesson_progress_verified_check
        CHECK (verified_at IS NULL OR status = 'completed'),
    ADD CONSTRAINT lesson_progress_verifier_check
        CHECK ((verified_at IS NULL) = (verified_by IS NULL));
