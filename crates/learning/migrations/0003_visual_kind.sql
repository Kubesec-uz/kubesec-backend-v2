-- Lesson kind `visual` (step 21, D-253): progress rows of visual lessons. The learner's own report
-- completes one, as for a text lesson.
ALTER TABLE learning.lesson_progress DROP CONSTRAINT IF EXISTS lesson_progress_lesson_kind_check;
ALTER TABLE learning.lesson_progress
    ADD CONSTRAINT lesson_progress_lesson_kind_check
        CHECK (lesson_kind IN ('video', 'text', 'lab', 'quiz', 'visual'));
