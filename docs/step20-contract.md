# Step 20 contract: pricing notice, editable pages, CTF

The lead wrote this before the workers started. Workers build against it. If the code makes a
point impossible, the worker says so in its report and the lead changes this file; a worker
does not change the contract alone.

All paths below are under `/api/v1`. JSON is camelCase, request bodies use
`deny_unknown_fields`, errors are the existing problem documents. Languages are `uz`
(source and fallback), `ru`, `en`.

## 0. Rules for every worker

- Own worktree, own branch `wip/step-20-<name>`. Commit there only. No push, no new remotes.
- Commits: author and committer copied from the repo's last commit (`GIT_AUTHOR_*`,
  `GIT_COMMITTER_*`), no Co-Authored-By and no tool or session lines.
- No secrets in a repo; `.env.example` gets placeholders only. No global installs.
- Lab isolation, auth, TOTP and the firewall are not weakened.
- No invented facts or content: where real text is missing use `[MATN]`, `[SANA]`, `[ISM]`
  and list every placeholder in the report.
- Do not stop or change containers you did not start (`kubesec-deploy-*`, `orthomarket-*`,
  `media-service-*`, `ms-*`, the kind node). Backend tests: start your own Postgres and Redis
  containers named `kubesec-s20-<worker>-pg` / `-redis` on free ports and set
  `KUBESEC_TEST_DATABASE_URL` and `KUBESEC_TEST_REDIS_URL`; `scripts/test.sh` then leaves
  the shared containers alone. Remove your containers when done.
- Read `~/.claude/projects/-home-neo-code-Kubesec/memory/kubesec-dev-environment.md` first
  (Podman, sqlx prepare, toolchain paths).
- Done means: unit and integration tests, lint, typecheck and your browser tests (uz, ru, en)
  are green, and the report (15 lines at most) lists commits, decisions, placeholders and
  anything not tested.

Numbers reserved (the numbers in STEP20.md were already taken):

| Worker | Decisions | Migrations |
|---|---|---|
| W1 pricing (frontend) | D-19.54 | - |
| W2 about-backend | D-227 to D-229 | catalog `0003_pages.sql` |
| W3 about-frontend | D-19.55 to D-19.57 | - |
| W4a ctf-backend | D-230 to D-239 | new crate `ctf` `0001_init.sql`, labs `0007_ctf_purpose.sql`, gamification `0002_ctf.sql` if needed |
| W4b ctf-frontend | D-19.58 to D-19.63 | - |

Both backend branches touch `bins/core-api/src/app.rs`, the admin router, `api/openapi.json`
and `.sqlx/`. Keep those edits small; the lead regenerates the generated files at merge.

## 1. Pricing (W1)

Frontend only, no API. `/[locale]/pricing` shows the notice while `billingEnabled()` is
false; the old page stays behind the flag.

## 2. Editable pages (W2 backend, W3 frontend)

Only `about` is in scope. The model is general: a page is a slug, so Terms, Privacy and
Contact can be added later with a seed row and a route.

### 2.1 Why not the step-19 translation tables

D-210 to D-214 keep Uzbek in the entity row and ru/en in `*_translations` with
`draft|reviewed`. That has no drafts for Uzbek and no revisions, and step 20 needs both for
every language. Pages therefore keep all three languages as revisions in one table. What is
kept from step 19: Uzbek is the fallback, the fallback is for the whole page (never per
field), and answers carry `locale` and `localeFallback`. Record this as D-227.

### 2.2 Tables (schema `catalog`, migration `0003_pages.sql`)

```
catalog.pages
  slug        text primary key  check (slug ~ '^[a-z][a-z0-9-]{1,40}$')
  created_at  timestamptz

catalog.page_revisions
  id            uuid primary key
  slug          text references catalog.pages
  locale        text check (locale in ('uz','ru','en'))
  state         text check (state in ('draft','published','superseded'))
  number        int            -- 1.. per (slug, locale); null while draft
  title         text           -- 1..200
  description   text           -- 0..300, the meta description
  blocks        jsonb
  created_by    uuid, created_at, updated_at
  published_by  uuid null, published_at timestamptz null
  unique (slug, locale) where state = 'draft'
  unique (slug, locale) where state = 'published'
  unique (slug, locale, number)

catalog.media
  id uuid primary key, content_type text, size_bytes int, width int, height int,
  object_key text unique, sha256 text, created_by uuid, created_at timestamptz
```

