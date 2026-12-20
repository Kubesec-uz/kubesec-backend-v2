-- Lab templates, one row per version (step 13 contract, D-120). Saving makes a new draft version;
-- a published version is never edited, only disabled. `source` is the YAML as written; `spec` is
-- the validated template as JSON (labs::template::LabTemplate), which the services read.

CREATE TABLE labs.templates (
    id           text NOT NULL CHECK (id ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(id) BETWEEN 3 AND 64),
    version      int  NOT NULL CHECK (version >= 1),
    status       text NOT NULL CHECK (status IN ('draft', 'testing', 'published', 'disabled')),
    kind         text NOT NULL CHECK (kind IN ('k8s', 'linux')),
    title        text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 160),
    playground   boolean NOT NULL DEFAULT false,
    source       text NOT NULL CHECK (char_length(source) <= 200000),
    spec         jsonb NOT NULL,
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    published_at timestamptz,
    PRIMARY KEY (id, version)
);
-- At most one published version per template.
CREATE UNIQUE INDEX templates_one_published_idx ON labs.templates (id) WHERE status = 'published';
CREATE INDEX templates_playground_idx ON labs.templates (playground) WHERE status = 'published';
