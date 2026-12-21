-- Russian and English texts of lab templates (step 19, D-213). The Uzbek texts stay in the
-- template's YAML (`spec`): the source and the fallback. A row holds every text a learner reads of
-- the template in one language, written for one version: a new version needs its translation
-- reviewed again before learners get it (labs::texts). No row: `missing`; `draft`: not shown;
-- `reviewed`: learners asking for the language get it. Nothing writes this table yet (phase 2).

CREATE TABLE labs.template_translations (
    template_id text NOT NULL,
    locale      text NOT NULL CHECK (locale IN ('ru', 'en')),
    status      text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'reviewed')),
    -- The version whose texts these translate.
    version     int  NOT NULL,
    title       text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 160),
    description text NOT NULL DEFAULT '',
    -- The `/play` filter group; NULL when the template has none.
    category    text,
    -- Task id → what to do.
    tasks       jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(tasks) = 'object'),
    -- Check id → {"title", "prompt" (answer checks), "fail_message"}.
    checks      jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(checks) = 'object'),
    hints       text[] NOT NULL DEFAULT '{}',
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (template_id, locale),
    FOREIGN KEY (template_id, version) REFERENCES labs.templates (id, version)
);
