-- Russian and English texts of courses, modules and lessons (step 19, D-210 to D-212). The Uzbek
-- texts stay in the entity's own row: they are the source and the fallback. A row here holds every
-- text a learner reads of that entity, in one language, with the same columns as the source
-- (whole-entity translations: a field is never filled in from the Uzbek row).
-- No row: `missing`. `draft`: written, not shown to learners. `reviewed`: learners asking for the
-- language get these texts. Nothing writes these tables yet (phase 2 adds the editor).

CREATE TABLE catalog.course_translations (
    course_id   uuid NOT NULL REFERENCES catalog.courses (id) ON DELETE CASCADE,
    locale      text NOT NULL CHECK (locale IN ('ru', 'en')),
    status      text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'reviewed')),
    title       text NOT NULL CHECK (btrim(title) <> ''),
    blurb       text NOT NULL DEFAULT '',
    summary     text NOT NULL DEFAULT '',
    description text NOT NULL DEFAULT '',
    topics      text[] NOT NULL DEFAULT '{}',
    outcomes    text[] NOT NULL DEFAULT '{}',
    -- Names as in the source, roles translated.
    authors     jsonb NOT NULL DEFAULT '[]',
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (course_id, locale)
);

CREATE TABLE catalog.module_translations (
    module_id  uuid NOT NULL REFERENCES catalog.modules (id) ON DELETE CASCADE,
    locale     text NOT NULL CHECK (locale IN ('ru', 'en')),
    status     text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'reviewed')),
    title      text NOT NULL CHECK (btrim(title) <> ''),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (module_id, locale)
);

CREATE TABLE catalog.lesson_translations (
    lesson_id   uuid NOT NULL REFERENCES catalog.lessons (id) ON DELETE CASCADE,
    locale      text NOT NULL CHECK (locale IN ('ru', 'en')),
    status      text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'reviewed')),
    title       text NOT NULL CHECK (btrim(title) <> ''),
    -- NULL: the title is the short name, as in the source.
    short_title text,
    -- The same shape as `lessons.body` (text blocks, or a lab's task, steps, hint and files with
    -- the commands and files as they are); NULL for kinds without a body.
    body        jsonb,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (lesson_id, locale)
);
