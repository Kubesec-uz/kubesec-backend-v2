-- accounts: profile data and settings. Identity (passwords, 2FA, sessions) lives in Keycloak.

CREATE TABLE accounts.profiles (
    id              uuid PRIMARY KEY,           -- Keycloak user id (token `sub`)
    email           text,
    display_name    text NOT NULL,
    headline        text,
    city            text,
    github_username text,
    skills          text[] NOT NULL DEFAULT '{}',
    locale          text NOT NULL DEFAULT 'uz' CHECK (locale IN ('uz', 'ru', 'en')),
    profile_public  boolean NOT NULL DEFAULT false,
    blocked_at      timestamptz,
    blocked_reason  text,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX profiles_created_idx ON accounts.profiles (created_at, id);
CREATE INDEX profiles_email_idx ON accounts.profiles (lower(email));

CREATE TABLE accounts.outbox (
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
CREATE INDEX outbox_pending_idx ON accounts.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;

CREATE TABLE accounts.inbox (
    consumer     text NOT NULL,
    event_id     uuid NOT NULL,
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, event_id)
);
