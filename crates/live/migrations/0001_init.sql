-- Live module: the schedule of live lessons. The video itself is at the provider of each lesson.

CREATE TABLE live.lectures (
    id                  uuid PRIMARY KEY,
    title               text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    teacher_id          uuid NOT NULL,
    starts_at           timestamptz NOT NULL,
    duration_min        integer NOT NULL CHECK (duration_min BETWEEN 5 AND 600),
    state               text NOT NULL DEFAULT 'scheduled'
                        CHECK (state IN ('scheduled', 'live', 'ended', 'cancelled')),
    provider            text NOT NULL CHECK (provider IN ('youtube', 'bbb')),
    -- The provider's own id; set when the lesson is started for the first time.
    provider_session_id text,
    started_at          timestamptz,
    ended_at            timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    CHECK (state NOT IN ('live', 'ended')
           OR (provider_session_id IS NOT NULL AND started_at IS NOT NULL)),
    CHECK ((state = 'ended') = (ended_at IS NOT NULL)),
    UNIQUE (provider, provider_session_id)
);

CREATE INDEX lectures_starts_at_idx ON live.lectures (starts_at, id);