At most one draft and one published revision per (slug, locale). Publishing turns the draft
into `published` with the next number and the old published one into `superseded`.
Revisions are never deleted or edited after publishing.

### 2.3 Blocks

`blocks` is a list (at most 200) of objects tagged by `type`. No HTML is stored or accepted
anywhere; text is always rendered as text.

| type | fields |
|---|---|
| `hero` | `eyebrow?` (80), `title` (200), `lead?` (600) |
| `heading` | `level` 2 or 3, `text` (200) |
| `richText` | `nodes`: list (100) of `{kind:"p", content: Inline[]}` or `{kind:"ul"|"ol", items: Inline[][]}` |
| `image` | `mediaId` uuid, `alt` (1..300, required), `caption?` (300) |
| `teamMember` | `name` (120), `role` (160), `bio?` (1000), `photoMediaId?`, `photoAlt?` (required when there is a photo), `links?`: list (5) of `{label, href}` |
| `cards` | `title?` (200), `items`: list (1..12) of `{title (120), text (600)}` |
| `stats` | `items`: list (1..6) of `{value (20), label (80)}` |
| `cta` | `title` (200), `text?` (600), `buttonLabel` (60), `href` |

`Inline` is a string or `{text, bold?, italic?, code?, href?}` (text 1..2000). This is the
"safe subset": bold, italic, inline code, links, lists. Server rules: unknown fields and
unknown types are rejected (422 with the JSON pointer); every `href` passes the existing
`is_safe_href` (http, https, mailto, `#`, site paths); control characters are removed;
strings are trimmed; `mediaId` must exist. A `javascript:` link, a `style` field or an
`iframe` block is a 422, never stored. An empty page cannot be published.

`alt` lives inside the language's own blocks, so it is required per language.

### 2.4 Admin API (admin crate, `AdminUser` only: no moderator, teacher or content-editor)

| Route | Body / answer | Audit action |
|---|---|---|
| `GET /admin/pages` | `[{slug, locales: {uz,ru,en: {state: "missing"\|"draft"\|"published", hasDraft, publishedNumber?, publishedAt?}}}]` | - |
| `GET /admin/pages/{slug}/{locale}` | `{slug, locale, draft?: PageContent, published?: PageRevision, revisions: [RevisionInfo]}` | - |
| `PUT /admin/pages/{slug}/{locale}/draft` | `PageContent` → `PageRevision` | `page.draft_save` |
| `DELETE /admin/pages/{slug}/{locale}/draft` | 204 | `page.draft_discard` |
| `POST /admin/pages/{slug}/{locale}/publish` | `{}` → `PageRevision` (409 `no-draft` without a draft) | `page.publish` |
| `GET /admin/pages/{slug}/{locale}/revisions/{id}` | `PageRevision` | - |
| `POST /admin/pages/{slug}/{locale}/revisions/{id}/restore` | copies that revision into the draft → `PageRevision`; publishing is a separate step | `page.restore` |
| `POST /admin/media` | raw body, `Content-Type: image/png\|image/jpeg\|image/webp` → `Media` | `media.upload` |

`PageContent = {title, description, blocks}`.
`PageRevision = PageContent + {id, state, number?, createdAt, updatedAt, publishedAt?, publishedBy?}`.
`RevisionInfo = {id, number, state, publishedAt, publishedBy}` (published and superseded,
newest first). `Media = {id, url, contentType, sizeBytes, width, height}`.
Audit target: `page:<slug>:<locale>`; details carry the revision id and number.

### 2.5 Public API

- `GET /pages/{slug}` with the usual request locale →
  `{slug, locale, localeFallback, title, description, blocks, publishedAt}`. The page in the
  asked language if it has a published revision, else the Uzbek one with
  `localeFallback: true`, else 404. Media ids in blocks are answered with `url` next to
  `mediaId` / `photoMediaId` (`mediaUrl`, `photoUrl`).
