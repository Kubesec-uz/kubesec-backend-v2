-- catalog: courses, modules, lessons, learning paths, docs pages, articles (spec §5).

CREATE TABLE catalog.courses (
    id              uuid PRIMARY KEY,
    slug            text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    code            text NOT NULL UNIQUE,
    title           text NOT NULL,
    level           smallint NOT NULL CHECK (level BETWEEN 1 AND 3),
    tag             text NOT NULL CHECK (tag IN ('practical', 'new', 'cert-prep', 'career-track', 'learning-path')),
    cover           text NOT NULL DEFAULT 'navy' CHECK (cover IN ('navy', 'blue', 'cyan', 'green', 'amber', 'rust')),
    blurb           text NOT NULL DEFAULT '',  -- short text on catalog cards
    summary         text NOT NULL DEFAULT '',  -- lead of the course page
    description     text NOT NULL DEFAULT '',  -- "about" text of the course page
    topics          text[] NOT NULL DEFAULT '{}',
    outcomes        text[] NOT NULL DEFAULT '{}',
    authors         jsonb NOT NULL DEFAULT '[]',
    status          text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'review', 'published')),
    price_plan      text NOT NULL DEFAULT 'free' CHECK (price_plan IN ('free', 'pro', 'team')),
    featured_rank   int,
    has_certificate boolean NOT NULL DEFAULT true,
    published_at    timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);

-- Track and certification facets of the catalog filters (Q3).
CREATE TABLE catalog.course_tags (
    course_id uuid NOT NULL REFERENCES catalog.courses (id) ON DELETE CASCADE,
    kind      text NOT NULL CHECK (kind IN ('track', 'cert')),
    value     text NOT NULL,
    PRIMARY KEY (course_id, kind, value)
);

CREATE TABLE catalog.modules (
    id         uuid PRIMARY KEY,
    course_id  uuid NOT NULL REFERENCES catalog.courses (id) ON DELETE CASCADE,
    position   int NOT NULL,
    title      text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (course_id, position) DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE catalog.lessons (
    id               uuid PRIMARY KEY,
    course_id        uuid NOT NULL REFERENCES catalog.courses (id) ON DELETE CASCADE,
    module_id        uuid NOT NULL REFERENCES catalog.modules (id) ON DELETE CASCADE,
    slug             text NOT NULL CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    kind             text NOT NULL CHECK (kind IN ('video', 'text', 'lab', 'quiz')),
    position         int NOT NULL,
    title            text NOT NULL,
    short_title      text,
    duration_seconds int CHECK (duration_seconds >= 0),
    question_count   int CHECK (question_count >= 0),
    media_id         uuid,
    lab_template     text,
    -- Lab lessons: { name, description, steps: [{text, command}], hint, files: [{name, content}] }.
    -- Text lessons: { blocks: [...] }.
    body             jsonb,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    UNIQUE (course_id, slug),
    UNIQUE (module_id, position) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX lessons_module_idx ON catalog.lessons (module_id, position);

CREATE TABLE catalog.paths (
    id          uuid PRIMARY KEY,
    slug        text NOT NULL UNIQUE,
    kind        text NOT NULL CHECK (kind IN ('career', 'path', 'cert')),
    title       text NOT NULL,
    level       smallint NOT NULL CHECK (level BETWEEN 1 AND 3),
    description text NOT NULL DEFAULT '',
    position    int NOT NULL DEFAULT 0,
    status      text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'review', 'published')),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE catalog.path_items (
    path_id   uuid NOT NULL REFERENCES catalog.paths (id) ON DELETE CASCADE,
    position  int NOT NULL,
    course_id uuid NOT NULL REFERENCES catalog.courses (id) ON DELETE CASCADE,
    PRIMARY KEY (path_id, position)
);

CREATE TABLE catalog.doc_groups (
    id       uuid PRIMARY KEY,
    slug     text NOT NULL UNIQUE,
    title    text NOT NULL,
    position int NOT NULL
);

CREATE TABLE catalog.docs_pages (
    id         uuid PRIMARY KEY,
    group_id   uuid NOT NULL REFERENCES catalog.doc_groups (id) ON DELETE CASCADE,
    slug       text NOT NULL,
    label      text NOT NULL,
    title      text NOT NULL,
    lead       text NOT NULL DEFAULT '',
    blocks     jsonb NOT NULL DEFAULT '[]',
    position   int NOT NULL,
    status     text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'review', 'published')),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (group_id, slug)
);

CREATE TABLE catalog.articles (
    id           uuid PRIMARY KEY,
    slug         text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    tag          text NOT NULL CHECK (tag IN ('kubernetes', 'security', 'devops')),
    title        text NOT NULL,
    excerpt      text NOT NULL DEFAULT '',
    author_name  text NOT NULL,
    read_minutes int NOT NULL DEFAULT 0 CHECK (read_minutes >= 0),
    blocks       jsonb NOT NULL DEFAULT '[]',
    status       text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'scheduled', 'published')),
    published_at timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX articles_published_idx ON catalog.articles (published_at DESC, id DESC) WHERE status <> 'draft';

-- Transactional outbox and consumer inbox (platform::outbox).
CREATE TABLE catalog.outbox (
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
CREATE INDEX outbox_pending_idx ON catalog.outbox (available_at) WHERE published_at IS NULL AND failed_at IS NULL;

CREATE TABLE catalog.inbox (
    consumer     text NOT NULL,
    event_id     uuid NOT NULL,
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, event_id)
);
