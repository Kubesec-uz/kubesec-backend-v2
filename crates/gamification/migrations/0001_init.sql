-- gamification: KUBE points ledger, achievements, learning days (streaks).
-- The leaderboard lives in Redis sorted sets and is rebuilt from the ledger.

CREATE TABLE gamification.points_ledger (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL,
    amount          int NOT NULL CHECK (amount > 0),
    reason          text NOT NULL,
    source_event_id uuid NOT NULL UNIQUE,
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX points_ledger_user_idx ON gamification.points_ledger (user_id, created_at);
CREATE INDEX points_ledger_created_idx ON gamification.points_ledger (created_at);

-- Achievement definitions. Titles come from the design where it has them, else placeholders.
CREATE TABLE gamification.achievements (
    code        text PRIMARY KEY,
    title       text NOT NULL,
    description text NOT NULL,
    position    int NOT NULL
);
INSERT INTO gamification.achievements (code, title, description, position) VALUES
    ('first-lab', 'Birinchi lab', 'Birinchi labni tugatdingiz', 1),
    ('streak-7', '7 kunlik seriya', 'Ketma-ket 7 kun oʻqidingiz', 2),
    ('first-flag', 'Birinchi bayroq', 'CTFʼda birinchi bayroq', 3),
    ('first-course', '[YUTUQ NOMI]', '[Shart]', 4),
    ('first-exam', '[YUTUQ NOMI]', '[Shart]', 5);

CREATE TABLE gamification.user_achievements (
    user_id         uuid NOT NULL,
    code            text NOT NULL REFERENCES gamification.achievements (code),
    earned_at       timestamptz NOT NULL DEFAULT now(),
    source_event_id uuid NOT NULL,
    PRIMARY KEY (user_id, code)
);

-- UTC days on which the user completed a lesson.
CREATE TABLE gamification.learning_days (
    user_id uuid NOT NULL,
    day     date NOT NULL,
    PRIMARY KEY (user_id, day)
);

CREATE TABLE gamification.inbox (
    consumer     text NOT NULL,
    event_id     uuid NOT NULL,
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, event_id)
);