- `GET /media/{id}` → the bytes, `Cache-Control: public, max-age=31536000, immutable`,
  `X-Content-Type-Options: nosniff`, the stored content type. No auth.

### 2.6 Storage and limits (D-228)

There was no upload path before this step (only certificate PDFs). W2 adds
`platform::objects`:

```rust
#[async_trait] pub trait ObjectStore: Send + Sync {
    async fn put(&self, key: &str, content_type: &str, bytes: Bytes) -> Result<(), ObjectError>;
    async fn get(&self, key: &str) -> Result<Option<Object>, ObjectError>;   // Object { content_type, bytes }
    async fn delete(&self, key: &str) -> Result<(), ObjectError>;
}
```

with an S3 implementation on the existing `S3Config` bucket (key prefix `media/`) and an
in-memory one for tests. W4a reuses this trait for attachments (prefix `ctf/`); W4a builds
attachments last, after rebasing on a `main` that holds W2.

Images: PNG, JPEG, WebP only (no SVG, no GIF); at most 2 MiB; at most 4000 px a side. The
type is decided from the file's magic bytes, not from the header; a mismatch is 415. The
upload route gets its own body limit; the global 1 MiB limit stays. With storage off the
upload answers 503 `storage-off`; the rest of the feature works without images.

### 2.7 Cache (D-229)

The web app has no data cache and the admin app cannot revalidate the web app. The cache is
therefore in core-api: the answer of `GET /pages/{slug}` per locale is kept in Redis
(`<prefix>:pages:<slug>:<locale>`, TTL 60 s as a safety net). Publish deletes the three
locale keys of the slug right after its transaction commits, so the next request shows the
new page. The web page stays server-rendered and reads the API on every request.

### 2.8 Seed

Migration or start-up seed inserts `about` with one published revision per language whose
blocks reproduce today's page text from `kubesec-frontend/apps/web/messages/{uz,ru,en}.json`
key `about` (eyebrow, title, lead → `hero`; values → `cards`; team → `heading` +
`teamMember` placeholders as they are today). Nothing may change visually. The contact
section (form, contact placeholders from `lib/content/contact.ts`) is not content; it stays
a fixed part of the route below the blocks.

### 2.9 Frontend (W3)

- `packages/ui`: `PageBlocks` renderer for the block list, used by web and by the admin
  preview.
- web `/[locale]/about`: reads `GET /pages/about`; shows the fallback notice the other
  step-19 pages use when `localeFallback` is true; title and description go to metadata.
  If the API has no page, the route keeps rendering from messages (so an empty database
  still shows the page).
- admin `(panel)/content/pages`: list with a state badge per language (missing languages
  are visible), and `pages/[slug]/[locale]`: block-by-block editor (add, remove, move up or
  down, per-type form; rich text toolbar for bold, italic, code, link, lists), image upload
  with required alt, Save draft, Preview (same renderer), Publish (confirm), history list
  with View and Restore. All admin texts in uz/ru/en.
- Fixture API handlers for every route above, including the binary media routes.
- Tests: editor in uz/ru/en; public page before and after publish; 390 px no overflow; axe.

## 3. CTF (W4a backend, W4b frontend)

### 3.1 What exists and what happens to it

Before this step: `/ctf` shows the general KUBE leaderboard (real); the "competitions" tab,
the active competition card and the counters are mock or "not available"; the `/play` hero
card is placeholder data; `first-flag` is seeded but never awarded; `community.events.kind`
allows `ctf` as a calendar card; `ctfRank` is always null. There is no engine.

After: a new module `ctf` (crate `crates/ctf`, schema `ctf`). The KUBE leaderboard stays.
The competitions tab lists real events. Mock CTF data is removed. `first-flag` is awarded on
a learner's first solve. `ctfRank` stays null (no global CTF ranking in this step).
Community calendar events of kind `ctf` are not linked.

Learners reach challenges only through an event; there is no always-open arena in this step.

### 3.2 Tables (schema `ctf`)

