-- Classes, their members, join codes, assignments and announcements (step 12, PART A).
-- Join codes are stored in upper case; a code is compared after upper-casing the input.

CREATE TABLE classroom.classes (
    id              uuid PRIMARY KEY,
    name            text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    description     text CHECK (char_length(description) <= 2000),
    subject         text CHECK (char_length(subject) <= 80),
    group_label     text CHECK (char_length(group_label) <= 40),
    owner_id        uuid NOT NULL,
    join_code       text UNIQUE CHECK (join_code ~ '^[A-Z0-9]{6,12}$'),
    code_expires_at timestamptz,
    archived_at     timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX classes_owner_idx ON classroom.classes (owner_id);

CREATE TABLE classroom.members (
    class_id  uuid NOT NULL REFERENCES classroom.classes (id) ON DELETE CASCADE,
    user_id   uuid NOT NULL,
    role      text NOT NULL CHECK (role IN ('teacher', 'student')),
    joined_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (class_id, user_id)
);
CREATE INDEX members_user_idx ON classroom.members (user_id);

-- Audit of membership and role changes. Rows are never updated or deleted.
CREATE TABLE classroom.member_audit (
    id         uuid PRIMARY KEY,
    class_id   uuid NOT NULL REFERENCES classroom.classes (id) ON DELETE CASCADE,
    actor_id   uuid NOT NULL,
    user_id    uuid NOT NULL,
    action     text NOT NULL CHECK (action IN ('created', 'joined', 'left', 'removed', 'role_changed')),
    old_role   text CHECK (old_role IN ('teacher', 'student')),
    new_role   text CHECK (new_role IN ('teacher', 'student')),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX member_audit_class_idx ON classroom.member_audit (class_id, id DESC);

-- A course or one lesson of a course, assigned to a class.
CREATE TABLE classroom.assignments (
    id                   uuid PRIMARY KEY,
    class_id             uuid NOT NULL REFERENCES classroom.classes (id) ON DELETE CASCADE,
    target_kind          text NOT NULL CHECK (target_kind IN ('course', 'lesson')),
    target_id            uuid NOT NULL,
    course_id            uuid NOT NULL,
    due_at               timestamptz,
    allow_late           boolean NOT NULL DEFAULT true,
    created_by           uuid NOT NULL,
    created_at           timestamptz NOT NULL DEFAULT now(),
    -- When the "deadline in 24 hours" notification went out (once per assignment).
    deadline_notified_at timestamptz,
    CHECK (target_kind <> 'course' OR target_id = course_id),
    UNIQUE (class_id, target_kind, target_id)
);
CREATE INDEX assignments_due_idx ON classroom.assignments (due_at)
    WHERE due_at IS NOT NULL AND deadline_notified_at IS NULL;

CREATE TABLE classroom.announcements (
    id         uuid PRIMARY KEY,
    class_id   uuid NOT NULL REFERENCES classroom.classes (id) ON DELETE CASCADE,
    author_id  uuid NOT NULL,
    body       text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 4000),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX announcements_class_idx ON classroom.announcements (class_id, id DESC);

CREATE TABLE classroom.outbox (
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
CREATE INDEX outbox_pending_idx ON classroom.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;

CREATE TABLE classroom.inbox (
    consumer     text NOT NULL,
    event_id     uuid NOT NULL,
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, event_id)
);
