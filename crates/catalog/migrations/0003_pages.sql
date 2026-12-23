-- Editable pages (step 20, D-227 to D-229): a page is a slug; its texts are revisions, one row per
-- saved state in one language. All three languages are kept the same way (the step-19
-- `*_translations` tables have neither drafts for Uzbek nor a history). Uzbek stays the fallback
-- for a page with no published revision in the asked language, for the whole page.
--
-- Per (slug, locale): at most one `draft` and one `published` row. Publishing gives the draft the
-- next number and makes the old published row `superseded`. A published or superseded row is
-- never changed again (except published -> superseded) and never deleted: the trigger below
-- refuses it, whoever asks.

CREATE TABLE catalog.pages (
    slug       text PRIMARY KEY CHECK (slug ~ '^[a-z][a-z0-9-]{1,40}$'),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE catalog.page_revisions (
    id           uuid PRIMARY KEY,
    slug         text NOT NULL REFERENCES catalog.pages (slug),
    locale       text NOT NULL CHECK (locale IN ('uz', 'ru', 'en')),
    state        text NOT NULL CHECK (state IN ('draft', 'published', 'superseded')),
    -- 1.. per (slug, locale), in the order of publishing; NULL while a draft.
    number       integer CHECK (number >= 1),
    title        text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    -- The meta description.
    description  text NOT NULL DEFAULT '' CHECK (char_length(description) <= 300),
    -- The blocks as `catalog::pages::PageBlock` writes them. Text only: no HTML is stored.
    blocks       jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(blocks) = 'array'),
    -- The administrator who saved it; NULL: the seed below.
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    -- NULL: a draft, or the seed.
    published_by uuid,
    published_at timestamptz,
    CHECK ((state = 'draft') = (number IS NULL)),
    CHECK ((state = 'draft') = (published_at IS NULL)),
    UNIQUE (slug, locale, number)
);

CREATE UNIQUE INDEX page_revisions_one_draft
    ON catalog.page_revisions (slug, locale) WHERE state = 'draft';
CREATE UNIQUE INDEX page_revisions_one_published
    ON catalog.page_revisions (slug, locale) WHERE state = 'published';

CREATE FUNCTION catalog.page_revision_is_final() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        IF OLD.state <> 'draft' THEN
            RAISE EXCEPTION 'page revision % is % and cannot be deleted', OLD.id, OLD.state;
        END IF;
        RETURN OLD;
    END IF;
    IF OLD.state = 'draft' THEN
        RETURN NEW;
    END IF;
    IF OLD.state = 'published' AND NEW.state = 'superseded'
       AND (to_jsonb(NEW) - 'state') = (to_jsonb(OLD) - 'state') THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'page revision % is % and cannot be changed', OLD.id, OLD.state;
END
$$;

CREATE TRIGGER page_revisions_final
    BEFORE UPDATE OR DELETE ON catalog.page_revisions
    FOR EACH ROW EXECUTE FUNCTION catalog.page_revision_is_final();

-- Uploaded images of pages (D-228). The bytes are in object storage under `object_key`.
CREATE TABLE catalog.media (
    id           uuid PRIMARY KEY,
    content_type text NOT NULL CHECK (content_type IN ('image/png', 'image/jpeg', 'image/webp')),
    size_bytes   integer NOT NULL CHECK (size_bytes > 0),
    width        integer NOT NULL CHECK (width > 0),
    height       integer NOT NULL CHECK (height > 0),
    object_key   text NOT NULL UNIQUE,
    sha256       text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    created_by   uuid NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now()
);

-- The About page as the web app showed it before this step: the texts of
-- kubesec-frontend apps/web/messages/{uz,ru,en}.json, key `about` (hero, values, team heading and
-- the four team placeholders), unchanged. The contact section is not content: it stays in the
-- route.
INSERT INTO catalog.pages (slug) VALUES ('about');

INSERT INTO catalog.page_revisions
    (id, slug, locale, state, number, title, description, blocks, published_at)
