# Step 21 plan (phase 0)

Written by the lead from a read of backend `ba02604` and frontend `ae42588`, before any worker
started. The contract is `docs/step21-contract.md`.

## 1. What exists today

**Lessons.** `catalog.lessons` (kinds `video | text | lab | quiz`, no `visual`), body of a text
lesson is `{blocks: [DocBlock]}` with `h2`, `p`, `code` (no language), `callout` (no variant).
A lesson has no status, draft or history of its own: only the course has
`draft | review | published`, and an edit overwrites the lesson. Metadata present: position,
duration, one `lab_template`. Not present: level, prerequisites, goals, sources, related labs,
last-checked date, tool versions. `lesson_translations` (ru, en) exists and nothing writes it.
Admin: `courses/[id]/lessons/[lesson]` with a Markdown-like textarea, Uzbek only, no preview.
Web: `/learn/[course]/[lesson]` with a left sidebar, 760 px column, previous/next; no outline,
no copy button, no print styles. Resume is "next undone lesson" plus the video position.

**Docs.** `catalog.doc_groups` and `catalog.docs_pages`: two fixed levels, `DocBlock` bodies,
no translations, no admin screen or admin API (changed by SQL only). Web `/docs/[group]/[slug]`
follows the Docs board; search filters sidebar labels in the browser. Comments target
`doc:{group}/{slug}`, so moving a page must keep or move that target.

**Visual lessons.** Nothing in code. The NetworkPolicy "pilot" is the `VisualLesson` design
board only (6 steps, literal SVG coordinates, Uzbek text).

**Teacher pages.** Role `teacher` exists. Classroom: classes, members, assignments (a course or
one lesson, due date), announcements, gradebook and CSV; `/classes/[id]` shows a teacher view
by role. Live: teachers create and run their own lessons (`/live/studio`). Missing: any link
between a teacher and a course, `/teach`, a public teacher profile (no photo, bio or slug in
`accounts.profiles`), "stuck students", a review workflow.

**Content.** The only seed is `seed/dev.sql`: 8 placeholder lessons, 2 placeholder docs pages,
Uzbek only. 50 ready labs in five tracks (10 each: K8s basics, K8s security, OpenTofu, Bash,
Git) and none has a lesson that teaches what it checks. Gap: 50 of 50.

**Search, Markdown, redirects.** No server-side search (ILIKE on course titles only), no
Markdown or front matter code, no redirect table in the web app.

**Theme.** The design has a dark theme only; there is no light variant to switch to. "Dark
theme" in the brief is therefore the existing theme, and print styles are new.

## 2. What of step 20 is reused

| Step 20 piece | Reuse |
|---|---|
| Typed blocks with server-side cleaning and JSON-pointer errors (`catalog/src/pages.rs`) | Extended into one block set for pages, lessons and docs; new blocks added once |
| Revisions per language, draft → publish, restore, final published rows | Same rules in a new owner-keyed table (`page_revisions` is keyed by a 41-character slug and cannot hold lessons or docs); About stays where it is |
| Uzbek fallback for the whole entity, `locale` + `localeFallback` | Same |
| Media upload (PNG/JPEG/WebP, 2 MiB), `GET /media/{id}` | Same, opened to teachers for their drafts |
| `PageBlocks` renderer and the admin block editor | Extended with the new blocks; the editor becomes a package both apps use |
| Audit in the write's transaction | Same |
| YAML + JSON Schema import/export (labs, CTF) | Pattern for visual lessons |

Not reusable as is: every pages route is admin-only and has no `submitted` state; a revision
has no place for metadata; headings have no anchor ids; text cleaning folds newlines, which
code and terminal blocks must keep.

## 3. Screens and their boards

| Screen | Board | Note |
|---|---|---|
| Text lesson page (web) | Docs (reading layout) + Lesson (sidebar) | Lesson board draws the video lesson only |
| Video / quiz lesson page | Lesson | kept, same shell |
| Docs page | Docs | |
| Docs home, search results, page history | **no design yet** | follow Docs |
| Visual lesson page | VisualLesson | 390 px step pills overlap on the board; keyboard not defined |
| Lesson editor (admin) | AdminLessonEditor (partly) | board is single-language Markdown; block editing, language tabs, history, review: **no design yet** |
| Docs editor and tree (admin) | **no design yet** | nearest: AdminContent |
| Review queue (admin) | **no design yet** | |
| Visual-lesson editor (admin) | **no design yet** | |
| Teacher home `/teach` | **no design yet** | nearest: Classrooms ("O'qituvchi rejimi") |
| Teacher class page | TeacherClassroom (partly) | roster, per-student progress, announcements: **no design yet** |
| Teacher content editor, "submit for review" | **no design yet** | same editor as admin |
| Public teacher profile | **no design yet** | nearest: Profile |
| Live studio | LiveStudio | exists; linked from the teacher home |

## 4. Workers and order

At most two Rust builds at once. Frontend and content workers run freely.

**Round 1** (start together)
- `W1a content-backend`: block set, owner-keyed revisions with `submitted`, lesson metadata,
  docs tree with per-language slugs and search, course teachers, roles, migration of today's
  lessons and docs, Markdown import/export.
- `W3a visual-backend`: visual-lesson data model, JSON Schema, revisions, API.
- `W5 content` (no code, five writers, one per track): lesson drafts as Markdown + front
  matter files with sources; imported as drafts once W1a is merged. Lessons are grouped so
  every lab is taught by at least one lesson.

**Round 2** (as their backends merge)
- `W1b editor-frontend`: shared block editor, admin lesson and docs editors, review queue.
- `W2 reading-frontend`: lesson and docs pages, outline, search, progress, redirects, print.
- `W3b visual-frontend`: renderer, lesson page, admin editor, the NetworkPolicy lesson and
  three drafts.
- `W4a teacher-backend` (takes the Rust slot freed by W3a): teacher home data, stuck
  students, public profile, assignments for labs and quizzes.

**Round 3**
- `W4b teacher-frontend`: `/teach`, class page additions, editor in the teacher area,
  `/teachers/<slug>`.
- Import of the W5 drafts, in three languages.
- `W6 repo-docs`: last, so the docs describe the merged code.

**End:** full backend and frontend suites, the real stack as learner, teacher and admin in
uz/ru/en, images, cleanup, report.

## 5. Calls made in phase 0

- Decision numbers continue from backend D-240 and frontend D-19.64 (PROGRESS.md stops at
  step 19d; the decisions files are the source).
- Commands in lessons are tested in the lab shell image run locally and on a throw-away local
  cluster, not on the production lab host. What cannot be run there (full lab sessions) is
  marked `[TEKSHIRISH]`.
- Everything written in this step is saved as a draft. The migration of today's content keeps
  its current published state, because it is not new content.
