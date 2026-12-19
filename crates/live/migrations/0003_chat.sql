-- Step 12 PART B: chat, questions and moderation of a lesson. Kept after the lesson ends.
-- Owner: live sessions (W2).

CREATE TABLE live.chat_messages (
    id          uuid PRIMARY KEY,
    lecture_id  uuid NOT NULL REFERENCES live.lectures (id) ON DELETE CASCADE,
    author_id   uuid NOT NULL,
    author_name text NOT NULL,
    author_role text NOT NULL CHECK (author_role IN ('teacher', 'moderator', 'viewer')),
    body        text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 500),
    sent_at     timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    deleted_by  uuid,
    CHECK ((deleted_at IS NULL) = (deleted_by IS NULL))
);
CREATE INDEX chat_messages_lecture_idx ON live.chat_messages (lecture_id, id DESC);

ALTER TABLE live.lectures
    ADD COLUMN pinned_message_id uuid REFERENCES live.chat_messages (id) ON DELETE SET NULL;

CREATE TABLE live.questions (
    id          uuid PRIMARY KEY,
    lecture_id  uuid NOT NULL REFERENCES live.lectures (id) ON DELETE CASCADE,
    author_id   uuid NOT NULL,
    author_name text NOT NULL,
    author_role text NOT NULL CHECK (author_role IN ('teacher', 'moderator', 'viewer')),
    body        text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 300),
    status      text NOT NULL CHECK (status IN ('pending', 'approved', 'answered', 'hidden')),
    votes       integer NOT NULL DEFAULT 0 CHECK (votes >= 0),
    asked_at    timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX questions_lecture_idx ON live.questions (lecture_id, votes DESC, id);

CREATE TABLE live.question_votes (
    question_id uuid NOT NULL REFERENCES live.questions (id) ON DELETE CASCADE,
    user_id     uuid NOT NULL,
    PRIMARY KEY (question_id, user_id)
);

-- A mute in one lesson; `until` NULL means for the rest of the lesson.
CREATE TABLE live.mutes (
    lecture_id uuid NOT NULL REFERENCES live.lectures (id) ON DELETE CASCADE,
    user_id    uuid NOT NULL,
    until      timestamptz,
    muted_by   uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (lecture_id, user_id)
);

-- Moderation audit: deletions, pins, mutes and question decisions. Never updated or deleted.
CREATE TABLE live.moderation_log (
    id         uuid PRIMARY KEY,
    lecture_id uuid NOT NULL REFERENCES live.lectures (id) ON DELETE CASCADE,
    actor_id   uuid NOT NULL,
    action     text NOT NULL CHECK (action IN (
        'message_deleted', 'message_pinned', 'message_unpinned',
        'user_muted', 'user_unmuted', 'question_status')),
    target     text NOT NULL,
    details    jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX moderation_log_lecture_idx ON live.moderation_log (lecture_id, id DESC);
