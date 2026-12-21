-- The learners' lab catalogue (step 15, D-191, D-192): a catalogue lab starts from /play without a
-- lesson (purpose 'catalogue'), and the first pass of each lab per learner earns its KUBE points
-- once. `labs.awards` is that record; `lab.passed` (labs.outbox) carries it to gamification.

ALTER TABLE labs.sessions DROP CONSTRAINT sessions_purpose_check;
ALTER TABLE labs.sessions ADD CONSTRAINT sessions_purpose_check
    CHECK (purpose IN ('lesson', 'playground', 'test_run', 'catalogue'));

-- The catalogue's per-learner status of each lab (passed, started, new).
CREATE INDEX sessions_user_template_idx ON labs.sessions (user_id, template_id)
    WHERE purpose IN ('lesson', 'catalogue');

CREATE TABLE labs.awards (
    user_id     uuid NOT NULL,
    template_id text NOT NULL,
    -- The session whose pass earned it (sessions are not deleted; no foreign key, so that a
    -- future clean-up of old sessions cannot hand the points out again).
    session_id  uuid NOT NULL,
    points      int  NOT NULL CHECK (points > 0),
    awarded_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, template_id)
);
CREATE INDEX awards_user_time_idx ON labs.awards (user_id, awarded_at);
