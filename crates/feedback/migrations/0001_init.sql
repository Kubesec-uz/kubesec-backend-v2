-- Step 22: feedback from the web app's pages (docs/decisions.md D-294 to D-297). A text and a
-- screenshot can hold personal data, so they have a schema of their own: only core-api's role
-- reads it (kubesec-deploy postgres/roles.sh).

CREATE TABLE feedback.messages (
    id              uuid PRIMARY KEY,                  -- UUIDv7: the list's order
    user_id         uuid,                              -- Keycloak user id; NULL: signed out
    body            text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 2000),
    -- The page's path alone: no host, no query string, no fragment.
    page            text NOT NULL CHECK (page LIKE '/%' AND char_length(page) <= 500
                                         AND page !~ '[?#]'),
    -- The screenshot in object storage. The row is there before the object and goes after it, so
    -- no object is ever without a row that names it.
    image_key       text UNIQUE,
    image_type      text CHECK (image_type IN ('image/png', 'image/jpeg', 'image/webp')),
    image_bytes     int CHECK (image_bytes > 0),
    image_width     int CHECK (image_width > 0),
    image_height    int CHECK (image_height > 0),
    image_stored    boolean NOT NULL DEFAULT false,    -- the object is known to be in storage
    created_at      timestamptz NOT NULL DEFAULT now(),
    done_at         timestamptz,                       -- NULL: open
    done_by         uuid,                              -- the administrator
    CHECK (num_nulls(image_key, image_type, image_bytes, image_width, image_height) IN (0, 5)),
    CHECK (image_key IS NOT NULL OR NOT image_stored),
    CHECK ((done_at IS NULL) = (done_by IS NULL))
);

CREATE INDEX messages_open_idx ON feedback.messages (id DESC) WHERE done_at IS NULL;
