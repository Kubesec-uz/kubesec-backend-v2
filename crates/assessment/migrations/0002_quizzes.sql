-- Server-graded lesson quizzes (docs/decisions.md D-48). Quizzes share questions and options with
-- exams. lesson_id refers to catalog.lessons by id only (no cross-schema foreign key).

CREATE TABLE assessment.quizzes (
    id         uuid PRIMARY KEY,
    lesson_id  uuid NOT NULL UNIQUE,
    pass_mark  int NOT NULL CHECK (pass_mark BETWEEN 1 AND 100),  -- percent
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

ALTER TABLE assessment.questions
    ALTER COLUMN exam_id DROP NOT NULL,
    ADD COLUMN quiz_id uuid REFERENCES assessment.quizzes (id) ON DELETE CASCADE,
    ADD CONSTRAINT questions_one_owner_check CHECK (num_nonnulls(exam_id, quiz_id) = 1),
    ADD CONSTRAINT questions_quiz_id_position_key
        UNIQUE (quiz_id, position) DEFERRABLE INITIALLY DEFERRED;

-- One row per submission; the answers are kept as sent ({questionId: optionId}).
CREATE TABLE assessment.quiz_attempts (
    id            uuid PRIMARY KEY,
    user_id       uuid NOT NULL,
    quiz_id       uuid NOT NULL REFERENCES assessment.quizzes (id) ON DELETE CASCADE,
    submitted_at  timestamptz NOT NULL DEFAULT now(),
    answers       jsonb NOT NULL,
    correct       int NOT NULL CHECK (correct >= 0),
    total         int NOT NULL CHECK (total >= correct),
    score_percent int NOT NULL CHECK (score_percent BETWEEN 0 AND 100),
    passed        boolean NOT NULL
);
CREATE INDEX quiz_attempts_user_quiz_idx
    ON assessment.quiz_attempts (user_id, quiz_id, submitted_at DESC);
