# Content model

How lesson texts, docs pages, editable pages and visual lessons are stored, reviewed and
published. All of it is in the `catalog` crate. Decisions: D-227 to D-229 (pages, step 20),
D-240 to D-254 (step 21). Routes are under `/api/v1`.

## Blocks

A text is a list of blocks, each a JSON object tagged by `type`. One module defines them all:
`crates/catalog/src/blocks.rs` (D-241). No field holds HTML and nothing unescapes text: `<script>`
in a title is stored and answered as those characters.

| Set | Accepted by | Types |
|---|---|---|
| Page set | Editable pages (`clean_page`) | `hero`, `heading`, `richText`, `image`, `teamMember`, `cards`, `stats`, `cta` |
| Reading set | Lessons and docs pages (`clean_content`) | `heading` (with `id`), `richText`, `image`, `code`, `terminal`, `callout` (`note`, `warning`, `security`), `table`, `tabs`, `quiz`, `labLink`, `visual`, `video` |

- `richText` holds paragraphs and lists; inline text can be bold, italic, code or a link. Every
  link passes `is_safe_href`.
- A heading without an `id` gets one from its text; ids are unique in a text.
- `code` takes a language from a fixed list (`bash`, `sh`, `yaml`, `json`, `hcl`, `dockerfile`,
  `go`, `python`, `rust`, `sql`, `ini`, `toml`, `diff`, `text`).
- Limits of a reading text: 300 blocks, 400 KiB, 2 to 8 tabs, no tabs inside tabs.
- A save answers 422 with one entry per problem; `errors[].field` is the JSON pointer of the
  value (`/blocks/2/href`).
- What a block points at (an image, a quiz of the same course, a lab template, a visual lesson, a
  recording) is checked when the text is submitted or published, not on every draft save.
- A `video` block names a live lesson with a recording (`lectureId`), or a `url` whose host is in
  `KUBESEC_CONTENT_VIDEO_HOSTS` (empty by default, so only recordings work; D-249).
- Readers get what the browser cannot know next to the ids: `mediaUrl`, `labLink.title`,
  `quiz.title`, `visual.slug` and `title`, `video.embedUrl`.

Images are uploaded with `POST /admin/media` (teachers: `POST /teach/media`) and served by
`GET /media/{id}`. Limits and headers: [security.md](security.md).

## Revisions and states

Every language of a text, Uzbek included, is a row of its own with a state. A reader gets the
published row in the asked language, else the Uzbek one ([i18n.md](i18n.md)).

| Table | Holds | States |
|---|---|---|
| `catalog.page_revisions` | Editable pages, keyed by (slug, locale) | `draft`, `published`, `superseded` |
| `catalog.content_revisions` | Lesson texts and docs pages, keyed by (`owner_kind` `lesson` or `doc`, `owner_id`, locale) | `draft`, `submitted`, `published`, `superseded` |
| `catalog.visual_revisions` | Visual lessons, one document for all languages | `draft`, `submitted`, `published`, `superseded` |

```mermaid
stateDiagram-v2
    [*] --> draft: save, import or restore
    draft --> draft: save
    draft --> submitted: submit for review
    submitted --> draft: an administrator returns it with a note
    submitted --> submitted: an administrator saves it
    draft --> published: an administrator publishes
    submitted --> published: an administrator publishes
    published --> superseded: a newer revision is published
    draft --> [*]: discard
    superseded --> [*]
```

- There is at most one working copy (`draft` or `submitted`) and one `published` row per owner
  and language. Unique indexes enforce it (`0004_content.sql`).
- Publishing gives the working copy the next number (1, 2, …) and makes the old published row
  `superseded`. A trigger refuses every other change and every delete of a published or
  superseded row, whoever asks.
- Restore copies an old revision into the working copy as a draft. Publishing stays its own step.
- A save sends `baseUpdatedAt`, the `updatedAt` of the working copy the editor was opened on, or
  nothing when there was none. When the working copy is another one by then, the answer is 409
  `stale-draft` (D-242, D-260). Importing one text's file replaces the working copy.
- Pages have no `submitted` state: only administrators edit them.
- Every write commits together with its audit entry (`content.draft_save`, `content.submit`,
  `content.return`, `content.publish`, `content.restore`, `content.import` and others; `page.*`
  and `visual.*` for the other two tables).

## Lessons

A lesson (`catalog.lessons`) has a kind: `video`, `text`, `lab`, `quiz` or `visual`. Its title,
summary and blocks are revisions in `content_revisions`. For a `video`, `lab` or `quiz` lesson
the blocks are the optional text under the player or task; the kind's own data stays in the
lesson row.

