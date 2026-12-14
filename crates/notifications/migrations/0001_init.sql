-- Notifications module: in-app notifications, per-channel preferences and the e-mail queue.

CREATE TABLE notifications.notifications (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL,
    kind            text NOT NULL CHECK (kind IN (
                        'welcome', 'certificate_issued', 'exam_passed',
                        'payment_succeeded', 'payment_refunded')),
    title           text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    body            text NOT NULL CHECK (char_length(body) <= 2000),
    -- The event that caused it: a replayed event cannot create a second notification.
    source_event_id uuid NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    read_at         timestamptz,
    UNIQUE (source_event_id, user_id)
);

CREATE INDEX notifications_user_idx ON notifications.notifications (user_id, id DESC);
CREATE INDEX notifications_unread_idx ON notifications.notifications (user_id) WHERE read_at IS NULL;

-- One row per user and key once the user changed a switch; missing rows mean the defaults.
CREATE TABLE notifications.preferences (
    user_id    uuid NOT NULL,
    key        text NOT NULL CHECK (key IN ('courses', 'reminders', 'community')),
    email      boolean NOT NULL,
    telegram   boolean NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, key)
);

-- Outgoing e-mail. The worker leases due rows, sends them and records the result. Sent and failed
-- rows are deleted after 30 days (they hold an address).
CREATE TABLE notifications.emails (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL,
    notification_id uuid REFERENCES notifications.notifications (id) ON DELETE SET NULL,
    to_address      text NOT NULL CHECK (char_length(to_address) BETWEEN 3 AND 320),
    subject         text NOT NULL CHECK (char_length(subject) BETWEEN 1 AND 200),
    body            text NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    next_attempt_at timestamptz NOT NULL DEFAULT now(),
    attempts        int NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    sent_at         timestamptz,
    failed_at       timestamptz,
    last_error      text,
    CHECK (sent_at IS NULL OR failed_at IS NULL)
);

CREATE INDEX emails_due_idx ON notifications.emails (next_attempt_at)
    WHERE sent_at IS NULL AND failed_at IS NULL;
CREATE INDEX emails_done_idx ON notifications.emails (created_at)
    WHERE sent_at IS NOT NULL OR failed_at IS NOT NULL;

CREATE TABLE notifications.inbox (
    consumer     text NOT NULL,
    event_id     uuid NOT NULL,
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, event_id)
);
