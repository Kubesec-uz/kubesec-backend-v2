# Step 21 contract: content model, reading pages, visual lessons, teacher pages

The lead wrote this before the workers started; the plan is `docs/step21-plan.md`. Workers
build against it. If the code makes a point impossible, the worker says so in its report and
the lead changes this file; a worker does not change the contract alone. Sections for round 2
and 3 workers are completed by the lead from the merged code before those workers start.

Paths are under `/api/v1`. JSON is camelCase, bodies use `deny_unknown_fields`, errors are the
existing problem documents. Languages: `uz` (source and fallback), `ru`, `en`.

## 0. Rules for every worker

- Own worktree under `/home/neo/code/Kubesec/.work/step21/`, own branch `wip/step-21-<name>`.
  Commit there only. No push, no new remotes.
- Commits: author and committer "Axmedov Jaloliddin <axmedovjaloliddin2004@gmail.com>"
  (`GIT_AUTHOR_*`, `GIT_COMMITTER_*`), no Co-Authored-By, no tool or session lines.
- No secrets in a repo; `.env.example` placeholders only. No global installs.
- Lab isolation, auth, TOTP and the firewall are not weakened.
- **Content must be true.** No invented facts, versions, commands, numbers or quotes. A
  technical claim is checked against the official source and the link is kept in the
  content's `sources`. Where unsure: `[TEKSHIRISH]`, listed in the report.
- **Everything written in this step is saved as a draft.** No worker publishes new content.
  The data migration keeps the state today's content has.
- Do not stop or change containers you did not start. Backend tests: own Postgres and Redis
  containers `kubesec-s21-<worker>-pg` / `-redis` on free ports, with
  `KUBESEC_TEST_DATABASE_URL` and `KUBESEC_TEST_REDIS_URL`; remove them when done. Give the
  worktree its own `CARGO_TARGET_DIR` inside the worktree. One cargo build at a time.
- Read `~/.claude/projects/-home-neo-code-Kubesec/memory/kubesec-dev-environment.md` first.
- Done means: tests, lint, typecheck and your browser tests (uz, ru, en) are green and the
  report (15 lines at most) lists commits, decisions, deviations, placeholders, what was not
  tested.

| Worker | Decisions | Migrations |
|---|---|---|
| W1a content-backend | D-240 to D-249 | catalog `0004_content.sql` |
| W3a visual-backend | D-250 to D-254 | catalog `0005_visual.sql`, learning `0003_visual_kind.sql` |
| W4a teacher-backend | D-255 to D-259 | accounts `0005`, classroom `0002`, catalog `0006` if needed |
| W1b editor-frontend | D-19.64 to D-19.68 | - |
| W2 reading-frontend | D-19.69 to D-19.73 | - |
| W3b visual-frontend | D-19.74 to D-19.78 | - |
| W4b teacher-frontend | D-19.79 to D-19.83 | - |

W1a and W3a both touch the catalog crate. W3a keeps its code in files of its own
(`visual.rs`, `adapters/visual*.rs`) and its edits to shared files small. W1a merges first;
W3a rebases. The lead regenerates `api/openapi.json` and `.sqlx/` at merge when needed.

## 1. Blocks (W1a; one set for pages, lessons and docs)

The step 20 block code becomes the one block module. The About page accepts its step 20
types only; lessons and docs accept the "reading" set below. No HTML is stored or accepted.