- **Shared metadata** (not per language): `level` (1 to 3), prerequisite lessons, `sources`
  (title and https URL), `relatedLabs` (lab template ids), `lastChecked`, `toolVersions`,
  duration. Per-language `goals` and `shortTitle` are in the revision's `meta`.
- **Visibility.** Readers see a lesson only when its Uzbek revision is published and its course
  is (D-240).
- **Reading position.** `PUT /lessons/{id}/progress` takes `anchor`, a heading id, and the
  lesson view returns it while the published text still has that heading (D-245).
- **Time left.** The course view's `remainingSeconds` sums the lessons not done: the lesson's
  duration, or for a text lesson without one its Uzbek words at 200 a minute (D-245).
- **The older course editor** (`POST`/`PATCH /admin/.../lessons`) still works and publishes at
  once: what it saves becomes the next published Uzbek revision (D-240).
- The columns the text lived in before step 21 (`lessons.title`, `lessons.body` of text lessons,
  and their `lesson_translations` counterparts) are no longer read and stay for one step.
  `catalog.migrate_legacy_content()` copied them into revisions.

## Teachers and review

`catalog.course_teachers` says who teaches a course (`GET`/`PUT /admin/courses/{id}/teachers`).
The teacher routes are `/teach/...` and need the realm role `teacher`; an administrator without
that role gets 403. A lesson of a course the caller does not teach is 404 (D-242).

| Who | May |
|---|---|
| Teacher | Add a `text` or `visual` lesson to a course they teach; save, discard and submit a draft; import and export Markdown; upload images; restore a revision they wrote; change shared metadata while the lesson's Uzbek text is not published |
| Teacher, on a submitted copy | Nothing: save, discard and submit answer 409 `submitted` |
| Administrator | Everything a teacher may, on any lesson; edit a submitted copy (it stays submitted); return it with a note; publish, with or without a submit |

`GET /admin/content/review` lists the submitted texts, oldest first; submitted visual lessons
are in `GET /admin/visual-lessons/review` (D-253). Docs pages are for administrators only.
`moderator` and `content-editor` open none of these routes.

## Docs

The docs are a tree (`catalog.doc_nodes`) of sections and pages, at most 4 levels deep; only
sections have children (D-243).

- A section's name and slug per language are in `catalog.doc_section_names` and are not
  revisioned. A page's title, summary, slug and blocks are revisions (`owner_kind = 'doc'`).
- **Paths.** A page's address in a language is the slugs from the root: each section's slug in
  that language, else its Uzbek one; then the page's published slug in that language, else
  Uzbek. `catalog.doc_paths` keeps every address a page ever had; the old ones stay with
  `current = false` and are never given to another page (409 `path-taken`).
- `GET /docs/page?path=` answers the page and sets `redirectTo` when the address is not the
  current one in the asked language. The server sends no HTTP redirect.
- `GET /docs` answers the tree, `GET /docs/history?path=` the published revisions,
  `GET /docs/search?q=` a PostgreSQL full-text search (`russian`, `english`, and `simple` for
  Uzbek; D-246). The older `GET /docs/{group}/{slug}` still answers.
- Comments hang on `comment_key`, which never changes when a page moves.

## Pages (About)

`catalog.pages` holds a slug per page; today only `about` exists, seeded by migration
`0003_pages.sql` with one published revision per language (D-227). The admin API creates no
pages: another page needs a row and a web route.

- Admin: `GET /admin/pages`, `GET /admin/pages/{slug}/{locale}`, `PUT`/`DELETE …/draft`,
  `POST …/publish`, `GET …/revisions/{id}`, `POST …/revisions/{id}/restore`.
- Public: `GET /pages/{slug}`. The answer is cached in Redis for 60 seconds per language and the
  cache is dropped when the page is published (D-229).
- The web app's `/about` reads this route; the contact section below the blocks is not content.

## Visual lessons

A visual lesson is data, not code: one JSON document per revision (`catalog.visual_revisions.data`)
with a scene and steps, checked against `api/visual-lesson.schema.json` and by rules in
`crates/catalog/src/visual.rs` (D-250 to D-252).

- **Scene.** A grid (4 to 24 columns and rows) with groups (rectangles), nodes (one cell each)
  and links between two nodes. No pixels, colours or icons: the client draws a kind in its theme.
- **Steps.** 2 to 20. A step names only what differs: a link it does not name is `hidden`, a
  node it does not name is `normal`. The reader answer expands every step to the full state.
