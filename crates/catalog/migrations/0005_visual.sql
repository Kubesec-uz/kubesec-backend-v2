-- Visual lessons (step 21, D-250 to D-254): a lesson that is data. One document (`data`) holds the
-- scene and the steps with the texts of all three languages, so a step and its picture cannot
-- drift apart between languages. `catalog::visual` checks the document on every save
-- (`api/visual-lesson.schema.json` and the cross-references a schema cannot state).
--
-- Revisions follow the rules of lesson and docs revisions: per visual lesson at most one working
-- copy (`draft` or `submitted`) and one `published` row. Publishing gives the working copy the
-- next number and makes the old published row `superseded`. A published or superseded row is
-- never changed again (except published -> superseded) and never deleted: the trigger below
-- refuses it, whoever asks.

CREATE TABLE catalog.visual_lessons (
    id         uuid PRIMARY KEY,
    slug       text NOT NULL UNIQUE CHECK (slug ~ '^[a-z][a-z0-9-]{1,59}$'),
    -- NULL: written by an importer that is not a person.
    created_by uuid,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE catalog.visual_revisions (
    id           uuid PRIMARY KEY,
    visual_id    uuid NOT NULL REFERENCES catalog.visual_lessons (id),
    state        text NOT NULL CHECK (state IN ('draft', 'submitted', 'published', 'superseded')),
    -- 1.. per visual lesson, in the order of publishing; NULL for a working copy.
    number       integer CHECK (number >= 1),
    -- The document as `catalog::visual::VisualData` writes it. Text only: no HTML is stored.
    data         jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    updated_by   uuid,
    submitted_by uuid,
    submitted_at timestamptz,
    -- Why an administrator sent it back; kept until it is submitted again.
    review_note  text CHECK (char_length(review_note) BETWEEN 1 AND 1000),
    returned_by  uuid,
    returned_at  timestamptz,
    published_by uuid,
    published_at timestamptz,
    CHECK ((state IN ('draft', 'submitted')) = (number IS NULL)),
    CHECK ((state IN ('draft', 'submitted')) = (published_at IS NULL)),
    CHECK (state <> 'submitted' OR submitted_at IS NOT NULL),
    UNIQUE (visual_id, number)
);

CREATE UNIQUE INDEX visual_revisions_one_working
    ON catalog.visual_revisions (visual_id) WHERE state IN ('draft', 'submitted');
CREATE UNIQUE INDEX visual_revisions_one_published
    ON catalog.visual_revisions (visual_id) WHERE state = 'published';

CREATE FUNCTION catalog.visual_revision_is_final() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        IF OLD.state NOT IN ('draft', 'submitted') THEN
            RAISE EXCEPTION 'visual revision % is % and cannot be deleted', OLD.id, OLD.state;
        END IF;
        RETURN OLD;
    END IF;
    IF OLD.state IN ('draft', 'submitted') THEN
        RETURN NEW;
    END IF;
    IF OLD.state = 'published' AND NEW.state = 'superseded'
       AND (to_jsonb(NEW) - 'state') = (to_jsonb(OLD) - 'state') THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'visual revision % is % and cannot be changed', OLD.id, OLD.state;
END
$$;

CREATE TRIGGER visual_revisions_final
    BEFORE UPDATE OR DELETE ON catalog.visual_revisions
    FOR EACH ROW EXECUTE FUNCTION catalog.visual_revision_is_final();

-- Lesson kind `visual` (D-253): the lesson row points at its visual lesson. The title of the row
-- stays the lesson's name in the course outline; the content is the visual lesson's.
ALTER TABLE catalog.lessons DROP CONSTRAINT IF EXISTS lessons_kind_check;
ALTER TABLE catalog.lessons
    ADD CONSTRAINT lessons_kind_check
        CHECK (kind IN ('video', 'text', 'lab', 'quiz', 'visual')),
    ADD COLUMN visual_id uuid REFERENCES catalog.visual_lessons (id),
    ADD CONSTRAINT lessons_visual_kind CHECK (visual_id IS NULL OR kind = 'visual');
CREATE INDEX lessons_visual_idx ON catalog.lessons (visual_id) WHERE visual_id IS NOT NULL;

-- True when the blocks of a lesson or docs page (`catalog.content_revisions.blocks`) show the
-- visual lesson in a `visual` block, at the top or inside a tab. Readers without an account get
-- a visual lesson that a public text shows (D-254).
CREATE FUNCTION catalog.shows_visual(blocks jsonb, visual uuid) RETURNS boolean
    LANGUAGE sql IMMUTABLE
AS $$
    SELECT jsonb_path_exists(
        blocks,
        '$.** ? (@.type == "visual" && @.visualId == $id)',
        jsonb_build_object('id', visual::text))
$$;