```
challenges        id uuid, slug unique, kind static|instance, category, difficulty easy|medium|hard|insane,
                  status draft|published|archived, author text, tags text[],
                  title, description jsonb (Uzbek, richText nodes as in 2.3),
                  scoring static|dynamic, points int, min_points int, decay int,
                  flag_kind static|regex|dynamic, flag_hash text null, flag_regex_sealed bytea null,
                  flag_case_sensitive bool, flag_trim bool,
                  template_id text null (lab template, required for kind instance),
                  created_by, created_at, updated_at
challenge_translations  (challenge_id, locale ru|en) pk, title, description jsonb, updated_at
hints             id, challenge_id, position, cost int >= 0, unlock_after_minutes int null,
                  body (uz), body_ru null, body_en null
attachments       id, challenge_id, name, content_type, size_bytes, object_key, sha256
events            id, slug unique, title, title_ru null, title_en null, description jsonb null,
                  starts_at, ends_at, freeze_at null (all timestamptz, UTC),
                  access everyone|class|invite, class_id uuid null, invite_code_hash text null,
                  mode solo|teams, max_team_size int null,
                  published_at null, writeups_open bool, created_by, ...
event_challenges  (event_id, challenge_id) pk, position, hidden bool
event_hints       extra hints added while an event runs: id, event_id, challenge_id, ... as hints
participants      (event_id, user_id) pk, team_id null, joined_at, disqualified_at null, disqualified_reason
teams             id, event_id, name, join_code, captain_id, disqualified_at null; unique (event_id, name)
dynamic_flags     (challenge_id, user_id) pk, flag_hash, issued_at          -- for leak detection
submissions       id, event_id, challenge_id, user_id, team_id null, correct bool,
                  submitted_hash text, submitted_len int, created_at        -- never the plain value
solves            (event_id, challenge_id, scorer_id) pk  -- scorer = team id or user id
                  user_id, solved_at, first_blood bool, points_at_solve int
hint_unlocks      (event_id, hint_id, scorer_id) pk, user_id, cost, unlocked_at
incidents         id, event_id, kind shared_flag|wrong_burst, user_id, other_user_id null,
                  challenge_id null, details jsonb, created_at
```

Categories: `web, crypto, forensics, pwn, reverse, osint, k8s, linux, misc`.

Per-language text follows step 19 here (the model fits): Uzbek in the row, ru/en in
`challenge_translations`, whole-entity fallback, `locale` + `localeFallback` in answers.

### 3.3 Flags (D-230)

- Key: `KUBESEC_CTF_FLAG_KEY` (32 random bytes, hex or base64; `.env.example` placeholder).
  Without it CTF routes that need flags answer 503 `ctf-off`; nothing falls back to a
  built-in key.
- Normalise before hashing: trim when `flag_trim`, lowercase when not
  `flag_case_sensitive`.
- **static**: stored as `hmac-sha256(key, "static" | challenge_id | normalised flag)`, hex.
  A keyed hash, so a leaked database does not allow offline guessing of short flags.
- **dynamic** (default for `instance`): `KUBESEC{<32 hex>}` where the hex is the first 16
  bytes of `hmac-sha256(key, "dynamic" | challenge_id | user_id)` (team events: the user id,
  each member has their own). Never stored in plain; its hash goes to `dynamic_flags` when
  first issued.
- **regex**: a pattern cannot be hashed. It is stored sealed with the existing
  `SecretSealer` (context `ctf-flag-regex:<challenge_id>`), anchored on both ends, size
  limited, and never returned by any route. Without `KUBESEC_SEALER_KEY` regex flags are
  refused (422). This is the one exception to "hashed" and is recorded as such.
- Comparison is constant time (`subtle`) on the fixed-length hashes. HMAC comes from
  `aws-lc-rs`, already in the workspace; no new crate.
- No route sends a flag, hash or pattern to the browser. Admin answers carry `flagKind`
  and `flagSet: true|false` only. The plain flag is accepted on create/update and dropped
  after hashing.
- A submission that matches another participant's `dynamic_flags` hash is answered exactly
  like any wrong flag and creates a `shared_flag` incident naming both users.