- **Languages.** Every text is `{uz, ru?, en?}`. Code is not per language.
- **Size.** At most 256 KiB.
- **Where it shows.** As a lesson of kind `visual` (`lessons.visual_id`), or inside a text
  through a `visual` block. `GET /visual-lessons/{slug}` needs no account and answers only when
  a published docs page or a visible lesson of a published free course shows it; learners of
  other courses read it through the lesson's own routes (D-254).
- **Routes.** Administrators: `/admin/visual-lessons` (list, create, draft, submit, return,
  publish, revisions, restore, validate, import, export, schema). Teachers:
  `/teach/visual-lessons`, for the visual lessons they created, without publish, return,
  import and the review list (D-253).

## Markdown with front matter

A lesson text or docs page can be written as one Markdown file per language. The dialect is the
project's own, with its own parser and writer (`crates/catalog/src/markdown.rs`, D-247): it has
exactly what the reading blocks can say, so export then import gives back the same blocks.

````markdown
---
kind: lesson
course: K8S-101
module: 1
slug: pod-loglari-va-yorliqlar
locale: en
title: "A Pod, its logs and labels"
summary: "What a Pod is and how to read its logs."
duration: 12m
level: 1
goals:
  - "Read Pod logs with kubectl logs"
sources:
  - {title: "Pods", url: "https://kubernetes.io/docs/concepts/workloads/pods/"}
relatedLabs: [k8s-pod-logs]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}]
---
## What a Pod is {#pod}

A paragraph with **bold**, _italic_, `code` and a [link](https://kubernetes.io/).

- a list item

```yaml title="pod.yaml"
apiVersion: v1
kind: Pod
```

```terminal
$ kubectl get pods
NAME   READY   STATUS
```

> [!WARNING] Title
> The text of the callout.

| Command | What it does |
|---|---|
| `kubectl logs POD` | all logs of the Pod |

::lab{id=k8s-pod-logs label="Try it"}
````

- Other directives: `![alt](media:<uuid> "caption")`, `::visual{id=<uuid>}`,
  `::quiz{lesson=<uuid>}`, `::video{lecture=<uuid>}` or `::video{url="…"}`, `:::tabs` with
  `@tab Label` lines and a closing `:::`, and `::break` between two paragraph blocks.
- In a `terminal` fence a line that starts with the prompt (`$ ` by default) is a command; other
  lines are output.
- HTML stays text. An unknown directive is an error with its line. A file is at most 600 KiB.
- A docs page has `kind: doc` and `section:` (the Uzbek path of its section) in place of
  `course` and `module`.
- Per item: `GET …/export` answers a text as Markdown, and `POST …/import {source}` saves a file
  as the draft (admin and teacher routes).

## `core-api content import`

```sh
core-api content import <dir> [--dry-run]
```

Reads a tree of files and saves each as a draft (D-248):

```text
<dir>/courses/<code>.yaml                         code, slug, level, title, summary, modules
<dir>/lessons/<code>/<nn>-<slug>.<locale>.md      a lesson text in one language
<dir>/docs/<section>/…/_section.yaml              a section's title and slug per language
<dir>/docs/<section>/…/<slug>.<locale>.md         a docs page; the file name is its Uzbek slug
```

- **It never publishes.** Every file becomes a draft working copy. A missing course (status
  `draft`), module, lesson (kind `text`), docs section or page is created; names that exist are
  not changed.
- **It is safe to run twice.** A draft keeps the SHA-256 of its file; a file with the same hash
  writes nothing. A working copy that someone saved after the import, or that waits for review,
  is left alone and reported as `edited-since`.
- One transaction for the run and a savepoint per file: a failed file is reported and the
  others go on. The command exits non-zero when a file failed. `--dry-run` rolls everything
  back.
- It prints one line per file with its outcome and a last line with the counts: created,
  updated, unchanged, edited-since, failed.
- Each written draft gets an audit entry `content.import` with the nil UUID as the actor.
- It needs the same environment as the server (`KUBESEC_DATABASE_URL` and the rest).

## The drafts in `content/`

| Path | What |
|---|---|
| `content/courses/<code>.yaml` | Five course files: `BASH-101`, `GIT-101`, `K8S-101`, `K8S-SEC-201`, `TOFU-101` |
| `content/lessons/<code>/` | 7 lessons per course, each in `uz`, `ru` and `en` (105 files) |
| `content/visual/network-policy.yaml` | One visual lesson. The import command does not read it: an administrator imports it with `POST /admin/visual-lessons/import`, which saves a draft |
| `content/checks/<code>.md` | The writers' logs: which commands were run and where, and every `[TEKSHIRISH]` (a statement still to be checked) |

Nothing in `content/` is published by a migration or a seed.
