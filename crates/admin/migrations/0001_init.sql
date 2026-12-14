-- Admin module: one row per admin mutation (spec §9).
CREATE TABLE admin.audit_log (
    id       uuid PRIMARY KEY,
    actor_id uuid NOT NULL,
    action   text NOT NULL CHECK (action ~ '^[a-z]+\.[a-z_]+$'),
    target   text NOT NULL CHECK (char_length(target) BETWEEN 1 AND 200),
    details  jsonb NOT NULL DEFAULT '{}',
    at       timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX audit_log_actor_idx ON admin.audit_log (actor_id, id DESC);
