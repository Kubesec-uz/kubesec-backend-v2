# API mapping: frontend mock types → endpoints

Step 0 of the backend plan (BACKEND-ARCHITECTURE.md §8.1). Source: `Kubesec-uz/kubesec-frontend`
at `05c923c` (`apps/web/lib/mock/*.ts`, `apps/admin/lib/mock/*.ts`, shared types in `packages/ui`).

**Status (step 21).** This is the plan the first API was built from (steps 0 to 5), kept for
its reasons. The contract is `api/openapi.json` (280 paths today); where this file and that one
differ, that one is right. Rows that later steps made wrong are corrected in place and marked
with the step; the routes of steps 20 and 21 are listed in
[Added in steps 20 and 21](#added-in-steps-20-and-21).

All paths are under `/api/v1`. "Me" endpoints need a Bearer token; `/admin/*` needs the realm role
`kubesec-admin`. Times are RFC 3339 UTC strings, money is integer tiyin (`…Tiyin`), ids are UUIDv7
strings. JSON field names are camelCase, like the mocks. Lists use cursor pagination:
`?cursor=…&limit=…` (limit ≤ 100), response `{ items: T[], nextCursor: string | null }`.

## General rules for turning mock types into API types

| Mock pattern | API rule | Why |
|---|---|---|
| Display strings with placeholders (`"[SANA]"`, `"[N] soat"`, `"06:41"`, `"10 savol"`) | Raw values: `publishedAt`, `durationSeconds`, `questionCount`, counts as numbers | The design placeholders mean "real data goes here" (§8.1); the frontend formats |
| Uzbek labels used as union values (`CourseTag = "Amaliy kurs" \| …`) | Stable machine keys (`practical`, `new`, …); the frontend maps key → label | Labels are copy and may change; keys are contract |
| CSS values in data (`cover: "var(--gradient-cover-navy)"`, `color`) | Design-token key (`cover: "navy"`) | CSS belongs to the frontend |
| UI-only fields (`tone`, `highlighted`, `glyph`, `includes` tiles) | Not in the API, or replaced by the fact they show (`kind`, `started`) | The frontend derives presentation |
| `id: "u1"`, `"pod-210"`, `"#[ID]"` | UUIDv7 `id`; slugs stay where URLs use them | Spec §5 |

## Web app (`apps/web/lib/mock`)

| Mock (file → type/const) | Endpoint | Response schema | Module | Notes |
|---|---|---|---|---|
| `courses.ts` → `CatalogCourse[]` | `GET /courses?level=&tag=&plan=&q=&cursor=&limit=` | `Page<CourseCard>`: `{ id, slug, code, title, level: 1\|2\|3, tag: CourseTagKey, cover: CoverKey, description, plan: "free"\|"pro"\|"team", author: string\|null, videoSeconds }` | catalog | Q1, Q2, Q3; the card's author is the first one |
| `courses.ts` → `catalogFilters` | query params of `GET /courses` (`plan`, `track`, `cert`) | — | catalog | Q3: courses have no track/cert data yet |
| `courses.ts` → `homeCards.top` | `GET /courses?featured=true&limit=5` | `Page<CourseCard>` | catalog | |
| `courses.ts` → `homeCards.career/paths/cert` (`HomeCard`) | `GET /paths?kind=career\|path\|cert` | `PathCard[]`: `{ id, slug, kind, title, level, description, courseSlug: string\|null }` | catalog (`paths`) | Q4 |
| `course-detail.ts` → `CourseDetail` | `GET /courses/{slug}` | `CourseDetail`: `CourseCard` + `{ topics[], summary, description, authors: {name, role}[], outcomes[], modules: { id, title, lessons: { id, slug, kind, title, durationSeconds\|null, questionCount\|null }[] }[], stats: { modules, lessons, videoSeconds, labs, quizzes }, hasCertificate }` | catalog | Q5 (`includes` tiles), Q6 (`duration` strings). Built without `hasExam`: whether a course has an exam comes from `GET /courses/{slug}/exam` (404 when none) |
| `learn.ts` → `LearnCourse` | `GET /me/learning/courses/{slug}` | `LearnCourse`: `{ slug, code, title, progress: 0–100, modules: { id, title, progress, started, items: { id, slug, kind, title, durationSeconds, questionCount, done, pending, short\|null }[] }[] }` | learning (+ catalog via `app` trait) | Q7 (`highlighted`) |
| `learn.ts` → `getVideoLesson` / `lessonPlayer` | `GET /me/learning/courses/{slug}/lessons/{lessonSlug}` | `LessonView`: `{ lesson: LearnItem, module: {id,title}, previous: LearnItem\|null, next: LearnItem\|null, positionSeconds, blocks: DocBlock[], playback: null }` | learning | `playback` comes from media-service (out of scope, Q8). `blocks` holds the text of `text` lessons (empty for others) |
| `learn.ts` → progress writes (implicit) | `PUT /lessons/{id}/progress` `{ status: "started"\|"completed", secondsWatched }` | `LessonProgress` (with `verified`) | learning | Video and text count at once and emit `lesson.completed` once; a reported lab or quiz is stored with `verified: false` and does not count (D-47) |
| (added) quiz lessons | `GET /lessons/{id}/quiz`, `POST /lessons/{id}/quiz/attempts` `{ answers: { questionId, optionId }[] }` | `Quiz { lessonId, passMark, questions[], attempts, passed, bestScore\|null }`, `QuizResult { attemptId, score, correct, total, passMark, passed, review: { questionId, correct }[] }` | assessment | Graded on the server; a pass completes the lesson (D-48) |
| `learn.ts` → enrolment (implicit, "Kursni boshlash") | `POST /enrollments` `{ courseSlug }` | `Enrollment` `201` (or `200` if it already exists) | learning | Needs entitlement for pro courses (billing `app` trait) |
| `learn.ts` → `nextLesson` | `GET /me/learning` → `next` | `{ courseSlug, lessonSlug, title, moduleTitle } \| null` | learning | |
| `learn.ts` → `DashboardCourse` × `active/done/saved` | `GET /me/learning` | `{ active: DashboardCourse[], done: [], saved: [], next, stats }`, `DashboardCourse = { slug, plan, title, level, author\|null, progress }` | learning | `saved` = bookmarks |
| `learn.ts` → bookmark ("saved") | `PUT /me/bookmarks/{courseSlug}`, `DELETE /me/bookmarks/{courseSlug}` | `204` | learning | |
| `learn.ts` → `dashboardStats` | `GET /me/learning` → `stats` | `{ videoSeconds, labSeconds, certificates, courses }` | learning (+ certificates count via trait) | Q9 (lab time) |
| `learn.ts` → `dashboardRecommendations` | `GET /me/recommendations` | `{ kind: "course"\|"lab"\|"path", title, level, slug\|null }[]` | learning | Simple rule for now (not enrolled, same level+1) |
| `learn.ts` / `profile.ts` → `ActivityLevel[]` heatmaps | `GET /me/activity?from=YYYY-MM-DD&to=YYYY-MM-DD` | `{ date, level: 0–3, count }[]` | learning | Level thresholds are a decision (D-overnight) |
| `exam.ts` → `Exam` | `GET /courses/{slug}/exam` then `POST /exams/{id}/attempts` | `ExamInfo { id, title, courseSlug, timeLimitSeconds, questionCount, passMark, attemptsAllowed\|null, attemptsUsed, passed, openAttemptId\|null }`; `Attempt { id, examId, startedAt, deadlineAt, questions: { id, position, text, options: {id,text}[], hint\|null }[], answers: { questionId, optionId }[], submittedAt\|null }` | assessment | `shell` is the lab terminal (lab-orchestrator, out of scope) |
| `exam.ts` → answering | `PUT /attempts/{id}/answers/{questionId}` `{ optionId }` | `204` | assessment | Rejected after deadline or submit |
| `exam.ts` → `ExamResult` | `POST /attempts/{id}/submit`, `GET /attempts/{id}/result` | `AttemptResult { attemptId, examTitle, score, total, passMark, passed, correct, wrong, durationSeconds, kubeAwarded\|null, review: { questionId, text, correct }[] }` | assessment | `stats.kube` (points) arrives later through the event → Q10; `kubeAwarded` is `null` until then |
| `lab.ts` → `Lab` | `GET /courses/{slug}/labs/{labSlug}` | `LabContent { slug, lessonId, courseSlug, courseCode, name, title, description, steps: {text, command}[], hint, files: {name, content}[], template\|null }` | catalog | Sessions/terminal: lab-orchestrator (out of scope) |
| `profile.ts` → `profile` | `GET /me` | `Me { id, displayName, email, headline, city, githubUsername, skills[], joinedAt, roles[] }` | accounts | `githubUrl` → `githubUsername` |
| `profile.ts` → `profileStats` | `GET /me/stats` | `{ courses, labs, kube, ctfRank: null }` | gamification (+ learning via trait) | CTF is Phase 3 → `null` |
| `profile.ts` → `Certificate[]` | `GET /me/certificates` | `{ id, code, courseSlug, courseTitle, issuedAt, pdfUrl\|null, verifyUrl }[]` | certificates | `pdfUrl` is null until the PDF job has run |
| `profile.ts` → `certificateVerifyUrl` | `GET /certificates/verify/{code}` (public) | `{ code, holderName, courseTitle, issuedAt, valid }` | certificates | |
| `profile.ts` → `achievements` | `GET /me/achievements` | `{ code, title, description, earnedAt\|null }[]` | gamification | `glyph`/`tone` are UI |
| `notifications.ts` → `LearnerNotification[]`, `unreadCount` | `GET /me/notifications?cursor=&limit=` | `{ items: { id, kind, title, body, createdAt, read }[], nextCursor, unreadCount }` | notifications | `tone` → frontend maps from `kind`: `welcome`, `certificate_issued`, `exam_passed`, `payment_succeeded`, `payment_refunded`, `forum_reply` (D-40) |
| `notifications.ts` → "mark all read" | `POST /me/notifications/read` `{ ids?: uuid[] }` (send `{}` for all; max 100 ids) | `204` | notifications | A JSON body is required (D-41) |
| `settings.ts` → `accountSettings` | `GET /me`, `PATCH /me`, `GET /me/subscription` | see `Me`; `Subscription { plan, paidPlan\|null, status: "none"\|"active"\|"expired", period\|null, currentPeriodEnd\|null, priceTiyin\|null }` | accounts, billing | Password/sessions/2FA live in Keycloak's account console (Q11) |
| `settings.ts` → `notificationPrefs` | `GET /me/notification-preferences`, `PUT /me/notification-preferences` | `{ key: "courses"\|"reminders"\|"community", email: bool, telegram: bool }[]` | notifications | Q12; `PUT` changes only the keys it sends (D-41) |
| (spec) account settings | `GET /me/settings`, `PATCH /me/settings` | `{ locale: "uz", profilePublic: bool }` | accounts | Q13 — the design has no fields for it |
| `community.ts` → `communityThreads` | `GET /threads?tag=&cursor=`, `POST /threads` `{ title, body, tag }`, `GET /threads/{id}` | `ThreadCard { id, title, tag, authorName\|null, replies, createdAt }`; `ThreadDetail = ThreadCard + { body, hidden }` | community | `tag` has no `#` (the frontend adds it); replies are `GET /comments?target=thread:{id}`; 5 threads per user and hour (D-43); a hidden thread only for its author (D-117) |
| `community.ts` → `communityEvents` | `GET /events?from=` | `{ id, kind: "meetup"\|"ctf"\|"workshop", title, description, startsAt, place }[]` | community | Upcoming only (default `from` = now), at most 50; no admin API yet |
| `articles.ts` → `ArticleCard`, `Article` | `GET /articles?tag=&cursor=`, `GET /articles/{slug}` | `ArticleCard { slug, tag, title, excerpt, authorName, publishedAt }`; `Article = ArticleCard + { readMinutes, blocks: ArticleBlock[] }` | catalog | Blocks keep the mock union (`h2`/`p`/`code`) |
| `articles.ts` → `Article.comments`; docs comment forms | `GET /comments?target=article:{slug}&cursor=&limit=`, `POST /comments` `{ target, text }` | `Page<Comment { id, authorName\|null, text, createdAt, hidden }>`, oldest first | community | Targets: `article:{slug}`, `doc:{group}/{slug}`, `thread:{id}`, `lesson:{id}` (D-117); 30 comments per user and hour; the caller's own hidden comments come with `hidden: true` |
| `docs.ts` → `DocGroup[]` | `GET /docs` | The docs tree in the asked language; each node also has `slug`, `label` and, for a section, `items` (its pages as `{ slug, label }`) | catalog | Step 21: a tree of up to 4 levels instead of fixed groups (D-243, D-244). Also `GET /docs/page?path=`, `/docs/history?path=`, `/docs/search?q=` |
| `docs.ts` → `DocPage`, `getDocNeighbours` | `GET /docs/{group}/{slug}` | `DocPage { group, slug, title, lead, blocks: DocBlock[], prev: DocLink\|null, next: DocLink\|null, page }` | catalog | Kept for the web app of step 19. Step 21: `page` holds the answer of `GET /docs/page` (new blocks, `locale`, `localeFallback`, per-language paths); new code reads that route (D-244) |
| `ctf.ts` → `podium`, `boardRows`, `myCtfStats` | `GET /leaderboard?period=week\|month\|all&cursor=&limit=` | `{ items: { rank, userId, displayName\|null, kube, isMe }[], nextCursor, me: { rank\|null, kube }\|null }` | gamification | `flags`/`labs` columns → Q14; `displayName` is `null` for private profiles (D-35) |
| `ctf.ts` → `activeCompetition`, `play.ts` → `playCtf` | `GET /ctf/events`, `GET /ctf/events/{slug}` and the routes under it | see [ctf.md](ctf.md) | ctf | Step 20: a module of core-api, not a separate service (D-230 to D-237) |
| `play.ts` → `PlayEnv[]` | `GET /labs/playgrounds` | see `api/openapi.json` | labs | Step 13 |
| (added, step 15) `/play` "Topshiriqli lablar" | `GET /labs/catalogue` | `LabCatalogue { stats: { passed, total, inProgress, monthPoints, dailyMinutes, minutesLeftToday }, active: LabSession\|null, tracks: { track, passed, total, course: { slug, title }\|null, labs: { templateId, title, description, track, difficulty, environment, estimatedMinutes, points, plan, locked, status, sessionId\|null, tags }[] }[], upcoming: Track[] }` | labs (+ catalog, billing via ports) | D-191; a lab starts with `POST /labs/sessions { templateId }` (purpose `catalogue`); its first pass earns KUBE (`lab.passed`, D-192) |
| `showcase.ts` → `pricingPlans`, `checkoutPeriods` | `GET /plans` | `Plan { code: "free"\|"pro"\|"team", name, features[], prices: { period: "monthly"\|"yearly", amountTiyin }[] }[]` | billing | Q15 (prices are `[NARX]`) |
| Checkout form (decisions.md: no-op action today) | `POST /checkout` `{ plan, period, provider: "payme"\|"click" }` + `Idempotency-Key` | `{ orderId, amountTiyin, provider, redirectUrl }` | billing | Q16: Payme link follows the documented format; the Click link comes from a configured template (D-39) |
| (implicit) | `GET /me/orders` | `{ id, plan, period, provider, amountTiyin, status, createdAt, paidAt }[]` | billing | settings `paymentsUrl` |
| `home.ts`, `contact.ts` | — | — | — | Static marketing content, stays in the frontend |
| `about.ts` | `GET /pages/about` | `{ slug, locale, localeFallback, title, description, blocks, publishedAt }` | catalog | Step 20: an editable page with revisions per language (D-227). The web route falls back to its message catalogue when the API has no page. The contact section under it is still static |
| `home.ts` → `homeBoard` | `GET /leaderboard?period=all&limit=3` | as above | gamification | |

## Admin app (`apps/admin/lib/mock`)

| Mock | Endpoint | Response schema | Module | Notes |
|---|---|---|---|---|
| `admin.ts` → `mockAdmin` | `GET /me` | `Me.roles` | accounts | `role: "Super admin"` → Q17 |
| `overview.ts` → `overviewStats` | `GET /admin/overview` | `{ users, activeSubscriptions, revenueTiyin30d, labSessions: null }` | admin (reads via `app` traits) | `delta` → Q18 |
| `overview.ts` → `signupBars` | `GET /admin/overview` → `signupsByMonth` | `{ month, count }[]` (12) | admin | |
| `overview.ts` → `recentEvents` | `GET /admin/overview` → `recentEvents` | `{ kind: "payment"\|"lab"\|"content", text, at }[]` | admin | Phase 1: the 10 latest paid orders only (D-44) |
| `users.ts` → `AdminUser` | `GET /admin/users?q=&plan=&status=&cursor=` | `Page<AdminUser { id, displayName, email\|null, plan, status: "active"\|"blocked"\|"invited", registeredAt }>` | admin → accounts, billing | `invited` until the first sign-in (Q19, D-50) |
| (added) create and invite | `POST /admin/users` `{ email, firstName, lastName, roles[] }`, `POST /admin/users/{id}/invite` (send again) | `201 { id, inviteSent }`, `204` | admin → accounts → Keycloak | Roles: `teacher`, `content-editor`, `lab-operator`, `support`, `moderator`, `kubesec-admin`. `409` when the e-mail is taken, `503` without Keycloak |
| (added) account page | `GET /admin/users/{id}` | `AdminUserDetail { …AdminUser, headline, city, invitedAt\|null, blockedAt\|null, blockedReason\|null, identity: { emailVerified, enabled, twoFactor, roles[], sessions[] }\|null, learning: { courses, coursesCompleted, labsCompleted }, payments: AdminPayment[] }` | admin → accounts, billing, learning, Keycloak | `identity` is `null` when Keycloak is off or down |
| (added) invite codes | `GET /admin/invite-codes`, `POST /admin/invite-codes` `{ note, maxUses, expiresInDays }`, `GET /admin/invite-codes/{id}`, `POST /admin/invite-codes/{id}/revoke` | `Page<AdminInviteCode>`; `201 { code, invite }` (the code is shown once); `{ invite, accounts[] }`; `AdminInviteCode` | admin → accounts | The closed beta (D-291). Codes can be made while it is off |
| (added) roles, reset link, sessions | `PUT /admin/users/{id}/roles` `{ roles[] }`, `POST /admin/users/{id}/reset-password`, `DELETE /admin/users/{id}/sessions` | `204` | admin → accounts → Keycloak | Audited (D-50) |
| `users.ts` → block/unblock (implicit) | `POST /admin/users/{id}/block` `{ reason }`, `POST /admin/users/{id}/unblock` | `204` | admin → accounts | Audited; admins cannot block themselves |
| `courses.ts` → `AdminCourse` | `GET /admin/courses?status=&cursor=` | `Page<AdminCourse { id, slug, title, code, level: 1\|2\|3, students, status: "draft"\|"review"\|"published", updatedAt }>` | admin → catalog, learning | Q20 (level strings) |
| `course-editor.ts` → `courseEditor` | `GET /admin/courses/{id}`, `POST /admin/courses` `{ title, code, level, slug?, plan?, tag?, description? }`, `PATCH /admin/courses/{id}` (any field, `status`) | `AdminCourseDetail { …AdminCourse, plan, tag, cover, blurb, summary, description, topics[], outcomes[], authors: { name, role }[], hasCertificate, featuredRank\|null, publishedAt\|null, modules: { id, title, lessons: { id, slug, title, shortTitle\|null, kind, durationSeconds\|null, questionCount\|null }[] }[] }` | admin → catalog | `price` → Q21; lesson kind `test` → `quiz` (Q22). `422` when a course is published unfinished (D-51) |
| `course-editor.ts` → modules | `POST /admin/courses/{id}/modules` `{ title }`, `PATCH`/`DELETE /admin/modules/{id}`, `PUT /admin/courses/{id}/outline` `{ modules: { id, lessons: id[] }[] }` | `201 AdminModule`, `204`, `AdminCourseDetail` | admin → catalog | No deleting while published (`409`) |
| `course-editor.ts` → lessons | `GET`/`PATCH`/`DELETE /admin/lessons/{id}`, `POST /admin/modules/{id}/lessons` `{ title, slug?, shortTitle?, content }` | `AdminLessonDetail { id, courseId, moduleId, slug, title, shortTitle\|null, content }`; `content` is `{ kind: "video", durationSeconds }`, `{ kind: "text", blocks[] }`, `{ kind: "lab", template, name, description, steps[], hint, files[] }` or `{ kind: "quiz", passMark, questions: { text, hint\|null, options[], correctIndex }[] }` | admin → catalog, assessment | The same shape is read and written |
| `exams.ts` → `adminExams` | `GET /admin/exams`, `POST /admin/exams` `{ courseId, title, timeLimitSeconds, passMark, attemptsAllowed? }` | `{ id, title, courseId, courseCode\|null, questions, passMark, status: "draft"\|"published" }[]` | admin → assessment | `passMark` is a percent; the design's "[N] / 10" is a display format |
| `exams.ts` → `examBuilder` | `GET /admin/exams/{id}`, `PATCH /admin/exams/{id}` `{ title?, timeLimitSeconds?, passMark?, attemptsAllowed?, status? }`, `POST /admin/exams/{id}/questions`, `PUT`/`DELETE /admin/exams/{id}/questions/{qid}` `{ text, hint?, options[], correctIndex }`, `PUT /admin/exams/{id}/question-order` `{ questionIds[] }` | `{ id, title, courseId, status, settings: { timeLimitSeconds, passMark, attemptsAllowed\|null }, questions: { id, text, hint\|null, options[], correctIndex\|null }[] }` | admin → assessment | Correct answers only on admin endpoints. `409` when questions or options are added or removed while published (D-52) |
| `content.ts` → `adminArticles` | `GET /admin/articles`, `GET /admin/articles/{id}`, `POST /admin/articles` `{ title, tag, authorName, slug?, excerpt?, blocks? }`, `PATCH /admin/articles/{id}` (any field, `status`, `publishedAt`) | `{ id, slug, title, tag, authorName, status: "draft"\|"scheduled"\|"published", views: null, publishedAt\|null }[]`; detail `{ article, excerpt, blocks[], readMinutes }` | admin → catalog | `views` → Q23. `publishedAt` only with `status: "scheduled"` (D-54) |
| `payments.ts` → `payments`, `paymentStats` | `GET /admin/payments?status=&cursor=`, `GET /admin/payments/stats` | `Page<{ id, userId, userName\|null, plan, period, provider: "payme"\|"click", amountTiyin, status: "pending"\|"paid"\|"cancelled"\|"refunded", createdAt }>`; stats `{ revenueTiyin, revenueTiyin30d, activeSubscriptions, cancelled, refunded }` | admin → billing | `method: "Uzcard"/"Humo"` → Q24; the design's `failed` is `cancelled` (D-44) |
| (added) payment page, refund | `GET /admin/payments/{id}`, `POST /admin/payments/{id}/refund` `{ reason }` | `AdminPaymentDetail { payment: AdminPayment, userEmail\|null, paidAt\|null, cancelledAt\|null, refundedAt\|null, refundable, transactions: { id, providerTxnId, state, createdAt, performedAt, cancelledAt, cancelReason }[], refunds: { id, status: "requested"\|"done"\|"failed", reason, requestedBy, createdAt, finishedAt, failure }[] }` | admin → billing | Refunds only in sandbox mode, otherwise `409` (D-53) |
| (added) "Eksport (CSV)" on users and payments | `POST /admin/exports` `{ kind: "payments", status? }` or `{ kind: "users", q?, plan?, status? }` → `202`, `GET /admin/exports`, `GET /admin/exports/{id}`, `GET /admin/exports/{id}/file` (text/csv) | `Export { id, spec, status: "queued"\|"running"\|"done"\|"failed", rows\|null, createdAt, finishedAt\|null, expiresAt }` | admin | Made by the worker; own exports only; deleted after 24 h (D-55) |
| `labs.ts` → pools, templates, sessions | `GET /admin/labs` and the routes under it | see `api/openapi.json` | admin → labs | Step 13: built (it answered `501` before) |
| `settings.ts` → `platformSettings`, `integrations`, `securityOptions` | `GET /admin/settings` | `{ name, supportEmail\|null, integrations: { key, enabled }[], security: { key, enabled }[] }` | admin | Read-only from config in Phase 1 (Q25). Integration keys: `payme`, `click`, `smtp`, `objectStorage`, `telegram`; security keys: `auditLog`, `ipAllowlist` (admin 2FA is Keycloak's, not reported) |
| `settings.ts` → `roles` (member counts) | — | — | Keycloak | Q26 |
| (spec §9) audit log | `GET /admin/audit?cursor=&limit=` | `Page<{ id, actorId, action, target, at, outcome: "pending"\|"done"\|"failed", details }>` | admin | Every admin mutation writes one row; `pending` and `failed` only occur for actions in Keycloak or at a payment provider (D-50) |
| (added) single-lesson override | `POST /admin/users/{id}/lessons/{lessonId}/complete` `{ reason }` | `204` | admin → learning | Audited; `409` when the lesson already counts (D-47) |
| (added) moderation and revocation | `POST /admin/certificates/{id}/revoke` `{ reason }`, `POST /admin/threads/{id}/hide`, `POST /admin/comments/{id}/hide`, `GET /admin/comments/rights?target=` | `204`, `{ hide }` | admin → certificates, community, classroom | Audited (D-43, D-44). Hiding: `moderator` and administrators anything, teachers comments on their classes' lessons (D-117) |

## Not from mocks (spec only)

| Endpoint | Module | Notes |
|---|---|---|
| `GET /healthz`, `GET /readyz` | platform | Liveness: process up. Readiness: DB + Redis reachable |
| `POST /webhooks/payme` | billing | Payme Merchant API (JSON-RPC); Basic auth. Served at `/api/v1/webhooks/payme` |
| `POST /webhooks/click/prepare`, `POST /webhooks/click/complete` | billing | Click SHOP API; MD5 `sign_string`. Served under `/api/v1/webhooks/click/` |
| `GET /me/subscription` | billing | |
| `GET /live?from=&to=`, `GET /live/{id}` | live | Signed-in users. `LiveLesson { id, title, teacherName\|null, mine, startsAt, durationMin, state: "scheduled"\|"live"\|"ended"\|"cancelled", provider: "youtube"\|"bbb", startedAt\|null, endedAt\|null }` (D-57) |
| `GET /live/{id}/join`, `GET /live/{id}/recording` | live | `{ kind: "embed"\|"redirect", url }` while on air; `{ url\|null }` after the end. Replaces `/live/{id}/playback` of the spec |
| `GET /live/providers`, `POST /live`, `PATCH /live/{id}`, `POST /live/{id}/start`, `/end`, `/cancel` | live | Realm role `teacher`, own lessons only. `{ title, startsAt, durationMin, provider }`; `provider` per lesson |
| `GET /admin/live?from=&to=`, `POST /admin/live`, `GET/PATCH /admin/live/{id}`, `POST /admin/live/{id}/start`, `/end`, `/cancel`, `GET /admin/live/providers` | admin → live | The same for every teacher's lessons, with `teacherId`; audited |
| `GET/PUT /live/{id}/video`, `POST /live/{id}/video/hide`, `GET /live/settings`; the same under `/admin/live`, with `PUT /admin/live/settings`, `POST /admin/live/{id}/video/retry`, `GET /admin/live/video-problems` | live, admin → live | The lesson's YouTube video after the lesson ([live.md](live.md), D-270 on): the lesson's own teacher and administrators |
| `/live/{id}/chat`, `/live/{id}/questions`, `/live/{id}/studio` | live | Step 12: built, with the YouTube and BigBlueButton providers ([live.md](live.md)). There is no `/webhooks/video/{provider}`: BigBlueButton calls `/live/callbacks/bbb/recording-ready` |
| `/classes/*`, `/me/classes` | classroom | Step 12: built. Step 21 added class and student progress, lab and quiz assignments, announcement edits (D-256, D-258) |

## Mismatches and questions

Each item says what the mock and the spec say, what the API does now (decided overnight, see
`docs/decisions.md`), and what needs your answer.

1. **Q1 — `CourseTag` labels as values.** Mock: Uzbek labels. API: keys `practical`, `new`,
   `cert-prep`, `career-track`, `learning-path`. *Change the mock* to map keys → labels. OK?
2. **Q2 — `cover` is CSS.** API returns the token key (`navy`, `blue`, `cyan`, `green`, `amber`,
   `rust`). *Change the mock.* OK?
3. **Q3 — plan/track/cert filters.** The design has filter groups but no data per course. The API
   adds `plan` (from `catalog.courses.price_plan`, spec §5) and accepts `track`/`cert` filters on
   `catalog.course_tags`, empty until content editors fill them. Confirm the track and cert lists.
4. **Q4 — home "career/paths/cert" cards** are learning paths, not courses. API: `GET /paths?kind=`.
   Are "career tracks" and "learning paths" the same entity with a `kind`, as assumed?
5. **Q5 — `includes` tiles** (`"[N] ta modul"`, "Sertifikat", "Telegram hamjamiyat", "Ustoz
   yordami"). API gives counts (`stats`) and `hasCertificate`; whether a course has an exam comes from
   `GET /courses/{slug}/exam` (404 when none, D-19). The community and mentor tiles are static
   copy. OK?
6. **Q6 — durations as strings** (`"06:41"`, `"lab"`, `"10 savol"`, `"—"`). API: `durationSeconds`
   and `questionCount`. *Change the mock.*
7. **Q7 — `LearnModule.highlighted`.** The design draws module 3 (9 %) grey, so it is not
   `progress > 0`. API: `started` = at least one item done. OK?
8. **Q8 — lesson playback URL** comes from media-service (out of scope). `LessonView.playback` is
   `null` until then.
9. **Q9 — "LAB [N] soat".** Lab time is measured by lab-orchestrator. `labSeconds` is `0` until it
   reports it. OK?
10. **Q10 — `ExamResult.stats.kube`.** Points are granted asynchronously from `exam.passed` (outbox).
    The result endpoint returns `kubeAwarded: number | null` (null while pending). OK?
11. **Q11 — `passwordChanged`, `sessions`** are Keycloak data. The settings page links to the
    account console (frontend already does). The API does not proxy Keycloak. OK?
12. **Q12 — notification preferences.** Mock has one switch per key; the copy mentions "Telegram va
    email". API stores per key and channel (`email`, `telegram`). Telegram sending is later.
13. **Q13 — `GET/PATCH /me/settings`** is in the spec but the design has no fields beyond profile and
    notifications. API: `locale` and `profilePublic` only. Which settings do you want?
14. **Q14 — leaderboard `flags` / `labs` columns.** Flags come from CTF (Phase 3), labs from
    lab-checker events. Phase 1 board has rank, name, KUBE. Drop the columns or show "—"?
15. **Q15 — prices.** The design has `[NARX]`; seed data uses placeholder plans with `0` tiyin for
    free and a neutral non-real `100` tiyin for paid plans, marked as placeholders. Real prices are set
    by an admin. Need: real prices and the yearly discount.
16. **Q16 — checkout redirect.** Resolved in part (D-39): the Payme link follows its documented GET
    format; the Click link comes from `KUBESEC_CLICK_CHECKOUT_URL_TEMPLATE`, because Click's format could
    not be verified. Need: Click's payment-page URL format.
17. **Q17 — "Super admin"** label vs realm roles. The API returns `roles` from the token; the admin
    maps `kubesec-admin` → "Super admin", `content-editor` → "Kontent muharriri", etc. OK?
18. **Q18 — overview `delta`.** No analytics period comparison exists. API returns current values
    only. Which period should deltas compare?
19. **Q19 — `UserStatus "invited"`.** *Answered by the second overnight brief:* admins create accounts
    with an invitation; `invited` until the first sign-in (D-50).
20. **Q20 — `CourseLevel`.** Web uses `1 | 2 | 3`, admin uses `"beginner" | "intermediate" |
    "advanced"`. API: integer `1–3`. *Change the admin mock.*
21. **Q21 — per-course `price`** in the course editor vs spec §4.5 "plan entitlements live in billing"
    and `courses.price_plan`. API: a course has `plan` (`free`/`pro`/`team`), no own price. OK?
22. **Q22 — lesson kinds.** Web `video|lab|quiz`, admin `video|text|lab|test`, spec
    `video|text|lab|quiz`. API follows the spec; the web needs `text`, the admin renames `test` →
    `quiz`.
23. **Q23 — article `views`.** No analytics in Phase 1. API returns `null`.
24. **Q24 — payment `method`** shows Uzcard/Humo (card networks). Card data never reaches us (spec
    §7); we only know the provider. API: `provider: payme | click`. *Change the mock.*
25. **Q25 — admin settings.** Integration and security switches are read from server config in
    Phase 1; changing them from the UI is not implemented (needs a decision on runtime config).
26. **Q26 — role member counts.** These live in Keycloak; showing them needs a service-account
    client with `view-users`. Not in Phase 1. OK?
27. **Q27 — Keycloak client ids.** Spec §4.5 says clients `web` and `admin`; the frontend
    `.env.example` files use `kubesec-web` and `kubesec-admin`. The realm export uses the frontend
    names (the code that runs). Confirm.
28. **Q28 — realm export missing.** Spec §4.5 and PROMPT say the frontend repo already has
    `infra/keycloak/realm-kubesec.json`. It does not exist at `05c923c` (main) or in any open PR. See
    the overnight decision in `docs/decisions.md`.

## Final OpenAPI review (step 5)

Checked `api/openapi.json` (62 paths) against the tables above, path by path. Every row that is in
Phase 1 scope has an operation, and every operation is in a row. Differences from the step-0 plan,
all now reflected above:

- Shapes that grew or changed: `CourseDetail` (no `hasExam`), `LessonView.blocks`, `LabContent`
  (`lessonId`, `courseSlug`), `ExamInfo` (`passed`, `openAttemptId`), `AttemptResult.kubeAwarded`,
  `Subscription` (`paidPlan`, status `none|active|expired`), nullable `displayName`/`authorName`/
  `userName`, admin payment status `cancelled` instead of `failed`.
- Added beyond the mocks: `GET /me/orders`, `GET /me/stats`, `GET/PATCH /me/settings`,
  `GET /me/learning/courses/{slug}`, the admin moderation and revocation routes, `GET /admin/labs`.
- Not built in Phase 1 (answer 501): admin labs. Out of
  scope and absent: `/playgrounds`, CTF and classroom routes. The live routes came later (D-57).
- Events without an HTTP surface: `thread.replied` (community → notifications).

## Added in steps 20 and 21

Not derived from mocks. The shapes are in `api/openapi.json`; the rules are in the linked files.

| Routes | Module | Who | Notes |
|---|---|---|---|
| `GET /pages/{slug}` | catalog | anyone | The published page in the asked language, else Uzbek ([content-model.md](content-model.md)) |
| `GET /media/{id}` | catalog | anyone | Bytes of an uploaded image (D-228) |
| `/admin/pages…`, `POST /admin/media` | admin → catalog | administrators | Drafts, publish, history, restore; image upload |
| `POST /feedback` | feedback | anyone | Step 22: a text, the page and an optional screenshot (base64); limits per account and visitor (D-294 to D-297) |
| `/admin/feedback…` | admin → feedback | administrators | Step 22: list, one message, done or open again, delete, the screenshot's bytes |
| `/ctf/events…` | ctf | signed-in users | Events, challenges, flags, scoreboard, SSE stream ([ctf.md](ctf.md)) |
| `/admin/ctf/…` | admin → ctf | administrators | Challenges, events, monitor, YAML |
| `/admin/content/…`, `GET`/`PUT /admin/courses/{id}/teachers` | admin → catalog | administrators | Lesson and docs revisions, the docs tree, the review list, course teachers |
| `/admin/visual-lessons…` | admin → catalog | administrators | Visual lessons: drafts, review, publish, import, export |
| `/teach/content…`, `/teach/visual-lessons…`, `POST /teach/media` | admin → catalog | role `teacher` | The same without publish and return, for the teacher's own courses and visual lessons |
| `GET /teach/home` | admin → classroom, live, catalog | role `teacher` | Classes, lessons today, stuck students, drafts, overdue work (D-255, D-257) |
| `GET`/`PUT /teach/profile`, `GET /teachers/{slug}`, `POST /admin/teachers/{userId}/hide` | admin → accounts | teacher; anyone; administrators | The teacher's public page (D-259) |
| `GET /docs/page`, `/docs/history`, `/docs/search` | catalog | anyone | Docs by path, published revisions, full-text search (D-243, D-246) |
| `GET /visual-lessons/{slug}` | catalog | anyone | Only when a public text shows it (D-254) |
| `GET /me/learning/courses/{slug}/lessons/{lesson}/visual`, `…/visuals/{visualSlug}` | learning → catalog | the lesson's access rule | A visual lesson of a course (D-253, D-254) |
| `PUT /lessons/{id}/progress` with `anchor` | learning | signed-in users | Reading position of a text lesson (D-245) |
| `GET /classes/{id}/progress`, `GET /classes/{id}/students/{userId}/progress`, `PATCH /classes/{id}/announcements/{announcementId}` | classroom | the class's teachers and administrators; the author | D-256, D-258 |

## Added in step 22

| Routes | Module | Who | Notes |
|---|---|---|---|
| `POST /sign-up` `{ code, name, email, locale? }` | accounts → Keycloak | anyone, while the closed beta is on | `202` with no body, also for an address that has an account; `422 invite-code-invalid` for every unusable code; `404 sign-up-off` without the beta (D-289) |

While the beta is on, any authenticated route can answer `403 invite-only` (D-290).
