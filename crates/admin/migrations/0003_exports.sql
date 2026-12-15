-- CSV exports, made by the worker (docs/decisions.md D-55). The rows hold personal data, so they
-- are removed after a day.
CREATE TABLE admin.exports (
    id           uuid PRIMARY KEY,
    spec         jsonb NOT NULL CHECK (spec ->> 'kind' IN ('payments', 'users')),
    status       text NOT NULL DEFAULT 'queued'
                 CHECK (status IN ('queued', 'running', 'done', 'failed')),
    requested_by uuid NOT NULL,
    attempts     integer NOT NULL DEFAULT 0,
    rows         integer CHECK (rows >= 0),
    content      text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    started_at   timestamptz,
    finished_at  timestamptz,
    CHECK ((status = 'done') = (content IS NOT NULL)),
    CHECK ((status = 'done') = (rows IS NOT NULL))
);

CREATE INDEX exports_requested_by_idx ON admin.exports (requested_by, id DESC);
CREATE INDEX exports_open_idx ON admin.exports (id) WHERE status IN ('queued', 'running');
