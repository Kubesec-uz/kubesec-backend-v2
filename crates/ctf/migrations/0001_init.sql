-- ctf (step 20, docs/step20-contract.md section 3): challenges with hashed flags, events, teams,
-- submissions, solves and the incidents the engine records. No plain flag is stored here: static
-- flags are keyed hashes, dynamic flags are derived on demand (their hashes are kept for leak
-- detection), and a regex pattern is sealed (D-230).

CREATE TABLE ctf.challenges (
    id                  uuid PRIMARY KEY,
    slug                text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(slug) <= 80),
    kind                text NOT NULL CHECK (kind IN ('static', 'instance')),
    category            text NOT NULL CHECK (category IN
                            ('web', 'crypto', 'forensics', 'pwn', 'reverse', 'osint', 'k8s', 'linux', 'misc')),
    difficulty          text NOT NULL CHECK (difficulty IN ('easy', 'medium', 'hard', 'insane')),
    status              text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'published', 'archived')),
    author              text NOT NULL DEFAULT '',
    tags                text[] NOT NULL DEFAULT '{}',
    -- Uzbek (the source language); ru and en are in ctf.challenge_translations.
    title               text NOT NULL,
    description         jsonb NOT NULL DEFAULT '[]',
    scoring             text NOT NULL CHECK (scoring IN ('static', 'dynamic')),
    points              int NOT NULL CHECK (points > 0),
    min_points          int NOT NULL CHECK (min_points > 0 AND min_points <= points),
    decay               int NOT NULL CHECK (decay > 0),
    flag_kind           text NOT NULL CHECK (flag_kind IN ('static', 'regex', 'dynamic')),
    -- static: hex of hmac-sha256(key, "static" | id | normalised flag).
    flag_hash           text,
    -- regex: the pattern, sealed (context ctf-flag-regex:<id>).
    flag_regex_sealed   bytea,
    flag_case_sensitive boolean NOT NULL DEFAULT true,
    flag_trim           boolean NOT NULL DEFAULT true,
    -- Lab template of an instance challenge (the labs module's id; no cross-schema key).
    template_id         text,
    created_by          uuid NOT NULL,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    CHECK (kind <> 'instance' OR template_id IS NOT NULL),
    CHECK (flag_kind <> 'dynamic' OR kind = 'instance')
);

CREATE TABLE ctf.challenge_translations (
    challenge_id uuid NOT NULL REFERENCES ctf.challenges (id) ON DELETE CASCADE,
    locale       text NOT NULL CHECK (locale IN ('ru', 'en')),
    title        text NOT NULL,
    description  jsonb NOT NULL DEFAULT '[]',
    updated_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (challenge_id, locale)
);

CREATE TABLE ctf.hints (
    id                   uuid PRIMARY KEY,
    challenge_id         uuid NOT NULL REFERENCES ctf.challenges (id) ON DELETE CASCADE,
    position             int NOT NULL,
    cost                 int NOT NULL CHECK (cost >= 0),
    -- Minutes after the event's start before the hint can be unlocked.
    unlock_after_minutes int CHECK (unlock_after_minutes >= 0),
    body                 text NOT NULL,
    body_ru              text,
    body_en              text
);
CREATE INDEX hints_challenge_idx ON ctf.hints (challenge_id, position);

CREATE TABLE ctf.attachments (
    id           uuid PRIMARY KEY,
    challenge_id uuid NOT NULL REFERENCES ctf.challenges (id) ON DELETE CASCADE,
    name         text NOT NULL,
    content_type text NOT NULL,
    size_bytes   bigint NOT NULL CHECK (size_bytes >= 0),
    object_key   text NOT NULL UNIQUE,
    sha256       text NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (challenge_id, name)
);

CREATE TABLE ctf.events (
    id               uuid PRIMARY KEY,
    slug             text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(slug) <= 80
                         AND slug <> 'competitions'),
    title            text NOT NULL,
    title_ru         text,
    title_en         text,
    description      jsonb,
    starts_at        timestamptz NOT NULL,
    ends_at          timestamptz NOT NULL,
    freeze_at        timestamptz,
    access           text NOT NULL CHECK (access IN ('everyone', 'class', 'invite')),
    -- The classroom module's class (no cross-schema key).
    class_id         uuid,
    -- hex of hmac-sha256(key, "invite" | id | code); the code itself is shown once.
    invite_code_hash text,
    mode             text NOT NULL CHECK (mode IN ('solo', 'teams')),
    max_team_size    int CHECK (max_team_size BETWEEN 2 AND 20),
    published_at     timestamptz,
    writeups_open    boolean NOT NULL DEFAULT false,
    -- After the end learners keep the frozen board until an administrator reveals the final one.
    scoreboard_revealed boolean NOT NULL DEFAULT false,
    created_by       uuid NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    CHECK (ends_at > starts_at),
    CHECK (freeze_at IS NULL OR (freeze_at > starts_at AND freeze_at < ends_at)),
    CHECK (access <> 'class' OR class_id IS NOT NULL),
    CHECK ((mode = 'teams') = (max_team_size IS NOT NULL))
);

CREATE TABLE ctf.event_challenges (
    event_id     uuid NOT NULL REFERENCES ctf.events (id) ON DELETE CASCADE,
    challenge_id uuid NOT NULL REFERENCES ctf.challenges (id),
    position     int NOT NULL,
    hidden       boolean NOT NULL DEFAULT false,
    PRIMARY KEY (event_id, challenge_id)
);

