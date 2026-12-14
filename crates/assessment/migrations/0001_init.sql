-- assessment: course exams, questions, options, attempts and answers.
-- course_id refers to catalog.courses by id only (no cross-schema foreign key).

CREATE TABLE assessment.exams (
    id                 uuid PRIMARY KEY,
    course_id          uuid NOT NULL UNIQUE,
    title              text NOT NULL,
    time_limit_seconds int NOT NULL CHECK (time_limit_seconds BETWEEN 60 AND 86400),
    pass_mark          int NOT NULL CHECK (pass_mark BETWEEN 1 AND 100),  -- percent
    attempts_allowed   int CHECK (attempts_allowed >= 1),                 -- NULL: unlimited
    status             text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'published')),
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE assessment.questions (
    id         uuid PRIMARY KEY,
    exam_id    uuid NOT NULL REFERENCES assessment.exams (id) ON DELETE CASCADE,
    position   int NOT NULL,
    text       text NOT NULL,
    hint       text,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (exam_id, position) DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE assessment.options (
    id          uuid PRIMARY KEY,
    question_id uuid NOT NULL REFERENCES assessment.questions (id) ON DELETE CASCADE,
    position    int NOT NULL,
    text        text NOT NULL,
    is_correct  boolean NOT NULL DEFAULT false,
    UNIQUE (question_id, position) DEFERRABLE INITIALLY DEFERRED
);
-- At most one correct option per question.
CREATE UNIQUE INDEX options_one_correct_idx ON assessment.options (question_id) WHERE is_correct;

CREATE TABLE assessment.attempts (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL,
    exam_id         uuid NOT NULL REFERENCES assessment.exams (id),
    started_at      timestamptz NOT NULL DEFAULT now(),
    deadline_at     timestamptz NOT NULL,
    submitted_at    timestamptz,
    correct         int,
    total           int,
    score_percent   int CHECK (score_percent BETWEEN 0 AND 100),
    passed          boolean,
    passed_event_id uuid,  -- outbox id of exam.passed (first pass only)
    CHECK ((submitted_at IS NULL) = (score_percent IS NULL))
);
CREATE INDEX attempts_user_exam_idx ON assessment.attempts (user_id, exam_id);
-- One open attempt per user and exam.
CREATE UNIQUE INDEX attempts_one_open_idx ON assessment.attempts (user_id, exam_id) WHERE submitted_at IS NULL;

CREATE TABLE assessment.attempt_answers (
    attempt_id  uuid NOT NULL REFERENCES assessment.attempts (id) ON DELETE CASCADE,
    question_id uuid NOT NULL REFERENCES assessment.questions (id) ON DELETE CASCADE,
    option_id   uuid NOT NULL REFERENCES assessment.options (id) ON DELETE CASCADE,
    answered_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (attempt_id, question_id)
);

CREATE TABLE assessment.outbox (
    id           uuid PRIMARY KEY,
    aggregate    text NOT NULL,
    type         text NOT NULL,
    version      int NOT NULL,
    payload      jsonb NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    available_at timestamptz NOT NULL DEFAULT now(),
    published_at timestamptz,
    failed_at    timestamptz,
    attempts     int NOT NULL DEFAULT 0,
    last_error   text
);
CREATE INDEX outbox_pending_idx ON assessment.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;

CREATE TABLE assessment.inbox (
    consumer     text NOT NULL,
    event_id     uuid NOT NULL,
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, event_id)
);