VALUES
    (uuidv7(), 'about', 'uz', 'published', 1,
     $t$Kubernetes xavfsizligini oʻzbek tilida oʻrgatamiz$t$,
     $t$KubeSec.uz — real production tajribasiga ega DevOps muhandislari tomonidan yaratilgan taʼlim platformasi. Maqsadimiz: Oʻzbekistonda bulut va konteyner xavfsizligi boʻyicha mutaxassislar sonini oshirish.$t$,
     $t$[
      {
       "type": "hero",
       "eyebrow": "// biz haqimizda",
       "title": "Kubernetes xavfsizligini oʻzbek tilida oʻrgatamiz",
       "lead": "KubeSec.uz — real production tajribasiga ega DevOps muhandislari tomonidan yaratilgan taʼlim platformasi. Maqsadimiz: Oʻzbekistonda bulut va konteyner xavfsizligi boʻyicha mutaxassislar sonini oshirish."
      },
      {
       "type": "cards",
       "items": [
        {
         "title": "Amaliyot birinchi",
         "text": "Har bir mavzu haqiqiy klasterdagi lab bilan mustahkamlanadi."
        },
        {
         "title": "Ona tilida",
         "text": "Murakkab mavzular sodda oʻzbek tilida tushuntiriladi."
        },
        {
         "title": "Ochiq hamjamiyat",
         "text": "Meetup, CTF va forum orqali bir-birimizdan oʻrganamiz."
        }
       ]
      },
      {
       "type": "heading",
       "level": 2,
       "text": "Jamoa"
      },
      {
       "type": "teamMember",
       "name": "[ISM FAMILIYA]",
       "role": "[LAVOZIM]"
      },
      {
       "type": "teamMember",
       "name": "[ISM FAMILIYA]",
       "role": "[LAVOZIM]"
      },
      {
       "type": "teamMember",
       "name": "[ISM FAMILIYA]",
       "role": "[LAVOZIM]"
      },
      {
       "type": "teamMember",
       "name": "[ISM FAMILIYA]",
       "role": "[LAVOZIM]"
      }
     ]$t$::jsonb,
     now()),
    (uuidv7(), 'about', 'ru', 'published', 1,
     $t$Учим безопасности Kubernetes на узбекском языке$t$,
     $t$KubeSec.uz — образовательная платформа, созданная DevOps-инженерами с опытом реального production. Наша цель — увеличить число специалистов по безопасности облаков и контейнеров в Узбекистане.$t$,
     $t$[
      {
       "type": "hero",
       "eyebrow": "// о нас",
       "title": "Учим безопасности Kubernetes на узбекском языке",
       "lead": "KubeSec.uz — образовательная платформа, созданная DevOps-инженерами с опытом реального production. Наша цель — увеличить число специалистов по безопасности облаков и контейнеров в Узбекистане."
      },
      {
       "type": "cards",
       "items": [
        {
         "title": "Сначала практика",
         "text": "Каждая тема закрепляется лабораторной в настоящем кластере."
        },
        {
         "title": "На родном языке",
         "text": "Сложные темы объясняются простым узбекским языком."
        },
        {
         "title": "Открытое сообщество",
         "text": "Мы учимся друг у друга на встречах, в CTF и на форуме."
        }
       ]
      },
      {
       "type": "heading",
       "level": 2,
       "text": "Команда"
      },
      {
       "type": "teamMember",
       "name": "[ИМЯ ФАМИЛИЯ]",
       "role": "[ДОЛЖНОСТЬ]"
      },
      {
       "type": "teamMember",
       "name": "[ИМЯ ФАМИЛИЯ]",
       "role": "[ДОЛЖНОСТЬ]"
      },
      {
       "type": "teamMember",
       "name": "[ИМЯ ФАМИЛИЯ]",
       "role": "[ДОЛЖНОСТЬ]"
      },
      {
       "type": "teamMember",
       "name": "[ИМЯ ФАМИЛИЯ]",
       "role": "[ДОЛЖНОСТЬ]"
      }
     ]$t$::jsonb,
     now()),
    (uuidv7(), 'about', 'en', 'published', 1,
     $t$We teach Kubernetes security in Uzbek$t$,
     $t$KubeSec.uz is a learning platform built by DevOps engineers with real production experience. Our goal is to grow the number of cloud and container security specialists in Uzbekistan.$t$,
     $t$[
      {
       "type": "hero",
       "eyebrow": "// about us",
       "title": "We teach Kubernetes security in Uzbek",
       "lead": "KubeSec.uz is a learning platform built by DevOps engineers with real production experience. Our goal is to grow the number of cloud and container security specialists in Uzbekistan."
      },
      {
       "type": "cards",
       "items": [
        {
         "title": "Practice first",
         "text": "Every topic is reinforced with a lab on a real cluster."
        },
        {
         "title": "In your own language",
         "text": "Complex topics are explained in plain Uzbek."
        },
        {
         "title": "Open community",
         "text": "We learn from each other through meetups, CTFs and the forum."
        }
       ]
      },
      {
       "type": "heading",
       "level": 2,
       "text": "Team"
      },
      {
       "type": "teamMember",
       "name": "[FULL NAME]",
       "role": "[JOB TITLE]"
      },
      {
       "type": "teamMember",
       "name": "[FULL NAME]",
       "role": "[JOB TITLE]"
      },
      {
       "type": "teamMember",
       "name": "[FULL NAME]",
       "role": "[JOB TITLE]"
      },
      {
       "type": "teamMember",
       "name": "[FULL NAME]",
       "role": "[JOB TITLE]"
      }
     ]$t$::jsonb,
     now());