### 3.4 Submissions and limits

`POST /ctf/events/{slug}/challenges/{id}/submit {flag}` → `{correct, pointsAwarded?, firstBlood?}`.
Wrong answers are always `{correct:false}` with no other information. Limits in Redis
(sliding window like the live chat one, moved or copied into the ctf crate): 10 a minute per
user over all challenges, 5 a minute per user and challenge; over the limit: 429
`rate-limited` with `Retry-After`, the try is not evaluated. 15 wrong flags in 5 minutes by
one user creates one `wrong_burst` incident. A flag longer than 512 characters is 422.
Solving is refused (409) before start, after end, for a hidden challenge, a disqualified
participant, or an already solved challenge.

### 3.5 Scoring

- static: `points`.
- dynamic (the usual CTF curve): `value = max(min_points, ceil((min_points - points) / decay² × solves² + points))`
  where `solves` counts earlier solves in this event. The scoreboard recomputes every
  solver's value from the current solve count; `points_at_solve` is what KUBE gets.
- Hint costs are subtracted from the event score only.
- Score order: points desc, then earlier last solve. First blood: the first solve of a
  challenge in an event.
- Gamification: outbox event `ctf.solved {eventId, challengeId, userId, points}`;
  `PointsConsumer` credits KUBE to the submitting user (the ledger takes one positive row
  per source event, so team mates are not credited and a disqualification does not take
  KUBE back; both are recorded as a decision) and awards `first-flag` on the first solve.

### 3.6 Events

State is derived, not stored: `draft` (not published), `scheduled` (published, before
start), `running`, `frozen` (from `freeze_at` to the end), `finished`. Times are stored in
UTC and shown in Asia/Tashkent.

Before start a learner sees title, times and rules only: no challenge names, no counts.
After the end submitting stops; challenge texts stay readable to participants;
`writeups_open` is a switch the admin sets.

Joining: `everyone` (any signed-in user with a confirmed e-mail), `class` (member of
`class_id` through `ClassroomQueries`), `invite` (code checked against its keyed hash;
wrong codes are rate limited like class codes). Teams: create (gets a join code) or join by
code until `max_team_size`; a team cannot change after its first solve.

### 3.7 Learner API (ctf crate; `AuthUser`)

| Route | Answer |
|---|---|
| `GET /ctf/events` | `[{slug, title, state, startsAt, endsAt, freezeAt?, mode, access, joined, participants}]` (published only) |
| `GET /ctf/events/{slug}` | event + `me: {joined, team?, disqualified}`; challenges only when running or later and joined: `[{id, title, category, difficulty, kind, value, solves, solvedByMe, tags}]` |
| `POST /ctf/events/{slug}/join` | `{inviteCode?}` |
| `POST /ctf/events/{slug}/teams`, `POST .../teams/join` | `{name}` / `{code}` |
| `GET /ctf/events/{slug}/challenges/{id}` | description, attachments `[{id,name,sizeBytes}]`, hints `[{id, cost, locked, availableAt?, body?}]`, `instance?` |
| `POST .../challenges/{id}/hints/{hintId}/unlock` | the hint body |
| `GET .../challenges/{id}/attachments/{attId}` | the file (participant, event running or later) |
| `POST .../challenges/{id}/instance` | starts the lab session → `{sessionId}`; then the normal lab session routes |
| `POST .../challenges/{id}/submit` | see 3.4 |
| `GET /ctf/events/{slug}/scoreboard` | `{frozen, frozenAt?, rows: [{rank, name, kind user\|team, points, solves, lastSolveAt, firstBloods}]}`; learners get the board as it was at `freeze_at` while frozen or finished-and-not-revealed |
| `GET /ctf/events/{slug}/stream` | SSE nudges (`scoreboard`, `event`) from Redis `<prefix>:ctf:event:<id>`; the client then re-reads. Same pattern as lab session events (nudge after commit, re-read from the database), proxied by a web route with the token |

### 3.8 Instance challenges and labs (D-231)

