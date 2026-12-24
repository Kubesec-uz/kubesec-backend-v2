-- One content model for lessons and docs (step 21, D-240 to D-249).
--
-- A lesson's and a docs page's title, summary and blocks are revisions: one row per saved state
-- in one language, as `page_revisions` (step 20) keeps the About page, with one more state
-- (`submitted`: waiting for an administrator) and keyed by the owner's id.
--
-- Per (owner, locale): at most one working copy (`draft` or `submitted`) and one `published`
-- row. Publishing gives the working copy the next number and makes the old published row
-- `superseded`. A published or superseded row is never changed again (except published ->
-- superseded) and is deleted only together with its owner.
--
-- The old places of these texts stay for one step and are not read any more (D-240):
-- `lessons.title`, `lessons.short_title`, `lessons.body` of text lessons,
-- `lesson_translations.title/short_title` and its `body` of text lessons, `doc_groups` and
-- `docs_pages`. `catalog.migrate_legacy_content()` copies them into the new tables; it runs at
-- the end of this file and may be run again (it only adds what is missing).

-- Metadata of a lesson that is the same in every language.
ALTER TABLE catalog.lessons
    -- NULL: the course's level.
    ADD COLUMN level                smallint CHECK (level BETWEEN 1 AND 3),
    ADD COLUMN prerequisite_lessons uuid[] NOT NULL DEFAULT '{}',
    -- [{title, url}], https only, at most 30.
    ADD COLUMN sources              jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(sources) = 'array'),
    -- Lab template ids.
    ADD COLUMN related_labs         text[] NOT NULL DEFAULT '{}',
    ADD COLUMN last_checked         date,
    -- [{tool, version}].
    ADD COLUMN tool_versions        jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(tool_versions) = 'array');

-- The teachers who may write the lessons of a course (D-242).
CREATE TABLE catalog.course_teachers (
    course_id uuid NOT NULL REFERENCES catalog.courses (id) ON DELETE CASCADE,
    user_id   uuid NOT NULL,
    added_by  uuid NOT NULL,
    added_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (course_id, user_id)
);
CREATE INDEX course_teachers_user_idx ON catalog.course_teachers (user_id);

-- The docs tree (D-243). Sections hold sections and pages; a page's texts are revisions.
CREATE TABLE catalog.doc_nodes (
    id          uuid PRIMARY KEY,
    parent_id   uuid REFERENCES catalog.doc_nodes (id),
    kind        text NOT NULL CHECK (kind IN ('section', 'page')),
    position    integer NOT NULL,
    -- What the comments of the page hang on (`doc:{comment_key}`): `group/slug` for a page that
    -- existed before this step, else the id. It never changes, wherever the page moves.
    comment_key text NOT NULL UNIQUE,
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX doc_nodes_parent_idx ON catalog.doc_nodes (parent_id, position);

-- Names of sections, per language (not revisioned). A language without a row uses the Uzbek one.
CREATE TABLE catalog.doc_section_names (
    node_id uuid NOT NULL REFERENCES catalog.doc_nodes (id) ON DELETE CASCADE,
    locale  text NOT NULL CHECK (locale IN ('uz', 'ru', 'en')),
    title   text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    slug    text NOT NULL CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(slug) <= 120),
    PRIMARY KEY (node_id, locale)
);

-- Every path a published page has or had, per language. A path stays with its page for good:
-- an old one (`current = false`) redirects to the current one.
CREATE TABLE catalog.doc_paths (
    locale     text NOT NULL CHECK (locale IN ('uz', 'ru', 'en')),
    path       text NOT NULL CHECK (char_length(path) BETWEEN 1 AND 500),
    node_id    uuid NOT NULL REFERENCES catalog.doc_nodes (id) ON DELETE CASCADE,
    current    boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (locale, path)
);
CREATE UNIQUE INDEX doc_paths_one_current ON catalog.doc_paths (node_id, locale) WHERE current;

