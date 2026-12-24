-- Step 21: the public page of a teacher (`/teachers/<slug>`). A row exists once the teacher saved
-- the form; the page is shown only while `public` (the teacher's choice, off by default) and not
-- `hidden_by_admin`, and while the account still has the `teacher` role. The texts are plain text.
CREATE TABLE accounts.teacher_profiles (
    user_id         uuid PRIMARY KEY REFERENCES accounts.profiles (id) ON DELETE CASCADE,
    slug            text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9-]{2,40}$'),
    public          boolean NOT NULL DEFAULT false,
    hidden_by_admin boolean NOT NULL DEFAULT false,
    -- An uploaded image (`POST /api/v1/teach/media`); the catalog module keeps the file.
    photo_media_id  uuid,
    bio_uz          text NOT NULL DEFAULT '' CHECK (char_length(bio_uz) <= 1000),
    bio_ru          text NOT NULL DEFAULT '' CHECK (char_length(bio_ru) <= 1000),
    bio_en          text NOT NULL DEFAULT '' CHECK (char_length(bio_en) <= 1000),
    updated_at      timestamptz NOT NULL DEFAULT now()
);
