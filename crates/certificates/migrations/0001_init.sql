-- certificates: issued course certificates and their PDFs.
-- holder_name and course_title are copied at issue time: a certificate states what was true when
-- it was issued, and later profile or course edits do not change it.

CREATE TABLE certificates.certificates (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL,
    course_id       uuid NOT NULL,
    code            text NOT NULL UNIQUE CHECK (code ~ '^KS-[0-9A-HJKMNP-TV-Z]{4}-[0-9A-HJKMNP-TV-Z]{4}-[0-9A-HJKMNP-TV-Z]{4}$'),
    holder_name     text NOT NULL,
    course_slug     text NOT NULL,
    course_title    text NOT NULL,
    issued_at       timestamptz NOT NULL DEFAULT now(),
    source_event_id uuid NOT NULL,
    pdf_object_key  text,
    pdf_rendered_at timestamptz,
    revoked_at      timestamptz,
    revoked_reason  text,
    UNIQUE (user_id, course_id),
    CHECK ((pdf_object_key IS NULL) = (pdf_rendered_at IS NULL)),
    CHECK ((revoked_at IS NULL) = (revoked_reason IS NULL))
);
CREATE INDEX certificates_user_idx ON certificates.certificates (user_id, issued_at DESC);

CREATE TABLE certificates.outbox (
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
CREATE INDEX outbox_pending_idx ON certificates.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;

CREATE TABLE certificates.inbox (
    consumer     text NOT NULL,
    event_id     uuid NOT NULL,
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, event_id)
);