CREATE TABLE catalog.content_revisions (
    id           uuid PRIMARY KEY,
    owner_kind   text NOT NULL CHECK (owner_kind IN ('lesson', 'doc')),
    -- `lessons.id` or `doc_nodes.id` (no foreign key: two tables).
    owner_id     uuid NOT NULL,
    locale       text NOT NULL CHECK (locale IN ('uz', 'ru', 'en')),
    state        text NOT NULL CHECK (state IN ('draft', 'submitted', 'published', 'superseded')),
    -- 1.. per (owner, locale), in the order of publishing; NULL for a working copy.
    number       integer CHECK (number >= 1),
    title        text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    summary      text NOT NULL DEFAULT '' CHECK (char_length(summary) <= 600),
    -- Docs pages only: the page's slug in this language; NULL: the Uzbek one.
    slug         text CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND char_length(slug) <= 120),
    -- The blocks as `catalog::blocks::PageBlock` writes them. Text only: no HTML is stored.
    blocks       jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(blocks) = 'array'),
    -- Per-language metadata: goals[], prerequisitesText[], shortTitle, label.
    meta         jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(meta) = 'object'),
    -- The words of the blocks, for the search and the reading time.
    plain        text NOT NULL DEFAULT '',
    -- Title, summary and words; set while the row is published.
    search       tsvector,
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    updated_by   uuid,
    submitted_by uuid,
    submitted_at timestamptz,
    -- What the administrator who returned it wrote.
    review_note  text CHECK (char_length(review_note) <= 2000),
    returned_by  uuid,
    returned_at  timestamptz,
    published_by uuid,
    published_at timestamptz,
    -- The importer (D-248): when it last wrote this copy and the SHA-256 of the file it read.
    imported_at  timestamptz,
    import_hash  text,
    CHECK ((state IN ('draft', 'submitted')) = (number IS NULL)),
    CHECK ((state IN ('draft', 'submitted')) = (published_at IS NULL)),
    CHECK ((state = 'submitted') <= (submitted_at IS NOT NULL)),
    CHECK (owner_kind = 'doc' OR slug IS NULL),
    UNIQUE (owner_kind, owner_id, locale, number)
);

CREATE UNIQUE INDEX content_revisions_one_working
    ON catalog.content_revisions (owner_kind, owner_id, locale) WHERE state IN ('draft', 'submitted');
CREATE UNIQUE INDEX content_revisions_one_published
    ON catalog.content_revisions (owner_kind, owner_id, locale) WHERE state = 'published';
CREATE INDEX content_revisions_search_idx ON catalog.content_revisions USING gin (search);
CREATE INDEX content_revisions_review_idx
    ON catalog.content_revisions (submitted_at) WHERE state = 'submitted';

CREATE FUNCTION catalog.content_revision_is_final() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        IF OLD.state IN ('draft', 'submitted') THEN
            RETURN OLD;
        END IF;
        -- The history goes with its owner, and only with it.
        IF (OLD.owner_kind = 'lesson'
            AND NOT EXISTS (SELECT 1 FROM catalog.lessons WHERE id = OLD.owner_id))
           OR (OLD.owner_kind = 'doc'
            AND NOT EXISTS (SELECT 1 FROM catalog.doc_nodes WHERE id = OLD.owner_id)) THEN
            RETURN OLD;
        END IF;
        RAISE EXCEPTION 'content revision % is % and cannot be deleted', OLD.id, OLD.state;
    END IF;
    IF OLD.state IN ('draft', 'submitted') THEN
        RETURN NEW;
    END IF;
    IF OLD.state = 'published' AND NEW.state = 'superseded'
       AND (to_jsonb(NEW) - 'state' - 'search') = (to_jsonb(OLD) - 'state' - 'search') THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'content revision % is % and cannot be changed', OLD.id, OLD.state;
END
$$;

CREATE TRIGGER content_revisions_final
    BEFORE UPDATE OR DELETE ON catalog.content_revisions
    FOR EACH ROW EXECUTE FUNCTION catalog.content_revision_is_final();

CREATE FUNCTION catalog.content_owner_deleted() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM catalog.content_revisions
    WHERE owner_kind = TG_ARGV[0] AND owner_id = OLD.id;
    RETURN OLD;
END
$$;

CREATE TRIGGER lessons_content_deleted
    AFTER DELETE ON catalog.lessons
    FOR EACH ROW EXECUTE FUNCTION catalog.content_owner_deleted('lesson');
CREATE TRIGGER doc_nodes_content_deleted
    AFTER DELETE ON catalog.doc_nodes
    FOR EACH ROW EXECUTE FUNCTION catalog.content_owner_deleted('doc');

