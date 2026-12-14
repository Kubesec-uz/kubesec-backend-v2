-- learning: enrolments, lesson progress, bookmarks, daily activity.
-- course_id / lesson_id refer to catalog rows by id only (no cross-schema foreign keys).

CREATE TABLE learning.enrollments (
    user_id          uuid NOT NULL,
    course_id        uuid NOT NULL,
    started_at       timestamptz NOT NULL DEFAULT now(),
    completed_at     timestamptz,
    last_activity_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, course_id)
);
CREATE INDEX enrollments_course_idx ON learning.enrollments (course_id);

CREATE TABLE learning.lesson_progress (
    user_id          uuid NOT NULL,
    lesson_id        uuid NOT NULL,
    course_id        uuid NOT NULL,
    lesson_kind      text NOT NULL CHECK (lesson_kind IN ('video', 'text', 'lab', 'quiz')),
    status           text NOT NULL CHECK (status IN ('started', 'completed')),
    seconds_watched  int NOT NULL DEFAULT 0 CHECK (seconds_watched >= 0),
    position_seconds int NOT NULL DEFAULT 0 CHECK (position_seconds >= 0),
    started_at       timestamptz NOT NULL DEFAULT now(),
    completed_at     timestamptz,
    updated_at       timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, lesson_id),
    CHECK ((status = 'completed') = (completed_at IS NOT NULL))
);
CREATE INDEX lesson_progress_course_idx ON learning.lesson_progress (user_id, course_id);

CREATE TABLE learning.bookmarks (
    user_id    uuid NOT NULL,
    course_id  uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, course_id)
);

-- Learning actions per user and UTC day (heatmaps).
CREATE TABLE learning.activity (
    user_id uuid NOT NULL,
    day     date NOT NULL,
    count   int NOT NULL DEFAULT 0 CHECK (count >= 0),
    PRIMARY KEY (user_id, day)
);

CREATE TABLE learning.outbox (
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
CREATE INDEX outbox_pending_idx ON learning.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;

CREATE TABLE learning.inbox (
    consumer     text NOT NULL,
    event_id     uuid NOT NULL,
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, event_id)
);
