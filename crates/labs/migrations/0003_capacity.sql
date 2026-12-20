-- Settings from the admin app, pools and the warm pool (step 13 contract, D-126).

-- One row. A NULL limit means the configured default (labs::app::LabsConfig).
CREATE TABLE labs.settings (
    singleton                boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    paused                   boolean NOT NULL DEFAULT false,
    max_active_per_user      int CHECK (max_active_per_user BETWEEN 1 AND 10),
    daily_minutes_per_user   int CHECK (daily_minutes_per_user BETWEEN 0 AND 1440),
    check_runs_per_minute    int CHECK (check_runs_per_minute BETWEEN 1 AND 60),
    max_queue                int CHECK (max_queue BETWEEN 0 AND 10000),
    terminal_idle_seconds    int CHECK (terminal_idle_seconds BETWEEN 60 AND 86400),
    terminals_per_user       int CHECK (terminals_per_user BETWEEN 1 AND 10),
    updated_by               uuid,
    updated_at               timestamptz NOT NULL DEFAULT now()
);
INSERT INTO labs.settings (singleton) VALUES (true);

-- Pools (lab hosts or clusters) as the orchestrator last saw them.
CREATE TABLE labs.pools (
    name         text PRIMARY KEY CHECK (char_length(name) BETWEEN 1 AND 63),
    kind         text NOT NULL CHECK (kind IN ('k8s', 'linux')),
    healthy      boolean NOT NULL,
    environments int NOT NULL CHECK (environments >= 0),
    capacity     int NOT NULL CHECK (capacity >= 0),
    version      text,
    seen_at      timestamptz NOT NULL DEFAULT now()
);

-- Environments made ahead for a published template version (`access.warm_pool`), claimed by a
-- new session of that version.
CREATE TABLE labs.warm_environments (
    id               uuid PRIMARY KEY,
    template_id      text NOT NULL,
    template_version int  NOT NULL,
    state            text NOT NULL CHECK (state IN ('provisioning', 'ready', 'claimed', 'destroying')),
    environment      jsonb,
    pool             text,
    created_at       timestamptz NOT NULL DEFAULT now(),
    ready_at         timestamptz,
    claimed_by       uuid REFERENCES labs.sessions (id) ON DELETE SET NULL,
    FOREIGN KEY (template_id, template_version) REFERENCES labs.templates (id, version)
);
CREATE INDEX warm_environments_ready_idx ON labs.warm_environments (template_id, template_version, created_at)
    WHERE state = 'ready';