-- The search document of a revision (D-246): `russian` and `english` stem their languages;
-- Postgres has no Uzbek configuration, so Uzbek is `simple` (whole words, and prefixes through
-- the query).
CREATE FUNCTION catalog.content_tsv(locale text, title text, summary text, plain text)
RETURNS tsvector LANGUAGE sql IMMUTABLE AS $$
    SELECT setweight(to_tsvector(cfg, title), 'A')
        || setweight(to_tsvector(cfg, summary), 'B')
        || setweight(to_tsvector(cfg, plain), 'D')
    FROM (SELECT CASE locale WHEN 'ru' THEN 'russian' WHEN 'en' THEN 'english' ELSE 'simple' END::regconfig AS cfg) c
$$;

-- The old blocks (`h2`, `p`, `code`, `callout`) as the new ones.
CREATE FUNCTION catalog.legacy_inlines(content jsonb) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT coalesce(jsonb_agg(
        CASE WHEN jsonb_typeof(i) = 'string' THEN i
             WHEN i ? 'code' THEN jsonb_build_object('text', i -> 'code', 'code', true)
             ELSE jsonb_build_object('text', i -> 'text', 'href', i -> 'href') END
        ORDER BY n), '[]'::jsonb)
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(content) = 'array' THEN content ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS t (i, n)
$$;

CREATE FUNCTION catalog.legacy_blocks(blocks jsonb) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT coalesce(jsonb_agg(
        CASE b ->> 'type'
            WHEN 'h2' THEN jsonb_build_object(
                'type', 'heading', 'level', 2, 'text', b -> 'text', 'id', b -> 'id')
            WHEN 'p' THEN jsonb_build_object('type', 'richText', 'nodes', jsonb_build_array(
                jsonb_build_object('kind', 'p', 'content', catalog.legacy_inlines(b -> 'content'))))
            WHEN 'code' THEN jsonb_build_object(
                'type', 'code', 'language', 'text', 'text', b -> 'text')
            ELSE jsonb_build_object('type', 'callout', 'variant', 'note', 'nodes', jsonb_build_array(
                jsonb_build_object('kind', 'p', 'content', catalog.legacy_inlines(b -> 'content'))))
        END ORDER BY n), '[]'::jsonb)
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(blocks) = 'array' THEN blocks ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS t (b, n)
    WHERE b ->> 'type' IN ('h2', 'p', 'code', 'callout')
$$;

