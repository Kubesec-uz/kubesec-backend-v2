-- Lab sessions, their seeds and check runs, daily usage, and the module's outbox (step 13
-- contract, D-121, D-122). States and transitions: labs::session::SessionState.

CREATE TABLE labs.sessions (
    id                uuid PRIMARY KEY,
    user_id           uuid NOT NULL,
    template_id       text NOT NULL,
    template_version  int  NOT NULL,
    purpose           text NOT NULL CHECK (purpose IN ('lesson', 'playground', 'test_run')),
    lesson_id         uuid,
    course_id         uuid,
    kind              text NOT NULL CHECK (kind IN ('k8s', 'linux')),
    state             text NOT NULL CHECK (state IN ('queued', 'provisioning', 'ready', 'checking',
                                                     'passed', 'failed', 'expired', 'stopped', 'error')),
    -- The driver's handle (labs::driver::EnvironmentHandle); never sent to browsers.
    environment       jsonb,
    pool              text,
    simulated         boolean NOT NULL DEFAULT false,
    -- Provisioning steps (labs::session::ProvisioningStep[]), while and after provisioning.
    provisioning      jsonb NOT NULL DEFAULT '[]',
    queued_at         timestamptz NOT NULL DEFAULT now(),
    provisioning_at   timestamptz,
    ready_at          timestamptz,
    expires_at        timestamptz,
    extends_used      int NOT NULL DEFAULT 0 CHECK (extends_used >= 0),
    ended_at          timestamptz,
    end_reason        text CHECK (end_reason IN ('expired', 'stopped', 'admin', 'paused', 'error')),
    error_code        text CHECK (char_length(error_code) <= 40),
    points            int NOT NULL DEFAULT 0 CHECK (points >= 0),
    passed_at         timestamptz,
    FOREIGN KEY (template_id, template_version) REFERENCES labs.templates (id, version),
    CHECK ((purpose = 'lesson') = (lesson_id IS NOT NULL)),
    CHECK ((state IN ('expired', 'stopped', 'error')) = (ended_at IS NOT NULL))
);
-- Live sessions per user. The limit (labs.settings.max_active_per_user, default 1) is checked in
-- the start transaction under pg_advisory_xact_lock on the user, not by a unique index, because
-- administrators may change it (D-121).
CREATE INDEX sessions_live_per_user_idx ON labs.sessions (user_id)
    WHERE state IN ('queued', 'provisioning', 'ready', 'checking', 'passed', 'failed');
CREATE INDEX sessions_user_idx ON labs.sessions (user_id, queued_at DESC);
CREATE INDEX sessions_queue_idx ON labs.sessions (queued_at) WHERE state = 'queued';
CREATE INDEX sessions_expiry_idx ON labs.sessions (expires_at)
    WHERE state IN ('ready', 'checking', 'passed', 'failed');
CREATE INDEX sessions_lesson_idx ON labs.sessions (lesson_id, user_id) WHERE lesson_id IS NOT NULL;

-- Seeded values (`seed:` of the template), drawn at provisioning. Read by the orchestrator and the
-- checker only; no route returns them.
CREATE TABLE labs.session_seeds (
    session_id uuid PRIMARY KEY REFERENCES labs.sessions (id) ON DELETE CASCADE,
    seed       jsonb NOT NULL
);

-- Check runs (labs::check::CheckRun). `answers` are the learner's values for `answer` checks.
CREATE TABLE labs.check_runs (
    id           uuid PRIMARY KEY,
    session_id   uuid NOT NULL REFERENCES labs.sessions (id) ON DELETE CASCADE,
    state        text NOT NULL CHECK (state IN ('queued', 'running', 'done', 'error')),
    answers      jsonb NOT NULL DEFAULT '{}',
    results      jsonb NOT NULL DEFAULT '[]',
    points       int NOT NULL DEFAULT 0 CHECK (points >= 0),
    max_points   int NOT NULL CHECK (max_points >= 0),
    passed       boolean NOT NULL DEFAULT false,
    requested_at timestamptz NOT NULL DEFAULT now(),
    started_at   timestamptz,
    finished_at  timestamptz,
    error_code   text CHECK (char_length(error_code) <= 40)
);
CREATE INDEX check_runs_session_idx ON labs.check_runs (session_id, requested_at DESC);
-- One run at a time per session.
CREATE UNIQUE INDEX check_runs_one_open_idx ON labs.check_runs (session_id)
    WHERE state IN ('queued', 'running');

-- Lab time per user and UTC day, from ready to end, for the daily limit.
CREATE TABLE labs.usage (
    user_id uuid NOT NULL,
    day     date NOT NULL,
    seconds int  NOT NULL DEFAULT 0 CHECK (seconds >= 0),
    PRIMARY KEY (user_id, day)
);

CREATE TABLE labs.outbox (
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
CREATE INDEX outbox_pending_idx ON labs.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;

CREATE TABLE labs.inbox (
    consumer     text NOT NULL,
    event_id     uuid NOT NULL,
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, event_id)
);
