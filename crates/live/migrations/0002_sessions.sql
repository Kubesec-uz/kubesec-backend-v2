-- Step 12 PART B: class or course, access rule, settings, recording, reminders and attendance.
-- Owner: live sessions (W2).

ALTER TABLE live.lectures
    ADD COLUMN description        text CHECK (char_length(description) <= 2000),
    ADD COLUMN class_id           uuid,
    ADD COLUMN course_id          uuid,
    ADD COLUMN access             text NOT NULL DEFAULT 'signed_in'
                                  CHECK (access IN ('public', 'signed_in', 'class')),
    ADD COLUMN record             boolean NOT NULL DEFAULT true,
    ADD COLUMN chat               boolean NOT NULL DEFAULT true,
    ADD COLUMN moderate_questions boolean NOT NULL DEFAULT true,
    ADD COLUMN recording_url      text,
    ADD COLUMN recording_ready_at timestamptz,
    ADD COLUMN peak_viewers       integer NOT NULL DEFAULT 0 CHECK (peak_viewers >= 0),
    -- Socket-minutes on our page, for the admin statistics.
    ADD COLUMN watch_minutes      bigint NOT NULL DEFAULT 0 CHECK (watch_minutes >= 0),
    ADD CONSTRAINT lectures_class_access_check CHECK (access <> 'class' OR class_id IS NOT NULL);

-- New state `recording_ready` (after `ended`).
ALTER TABLE live.lectures DROP CONSTRAINT lectures_state_check;
ALTER TABLE live.lectures DROP CONSTRAINT lectures_check;
ALTER TABLE live.lectures DROP CONSTRAINT lectures_check1;
ALTER TABLE live.lectures
    ADD CONSTRAINT lectures_state_check
        CHECK (state IN ('scheduled', 'live', 'ended', 'recording_ready', 'cancelled')),
    ADD CONSTRAINT lectures_session_check
        CHECK (state NOT IN ('live', 'ended', 'recording_ready')
               OR (provider_session_id IS NOT NULL AND started_at IS NOT NULL)),
    ADD CONSTRAINT lectures_ended_check
        CHECK ((state IN ('ended', 'recording_ready')) = (ended_at IS NOT NULL)),
    ADD CONSTRAINT lectures_recording_check
        CHECK ((state = 'recording_ready') = (recording_url IS NOT NULL));

CREATE INDEX lectures_class_idx ON live.lectures (class_id, starts_at) WHERE class_id IS NOT NULL;
CREATE INDEX lectures_course_idx ON live.lectures (course_id, starts_at) WHERE course_id IS NOT NULL;

-- "Eslatma qo'yish": notify when the lesson goes on air.
CREATE TABLE live.reminders (
    lecture_id  uuid NOT NULL REFERENCES live.lectures (id) ON DELETE CASCADE,
    user_id     uuid NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    notified_at timestamptz,
    PRIMARY KEY (lecture_id, user_id)
);

-- Who joined while the lesson was on air (first join only).
CREATE TABLE live.attendance (
    lecture_id uuid NOT NULL REFERENCES live.lectures (id) ON DELETE CASCADE,
    user_id    uuid NOT NULL,
    joined_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (lecture_id, user_id)
);

CREATE TABLE live.outbox (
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
CREATE INDEX outbox_pending_idx ON live.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;