-- The words of migrated blocks: every `text`, and the plain pieces of paragraphs.
CREATE FUNCTION catalog.legacy_plain(blocks jsonb) RETURNS text
LANGUAGE sql IMMUTABLE AS $$
    SELECT coalesce(string_agg(v #>> '{}', ' '), '')
    FROM (
        SELECT v FROM jsonb_path_query(blocks, '$[*].text ? (@.type() == "string")') v
        UNION ALL
        SELECT v FROM jsonb_path_query(blocks, '$[*].nodes[*].content[*].text ? (@.type() == "string")') v
        UNION ALL
        SELECT v FROM jsonb_path_query(blocks, '$[*].nodes[*].content[*] ? (@.type() == "string")') v
    ) words
$$;

CREATE FUNCTION catalog.migrate_legacy_content() RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    -- Each lesson: its Uzbek texts as the published revision 1.
    INSERT INTO catalog.content_revisions
        (id, owner_kind, owner_id, locale, state, number, title, blocks, meta, plain, search,
         created_at, updated_at, published_at)
    SELECT uuidv7(), 'lesson', l.id, 'uz', 'published', 1, t.title, b.blocks, t.meta, p.plain,
           catalog.content_tsv('uz', t.title, '', p.plain), l.created_at, l.updated_at, l.updated_at
    FROM catalog.lessons l
    CROSS JOIN LATERAL (
        SELECT left(coalesce(nullif(btrim(l.title), ''), l.slug), 200) AS title,
               CASE WHEN l.short_title IS NULL THEN '{}'::jsonb
                    ELSE jsonb_build_object('shortTitle', l.short_title) END AS meta) t
    CROSS JOIN LATERAL (
        SELECT CASE WHEN l.kind = 'text' THEN catalog.legacy_blocks(l.body -> 'blocks')
                    ELSE '[]'::jsonb END AS blocks) b
    CROSS JOIN LATERAL (SELECT catalog.legacy_plain(b.blocks) AS plain) p
    WHERE NOT EXISTS (
        SELECT 1 FROM catalog.content_revisions r
        WHERE r.owner_kind = 'lesson' AND r.owner_id = l.id AND r.locale = 'uz');

    -- Each translation: `reviewed` is published, `draft` is a draft.
    INSERT INTO catalog.content_revisions
        (id, owner_kind, owner_id, locale, state, number, title, blocks, meta, plain, search,
         created_at, updated_at, published_at)
    SELECT uuidv7(), 'lesson', l.id, tr.locale,
           CASE tr.status WHEN 'reviewed' THEN 'published' ELSE 'draft' END,
           CASE tr.status WHEN 'reviewed' THEN 1 END,
           t.title, b.blocks, t.meta, p.plain,
           CASE tr.status WHEN 'reviewed' THEN catalog.content_tsv(tr.locale, t.title, '', p.plain) END,
           tr.created_at, tr.updated_at,
           CASE tr.status WHEN 'reviewed' THEN tr.updated_at END
    FROM catalog.lesson_translations tr
    JOIN catalog.lessons l ON l.id = tr.lesson_id
    CROSS JOIN LATERAL (
        SELECT left(btrim(tr.title), 200) AS title,
               CASE WHEN tr.short_title IS NULL THEN '{}'::jsonb
                    ELSE jsonb_build_object('shortTitle', tr.short_title) END AS meta) t
    CROSS JOIN LATERAL (
        SELECT CASE WHEN l.kind = 'text' THEN catalog.legacy_blocks(tr.body -> 'blocks')
                    ELSE '[]'::jsonb END AS blocks) b
    CROSS JOIN LATERAL (SELECT catalog.legacy_plain(b.blocks) AS plain) p
    WHERE NOT EXISTS (
        SELECT 1 FROM catalog.content_revisions r
        WHERE r.owner_kind = 'lesson' AND r.owner_id = l.id AND r.locale = tr.locale);

    -- Each docs group: a section with the group's id.
    INSERT INTO catalog.doc_nodes (id, parent_id, kind, position, comment_key)
    SELECT g.id, NULL, 'section', g.position, g.id::text
    FROM catalog.doc_groups g
    WHERE NOT EXISTS (SELECT 1 FROM catalog.doc_nodes n WHERE n.id = g.id);
    INSERT INTO catalog.doc_section_names (node_id, locale, title, slug)
    SELECT g.id, 'uz', left(g.title, 200), g.slug
    FROM catalog.doc_groups g
    WHERE NOT EXISTS (SELECT 1 FROM catalog.doc_section_names s WHERE s.node_id = g.id);

    -- Each docs page: a page with the page's id; its comments stay on `group/slug`.
    WITH added AS (
        INSERT INTO catalog.doc_nodes (id, parent_id, kind, position, comment_key, created_at)
        SELECT d.id, d.group_id, 'page', d.position, g.slug || '/' || d.slug, d.created_at
        FROM catalog.docs_pages d
        JOIN catalog.doc_groups g ON g.id = d.group_id
        WHERE NOT EXISTS (SELECT 1 FROM catalog.doc_nodes n WHERE n.id = d.id)
        RETURNING id
    ), texts AS (
        SELECT d.id, d.status = 'published' AS published, g.slug || '/' || d.slug AS path,
               d.slug, left(d.title, 200) AS title, left(d.lead, 600) AS summary,
               catalog.legacy_blocks(d.blocks) AS blocks,
               jsonb_build_object('label', d.label) AS meta, d.created_at, d.updated_at
        FROM catalog.docs_pages d
        JOIN catalog.doc_groups g ON g.id = d.group_id
        JOIN added a ON a.id = d.id
    ), revisions AS (
        INSERT INTO catalog.content_revisions
            (id, owner_kind, owner_id, locale, state, number, title, summary, slug, blocks, meta,
             plain, search, created_at, updated_at, published_at)
        SELECT uuidv7(), 'doc', t.id, 'uz',
               CASE WHEN t.published THEN 'published' ELSE 'draft' END,
               CASE WHEN t.published THEN 1 END,
               t.title, t.summary, t.slug, t.blocks, t.meta, p.plain,
               CASE WHEN t.published
                    THEN catalog.content_tsv('uz', t.title, t.summary, p.plain) END,
               t.created_at, t.updated_at,
               CASE WHEN t.published THEN t.updated_at END
        FROM texts t
        CROSS JOIN LATERAL (SELECT catalog.legacy_plain(t.blocks) AS plain) p
    )
    -- The old address stays the page's address, in every language.
    INSERT INTO catalog.doc_paths (locale, path, node_id, current)
    SELECT l.locale, t.path, t.id, true
    FROM texts t
    CROSS JOIN (VALUES ('uz'), ('ru'), ('en')) AS l (locale)
    WHERE t.published
    ON CONFLICT DO NOTHING;
END
$$;

SELECT catalog.migrate_legacy_content();