- labs migration `0007_ctf_purpose.sql` adds purpose `ctf`.
- labs gets a public port (trait, like `LabsAdmin`) to queue a session for a user with
  purpose `ctf` and extra seed values, and to read its state. The session goes through the
  same queue, orchestrator, driver, network policy, quotas (one live session per user,
  daily minutes, template time limit) as any learner session. Nothing is skipped.
- The dynamic flag is given to the session as a seed value named `flag`, so the template
  places it like its other seeds. Templates used for CTF must reference `{{flag}}` (or the
  existing seed syntax); the import check says so.
- Tests run on the fake driver. What only the real cluster shows (the flag really inside
  the pod, isolation between two players' instances) is listed in the report.

### 3.9 Admin API (admin crate, `AdminUser`; ctf crate exposes a `CtfAdmin` port)

Challenges: `GET/POST /admin/ctf/challenges`, `GET/PATCH /admin/ctf/challenges/{id}`,
`PUT .../translations/{locale}`, `PUT .../hints` (whole list), `POST .../attachments` (raw
body, at most 20 MiB, name in `?name=`), `DELETE .../attachments/{attId}`,
`POST .../status {status}`, `GET .../preview?locale=` (what a learner would get),
`POST /admin/ctf/challenges/import {source}` (YAML), `POST .../import/validate`,
`GET /admin/ctf/challenges/{id}/export` (YAML), `GET /admin/ctf/challenge-schema`.

Events: `GET/POST /admin/ctf/events`, `GET/PATCH /admin/ctf/events/{id}`,
`PUT .../challenges` (ordered ids), `POST .../publish`, `POST .../unpublish` (draft again,
only before start), `POST .../invite-code` (new code, shown once),
`GET .../monitor` → `{state, participants, instancesStarted, challenges: [{id, title, solves, wrong, wrongRate, hidden}], recentSubmissions: [{at, user, challenge, correct}], incidents: [...]}`,
`GET .../scoreboard` (never frozen), `GET .../submissions?cursor=` (admin only),
actions `POST .../challenges/{cid}/hide {hidden}`, `POST .../challenges/{cid}/hints`,
`POST .../extend {endsAt}`, `POST .../disqualify {userId|teamId, reason}`,
`POST .../reinstate`, `POST .../writeups {open}`.

Every write is audited in its transaction. Actions (they must match `^[a-z]+\.[a-z_]+$`):
`ctf.challenge_create`, `ctf.challenge_update`, `ctf.challenge_status`, `ctf.challenge_import`,
`ctf.attachment_add`, `ctf.attachment_remove`, `ctf.event_create`, `ctf.event_update`,
`ctf.event_publish`, `ctf.event_unpublish`, `ctf.event_extend`, `ctf.event_invite`,
`ctf.challenge_hide`, `ctf.hint_add`, `ctf.disqualify`, `ctf.reinstate`, `ctf.writeups`.
Audit details never contain a flag.

### 3.10 YAML (D-232)

One challenge per document; JSON Schema in `api/ctf-challenge.schema.json`, served by
`/admin/ctf/challenge-schema`, validated like lab templates. The flag is
`flag: {kind, value}` on import (hashed at once) or `flag: {kind, hash}`; export always
writes `hash` (static), nothing for dynamic, and for regex the sealed value as
`sealed: <base64>`. An exported file imports back only on a server with the same keys; the
report says so. Attachments are not in the YAML (names and sha256 only).

### 3.11 Frontend (W4b)

- web: `/[locale]/ctf/competitions` lists events (real data, mock removed);
  `/[locale]/ctf/[event]` (slug `competitions` is reserved) shows the event, join form,
  team form, challenge board, challenge dialog or page with hints, attachments, instance
  start, flag form, and the live scoreboard (EventSource, no reload). The `/play` hero card
  shows the next real event or nothing.
- admin: `(panel)/ctf/challenges` (list, editor with language tabs, hints, attachments,
  flag settings, scoring, status, preview as learner, import/export) and
  `(panel)/ctf/events` (list, editor, challenge picker, publish, monitor view with the
  actions, full scoreboard, submission log). Times entered and shown in Asia/Tashkent.
- uz/ru/en for every text; fixture API handlers; tests as STEP20.md lists them.