| type | fields |
|---|---|
| `heading` | `level` 2 or 3, `text` (200), `id` (anchor; made from the text when absent, unique in the document, `^[a-z0-9][a-z0-9-]{0,79}$`; kept once set so links survive edits) |
| `richText` | as step 20 |
| `code` | `language` (from a fixed list: `bash, sh, yaml, json, hcl, dockerfile, go, python, rust, sql, ini, toml, diff, text`), `text` (1..20000, newlines and indentation kept), `filename?` (120) |
| `terminal` | `lines`: list (1..200) of `{kind: "command" \| "output", text (0..2000)}`; `prompt?` (20, default `$`) |
| `callout` | `variant` `note \| warning \| security`, `title?` (120), `nodes` (as `richText.nodes`) |
| `image` | as step 20 |
| `table` | `header`: list (1..12) of `Inline[]`; `rows`: list (1..200) of lists of `Inline[]`, each as long as the header; `caption?` (300) |
| `tabs` | `tabs`: list (2..8) of `{label (60), blocks}`; inner blocks are any reading block except `tabs` |
| `quiz` | `lessonId` (a quiz lesson of the same course) |
| `labLink` | `templateId` (an existing lab template id), `label?` (120) |
| `visual` | `visualId` (a visual lesson) |
| `video` | exactly one of `lectureId` (a live lesson with a recording) or `url` (https; host on the server's allow-list `KUBESEC_CONTENT_VIDEO_HOSTS`, empty by default: then only `lectureId` is accepted) |

Code and terminal text is not folded or trimmed inside lines; control characters other than
newline and tab are removed. References (`lessonId`, `templateId`, `visualId`, `lectureId`,
`mediaId`) are checked to exist when the draft is saved for review or published, not on every
save (a draft may point at something that is created next). Limits: 300 blocks, 400 KiB of
JSON per revision.

Answers to readers add what the page needs and the browser cannot know: `mediaUrl`,
`labLink.title`, `quiz.title`, `visual.slug` + `title`, `video.embedUrl`.

## 2. Revisions (W1a)

`page_revisions` is keyed by slug and stays for pages. Lessons and docs use:

```
catalog.content_revisions
  id uuid pk
  owner_kind text check in ('lesson','doc')
  owner_id   uuid
  locale     text check in ('uz','ru','en')
  state      text check in ('draft','submitted','published','superseded')
  number     int null                     -- 1.. per owner and locale, set on publish
  title text (1..200), summary text (0..600)
  slug  text null                         -- docs only, per language
  blocks jsonb
  meta   jsonb                            -- per-language metadata: goals[], prerequisitesText[]
  search tsvector                         -- published rows
  created_by, created_at, updated_at, updated_by
  submitted_by, submitted_at, review_note text null, returned_by, returned_at
  published_by, published_at
  unique (owner_kind, owner_id, locale) where state in ('draft','submitted')
  unique (owner_kind, owner_id, locale) where state = 'published'
```

- One working copy (draft or submitted) and one published revision per owner and language.
- `draft → submitted` (author submits; the author can no longer edit it) → an administrator
  either publishes it or returns it with a note (`draft` again, `review_note` set). An
  administrator may edit and publish a draft directly. Published and superseded rows are
  final (trigger, as in step 20). Restore copies a revision into the working copy.
- Saving sends `baseUpdatedAt`; a working copy changed by someone else since is 409
  `stale-draft` (two editors now exist).
- Audit in the same transaction: `content.draft_save`, `content.draft_discard`,
  `content.submit`, `content.return`, `content.publish`, `content.restore`,
  `content.import`; target `lesson:<id>:<locale>` or `doc:<id>:<locale>`. Teacher writes are
  audited too (the audit helpers are opened to the route module that needs them, or the
  teacher routes live in the admin crate under a non-admin guard; the worker picks one and
  records it).
- Fallback as in step 19: the asked language if it has a published revision, else Uzbek,
  with `locale` and `localeFallback`. A lesson or docs page is visible to readers only when
  its Uzbek revision is published (and, for a lesson, its course is).

## 3. Lessons (W1a)

- Every lesson gets revisions: title, summary and blocks per language. For `video`, `lab` and
  `quiz` lessons the blocks are the optional text under the player or task; the kind-specific
  data (`media_id`, `lab_template`, `LabBody`, quiz) stays where it is.
- Migration `0004_content.sql`: each existing lesson becomes a published Uzbek revision
  (number 1) with its `DocBlock` body converted (`h2` → `heading` keeping its id, `p` →
  `richText`, `code` → `code` language `text`, `callout` → `callout` variant `note`);
  `lesson_translations` rows become revisions (`reviewed` → published, `draft` → draft).
  The old columns and table stay unread for one step and are named in the decision. Nothing
  changes visually.
- New shared (not per-language) lesson columns: `level` (1..3, null = the course's),
  `prerequisite_lessons uuid[]`, `sources jsonb` (`[{title, url}]`, https, at most 30),
  `related_labs text[]` (lab template ids), `last_checked date`, `tool_versions jsonb`
  (`[{tool, version}]`). Per-language `goals` (list of strings) live in the revision's `meta`.
  Duration, module, order stay as they are.
- `catalog.course_teachers (course_id, user_id, added_by, added_at)`; port
  `CourseTeachers { teaches(user, course), courses_of(user) }` for other modules.

### 3.1 Routes

Administrator (`AdminUser`):

| Route | |
|---|---|
| `GET /admin/content/lessons/{id}` | shared metadata + per-language state `{state: missing\|draft\|submitted\|published, hasWorkingCopy, publishedNumber?, updatedAt?}` |
| `PATCH /admin/content/lessons/{id}/meta` | shared metadata |
| `GET /admin/content/{kind}/{id}/{locale}` | `{working?: Revision, published?: Revision, revisions: [RevisionInfo]}`, `kind` = `lessons` or `docs` |
| `PUT .../draft`, `DELETE .../draft` | `Content + {baseUpdatedAt?}` → `Revision` |
| `POST .../submit`, `POST .../return {note}`, `POST .../publish` | |
| `GET .../revisions/{rev}`, `POST .../revisions/{rev}/restore` | |
| `GET .../export` (`text/markdown`), `POST .../import {source}` | import saves the working copy as a draft, never publishes |
| `GET /admin/content/review` | the submitted working copies, oldest first |
| `GET/PUT /admin/courses/{id}/teachers` | `{userIds}` |

Teacher (`AuthUser` with realm role `teacher`, and `course_teachers` holds them for the
lesson's course; otherwise 404): the same lesson routes under `/teach/content/lessons/…`
without `publish`, `return` and `restore` of someone else's work; plus
`POST /teach/content/courses/{courseId}/lessons` (a new `text` or `visual` lesson, at the end
of a module, not visible to learners until an administrator publishes its Uzbek revision),
`GET /teach/content` (my drafts and their review state, courses I teach), and image upload
`POST /teach/media` with the step 20 limits. A teacher changes shared metadata only while the
lesson has no published revision. Moderators and `content-editor` get 403 everywhere.
Docs are administrators only.

Readers: the existing learner lesson view answers the new blocks (with heading ids), `locale`,
`localeFallback`, `goals`, `level`, `sources`, `relatedLabs` (id + localized title),
`lastChecked`, `toolVersions`, `prerequisites` (id, title, done), and for the course view
`remainingSeconds` (sum of durations of lessons not done; a text lesson without a duration
counts 200 words a minute from its Uzbek text). Resume for text lessons:
`PUT /lessons/{id}/progress` accepts `anchor` (a heading id) and the view returns it.

## 4. Docs (W1a)

```
catalog.doc_nodes   id uuid pk, parent_id null → doc_nodes, kind section|page, position,
                    comment_key text unique,     -- 'group/slug' for migrated pages, else the id
                    created_at
catalog.doc_section_names  (node_id, locale) pk, title, slug     -- sections: not revisioned
catalog.doc_paths   (locale, path) pk, node_id, current bool     -- every path a page ever had
```

- A tree of at most 4 levels. A page's title, summary, slug and blocks are revisions
  (`owner_kind = 'doc'`). A path is the slugs from the root in that language
  (`xavfsizlik/network-policy`); a language without its own slug uses the Uzbek one.
- Publishing or moving writes the new path to `doc_paths` and keeps the old ones with
  `current = false`; a published path is never given to another page.
- Migration: each `doc_groups` row becomes a section, each `docs_pages` row a page with a
  published Uzbek revision (status `published`) or a draft (other statuses); old path
  `group/slug` is kept as the current Uzbek path, so no URL changes. Comments keep working
  through `comment_key` (target `doc:{comment_key}`).
- Readers: `GET /docs` → the tree in the asked language (`[{id, kind, title, path?, children}]`,
  published pages only); `GET /docs/page?path=` → `{id, path, canonicalPath, redirectTo?,
  locale, localeFallback, title, summary, blocks, updatedAt, commentKey, previous?, next?,
  alternates: {uz,ru,en: path}}` (`redirectTo` when the path is an old one; the old
  `GET /docs/{group}/{slug}` stays and answers the same shape);
  `GET /docs/history?path=` → `[{number, publishedAt}]` (no names);
  `GET /docs/search?q=&limit=` → `[{path, title, section, excerpt}]` in the asked language,
  falling back to Uzbek pages that have no revision in it. Search is Postgres full text over
  title, summary and block text of published revisions (`russian` for ru, `english` for en,
  `simple` for uz, plus prefix match on the last word); `q` 2..100 characters; rate limited
  per address.
- Administrator: `GET /admin/content/docs` (whole tree with per-language states),
  `POST /admin/content/docs/nodes {parentId?, kind}`, `PATCH …/nodes/{id}` (move, position),
  `PUT …/nodes/{id}/names/{locale}` (sections), `DELETE …/nodes/{id}` (only a node with no
  published revision and no children), and the revision routes of section 3.1.

## 5. Markdown with front matter (W1a)

One file per content item and language: `---` YAML front matter, then the body. Export then
import gives back the same blocks (tested for every block type).

```markdown
---
kind: lesson            # or doc
course: KSB-101         # lessons: course code; docs: `section: xavfsizlik/tarmoq` (Uzbek path)
module: 2               # module position
slug: network-policy-asoslari
locale: uz
title: …
summary: …
duration: 12m
level: 2
goals: [ …, … ]
sources:
  - {title: "Network Policies", url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/"}
relatedLabs: [netpol-default-deny]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}]
---
## Heading {#anchor}
Paragraph with **bold**, _italic_, `code`, [link](https://…).
- list
```yaml title="policy.yaml"
…
```
```terminal
$ kubectl get pods
NAME …
```
> [!WARNING] Title
> text
| a | b |
|---|---|
![alt](media:<uuid> "caption")
::lab{id=netpol-default-deny label="…"}
::visual{id=<uuid>}   ::quiz{lesson=<uuid>}   ::video{lecture=<uuid>}
:::tabs
@tab Label
…
:::
```

Raw HTML in the source is kept as text. Unknown directives are an import error with the line
number. A Markdown parser crate may be added to the workspace if `cargo deny` stays green.

`core-api content import <dir> [--dry-run]` reads a tree of such files (the layout of
`content/` in this repo: `content/lessons/<course-code>/<nn>-<slug>.<locale>.md`,
`content/courses/<course-code>.yaml` with the course and module titles and the course summary
per language,
`content/docs/...`) and saves every file as a **draft** working copy; it creates a missing
course (status `draft`), module or lesson, never publishes, never overwrites a working copy
that someone edited after the last import (reports it instead), and is safe to run twice.

## 6. Visual lessons (W3a)

A visual lesson is data. One document holds the scene and the steps with the texts of all
three languages, so a step and its picture cannot drift apart between languages.

```
catalog.visual_lessons    id uuid pk, slug unique, created_by, created_at
catalog.visual_revisions  id, visual_id, state draft|submitted|published|superseded, number,
                          data jsonb, created_by, updated_at, submitted_*, review_note,
                          published_by, published_at          -- same rules as section 2
```

`data` (JSON Schema in `api/visual-lesson.schema.json`, served at
`GET /admin/visual-lessons/schema`, checked on every save):

```
title, summary: {uz, ru?, en?}
duration: minutes, level 1..3
goals: [{uz, ru?, en?}]                       (at most 8)
sources: [{title, url}]   lastChecked   toolVersions: [{tool, version}]
labTemplate?: lab template id                 (the lab offered on the last step)
scene:
  grid: {cols 4..24, rows 4..24}
  groups: [{id, kind: namespace|node|cluster|zone, label: L, x, y, w, h}]
  nodes:  [{id, kind: pod|service|namespace|node|internet|user|file|process|database|dns|
            ingress|policy|secret|configmap|serviceaccount|role|volume,
            label: L, x, y, group?}]
  links:  [{id, from, to, label?: L}]
steps: 2..20 of
  {id, title: L, text: L (rich text nodes per language), description: L (what the picture
   shows, for screen readers; required in every language the step has),
   points?: [L], code?: {language, text},
   links: {<linkId>: ok|blocked|warning|hidden}, nodes: {<nodeId>: normal|highlight|dim|hidden},
   walls?: [<groupId>]}                       (a policy wall drawn around a group)
```

`L` = `{uz, ru?, en?}` (text 1..200 unless said). Ids `^[a-z][a-z0-9-]{0,39}$`, unique;
links name existing nodes; a step names existing links, nodes and groups; coordinates inside
the grid. A language counts as present when every `L` in the document has it; the editor
shows which are missing; readers get the asked language when present, else Uzbek, with
`locale` and `localeFallback`.

Routes. Administrator: `GET/POST /admin/visual-lessons`, `GET /admin/visual-lessons/{id}`,
`PUT/DELETE …/draft` (`{data, baseUpdatedAt?}`), `POST …/submit|return|publish`,
`GET …/revisions/{rev}`, `POST …/revisions/{rev}/restore`, `POST /admin/visual-lessons/validate`
(`{data}` → errors with JSON pointers), `GET …/export` and `POST /admin/visual-lessons/import`
(JSON or YAML of `data` + slug; import saves a draft). Audit actions `visual.create`,
`visual.draft_save`, `visual.draft_discard`, `visual.submit`, `visual.return`,
`visual.publish`, `visual.restore`, `visual.import`. Teacher routes follow section 3.1's rule
and are added by W4a.
Readers: `GET /visual-lessons/{slug}` → the published document resolved to one language
(`{slug, locale, localeFallback, title, summary, duration, level, goals, sources, scene, steps,
labTemplate?: {id, title}}`); no auth for a visual lesson embedded in a published public docs
page or free lesson, otherwise the lesson's own access rule applies through the lesson view.

Lesson kind `visual`: `catalog.lessons.kind` and `learning.lesson_progress.lesson_kind` accept
it (`0005_visual.sql`, learning `0003_visual_kind.sql`); a visual lesson row carries
`visual_id`; completion is reported by the client on the last step, like a text lesson; the
lesson view answers `visual: {slug}`.

Seeds: the NetworkPolicy lesson of the design board
(`/home/neo/code/Kubesec/.work/design-v2.4/kubesec-ui-design-v2.4/design/source/VisualLesson.dc.html`)
in the new format in `content/visual/network-policy.yaml`, Uzbek text as on the board,
ru and en added, every statement checked against kubernetes.io, saved by the importer as a
**draft** like all content of this step. The renderer and three more drafts are W3b's.

## 7. Round 2 and 3 (outline; completed by the lead before those workers start)

- **W1b** shared block editor package used by admin and web; admin lesson editor (language
  tabs, metadata, preview, history, submit/return/publish, import/export), docs tree and page
  editor, review queue, course teachers.
- **W2** lesson and docs pages from the Docs and Lesson boards: left navigation, reading
  column of 65–75 characters, right outline with scroll tracking, copy buttons, progress,
  previous/next, language switcher with per-language docs paths, search page, history,
  redirects from old paths, print styles, resume, time left.
- **W3b** one isometric SVG renderer (lesson page, editor preview, embeds), keyboard and
  reduced motion, admin editor with grid, links, step timeline, undo/redo; the NetworkPolicy
  lesson and three drafts (RBAC, Service → Pod traffic, Pod Security admission).
- **W4a/W4b** teacher home, class page additions, editor in the teacher area, public teacher
  profile.
- **W6** repo docs, written from the merged code.
