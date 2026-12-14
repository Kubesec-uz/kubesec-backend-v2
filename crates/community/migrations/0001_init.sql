-- Community module: forum threads, comments and events.

CREATE TABLE community.threads (
    id         uuid PRIMARY KEY,
    author_id  uuid NOT NULL,
    title      text NOT NULL CHECK (char_length(title) BETWEEN 5 AND 200),
    body       text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 10000),
    -- Without '#': the frontend adds it.
    tag        text NOT NULL CHECK (tag ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(tag) BETWEEN 2 AND 30),
    created_at timestamptz NOT NULL DEFAULT now(),
    hidden_at  timestamptz,
    hidden_by  uuid,
    CHECK ((hidden_at IS NULL) = (hidden_by IS NULL))
);

CREATE INDEX threads_visible_idx ON community.threads (id DESC) WHERE hidden_at IS NULL;
CREATE INDEX threads_tag_idx ON community.threads (tag, id DESC) WHERE hidden_at IS NULL;
CREATE INDEX threads_author_idx ON community.threads (author_id, created_at);

-- A comment on an article (`article`, key = slug), a docs page (`doc`, key = group/slug) or a
-- thread (`thread`, key = thread id). Thread comments are the thread's replies.
CREATE TABLE community.comments (
    id          uuid PRIMARY KEY,
    target_kind text NOT NULL CHECK (target_kind IN ('article', 'doc', 'thread')),
    target_key  text NOT NULL CHECK (char_length(target_key) BETWEEN 1 AND 200),
    author_id   uuid NOT NULL,
    text        text NOT NULL CHECK (char_length(text) BETWEEN 1 AND 5000),
    created_at  timestamptz NOT NULL DEFAULT now(),
    hidden_at   timestamptz,
    hidden_by   uuid,
    CHECK ((hidden_at IS NULL) = (hidden_by IS NULL))
);

CREATE INDEX comments_target_idx ON community.comments (target_kind, target_key, id)
    WHERE hidden_at IS NULL;
CREATE INDEX comments_author_idx ON community.comments (author_id, created_at);

CREATE TABLE community.events (
    id          uuid PRIMARY KEY,
    kind        text NOT NULL CHECK (kind IN ('meetup', 'ctf', 'workshop')),
    title       text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 2000),
    starts_at   timestamptz NOT NULL,
    place       text NOT NULL CHECK (char_length(place) BETWEEN 1 AND 200),
    created_at  timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX events_starts_idx ON community.events (starts_at, id);

CREATE TABLE community.outbox (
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
CREATE INDEX outbox_pending_idx ON community.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;
