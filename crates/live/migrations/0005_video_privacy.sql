-- Step 22, 1.5: what happens to a lesson's YouTube video (docs/decisions.md D-270 on).

-- What an administrator chose for every lesson; one row. No row: `private`.
CREATE TABLE live.settings (
    one         boolean PRIMARY KEY DEFAULT true CHECK (one),
    video_after text NOT NULL CHECK (video_after IN ('private', 'unlisted')),
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- The lesson's own choice; NULL: the setting above.
ALTER TABLE live.lectures
    ADD COLUMN video_after text CHECK (video_after IN ('private', 'unlisted'));

-- Lessons that are over keep their video as it is: until now it stayed watchable, and nothing
-- here changes it. Their teacher or an administrator hides it.
UPDATE live.lectures SET video_after = 'unlisted'
 WHERE provider = 'youtube' AND state IN ('ended', 'recording_ready');

-- The last change of a video at its provider, wanted or made: one row per session, worked off by
-- the worker. `target` is the privacy that the video should have; for `cancelled` and `leftover`
-- (a session that could not be finished) the video is deleted, and `target` holds if it cannot be.
-- No foreign key to live.lectures, as for live.stream_keys (D-104).
CREATE TABLE live.video_changes (
    provider            text NOT NULL,
    provider_session_id text NOT NULL,
    lecture_id          uuid NOT NULL,
    reason              text NOT NULL
                        CHECK (reason IN ('ended', 'cancelled', 'hidden', 'choice', 'leftover')),
    target              text NOT NULL CHECK (target IN ('private', 'unlisted')),
    state               text NOT NULL DEFAULT 'pending'
                        CHECK (state IN ('pending', 'done', 'failed')),
    -- Counts the wishes: an answer to an older one is not recorded.
    revision            integer NOT NULL DEFAULT 1,
    attempts            integer NOT NULL DEFAULT 0,
    next_attempt_at     timestamptz NOT NULL DEFAULT now(),
    problem             text CHECK (problem IN ('unavailable', 'refused', 'not_found')),
    -- The provider's words, for administrators. Never a key or a token.
    detail              text,
    -- As read back after the change.
    privacy             text CHECK (privacy IN ('public', 'unlisted', 'private')),
    removed             boolean NOT NULL DEFAULT false,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (provider, provider_session_id)
);
CREATE INDEX video_changes_due_idx ON live.video_changes (next_attempt_at) WHERE state = 'pending';
CREATE INDEX video_changes_lecture_idx ON live.video_changes (lecture_id);