-- Extra hints added while an event runs; they belong to that event only.
CREATE TABLE ctf.event_hints (
    id                   uuid PRIMARY KEY,
    event_id             uuid NOT NULL,
    challenge_id         uuid NOT NULL,
    cost                 int NOT NULL CHECK (cost >= 0),
    -- Minutes after the hint was added before it can be unlocked.
    unlock_after_minutes int CHECK (unlock_after_minutes >= 0),
    body                 text NOT NULL,
    body_ru              text,
    body_en              text,
    created_at           timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (event_id, challenge_id) REFERENCES ctf.event_challenges (event_id, challenge_id) ON DELETE CASCADE
);
CREATE INDEX event_hints_idx ON ctf.event_hints (event_id, challenge_id, created_at);

CREATE TABLE ctf.teams (
    id              uuid PRIMARY KEY,
    event_id        uuid NOT NULL REFERENCES ctf.events (id) ON DELETE CASCADE,
    name            text NOT NULL,
    join_code       text NOT NULL,
    captain_id      uuid NOT NULL,
    disqualified_at timestamptz,
    disqualified_reason text,
    created_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (event_id, join_code)
);
-- A team name is taken whatever its case.
CREATE UNIQUE INDEX teams_name_idx ON ctf.teams (event_id, lower(name));

CREATE TABLE ctf.participants (
    event_id            uuid NOT NULL REFERENCES ctf.events (id) ON DELETE CASCADE,
    user_id             uuid NOT NULL,
    team_id             uuid REFERENCES ctf.teams (id),
    joined_at           timestamptz NOT NULL DEFAULT now(),
    disqualified_at     timestamptz,
    disqualified_reason text,
    PRIMARY KEY (event_id, user_id)
);
CREATE INDEX participants_team_idx ON ctf.participants (team_id) WHERE team_id IS NOT NULL;

-- Hashes of the dynamic flags that were issued, to recognise one learner's flag in another
-- learner's submission.
CREATE TABLE ctf.dynamic_flags (
    challenge_id uuid NOT NULL REFERENCES ctf.challenges (id) ON DELETE CASCADE,
    user_id      uuid NOT NULL,
    flag_hash    text NOT NULL,
    issued_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (challenge_id, user_id)
);
CREATE INDEX dynamic_flags_hash_idx ON ctf.dynamic_flags (challenge_id, flag_hash);

-- Lab sessions started for instance challenges (the labs module owns the session).
CREATE TABLE ctf.instances (
    session_id   uuid PRIMARY KEY,
    event_id     uuid NOT NULL REFERENCES ctf.events (id) ON DELETE CASCADE,
    challenge_id uuid NOT NULL,
    user_id      uuid NOT NULL,
    started_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX instances_user_idx ON ctf.instances (event_id, challenge_id, user_id, started_at);

-- Every evaluated try. The typed value is never stored: only its keyed hash and its length.
CREATE TABLE ctf.submissions (
    id             uuid PRIMARY KEY,
    event_id       uuid NOT NULL REFERENCES ctf.events (id) ON DELETE CASCADE,
    challenge_id   uuid NOT NULL,
    user_id        uuid NOT NULL,
    team_id        uuid,
    correct        boolean NOT NULL,
    submitted_hash text NOT NULL,
    submitted_len  int NOT NULL,
    created_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX submissions_event_idx ON ctf.submissions (event_id, id);
CREATE INDEX submissions_challenge_idx ON ctf.submissions (event_id, challenge_id, correct);

-- scorer_id is the team's id in a team event, else the user's.
CREATE TABLE ctf.solves (
    event_id        uuid NOT NULL REFERENCES ctf.events (id) ON DELETE CASCADE,
    challenge_id    uuid NOT NULL,
    scorer_id       uuid NOT NULL,
    user_id         uuid NOT NULL,
    solved_at       timestamptz NOT NULL DEFAULT now(),
    first_blood     boolean NOT NULL DEFAULT false,
    points_at_solve int NOT NULL CHECK (points_at_solve > 0),
    PRIMARY KEY (event_id, challenge_id, scorer_id)
);
CREATE UNIQUE INDEX solves_first_blood_idx ON ctf.solves (event_id, challenge_id) WHERE first_blood;

CREATE TABLE ctf.hint_unlocks (
    event_id    uuid NOT NULL REFERENCES ctf.events (id) ON DELETE CASCADE,
    hint_id     uuid NOT NULL,
    scorer_id   uuid NOT NULL,
    user_id     uuid NOT NULL,
    cost        int NOT NULL CHECK (cost >= 0),
    unlocked_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (event_id, hint_id, scorer_id)
);

CREATE TABLE ctf.incidents (
    id            uuid PRIMARY KEY,
    event_id      uuid NOT NULL REFERENCES ctf.events (id) ON DELETE CASCADE,
    kind          text NOT NULL CHECK (kind IN ('shared_flag', 'wrong_burst')),
    user_id       uuid NOT NULL,
    other_user_id uuid,
    challenge_id  uuid,
    details       jsonb NOT NULL DEFAULT '{}',
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX incidents_event_idx ON ctf.incidents (event_id, created_at);

CREATE TABLE ctf.outbox (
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
CREATE INDEX outbox_pending_idx ON ctf.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;
