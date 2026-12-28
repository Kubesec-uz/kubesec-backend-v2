# Progress (resume file)

Read this first after an interruption. It says where the work stands in all three repositories
(`kubesec-backend`, `kubesec-frontend`, `kubesec-deploy`); the detailed history is in
`docs/progress.md` and `docs/decisions.md`. Nothing is pushed.

## Last interruption

- **When:** 2026-12-16 15:45 (+05). **Cause:** the machine was rebooted in an orderly way
  (`systemd-logind: System is rebooting`; the next boots came up with a newer kernel, so most
  likely a system update). Not disk (216 GB free on /home) and not memory (no OOM-killer lines
  in the journal of that boot).
- **Lost:** only the session's helper scripts in `/tmp` (tmpfs). Recreated.
- **Kept:** all commits and all uncommitted files. No stash in any repository.
- **Cleanup:** removed the scratch container `ks-kc-try`. The stopped containers
  `kubesec-{postgres,redis,mailpit,keycloak}-1` and `kubesec-test-{postgres,redis}` are kept
  (data of the local stacks). Nothing pruned: disk was not the cause.
  Note: `kubesec-backend/target` is 203 GB; `cargo clean` frees it at the cost of one full rebuild.

## Steps

The numbered text of steps 1–9 did not arrive with the resume message (its two placeholders were
empty), so the mapping uses the briefs recorded in the session: the overnight run (its steps 1–7,
all committed and reported in `docs/REPORT-overnight-2.md`) and the step added later.

| Step | Status | Commits |
| --- | --- | --- |
| Overnight run, steps 1–7 | done | backend `e5670b7`…`63e3bea`; frontend `940d0da`…`be2b77a`; deploy `588ee1c`, `9a7dc5d` |
| 10. Hide Keycloak from users | **done**, merged into `main` (fast-forward) on 2026-12-18 | backend `e7119fc`…(this file); frontend `b64c94a`…`2495255`; deploy `3a50bd1` |
| 11. Motion and interactions (web, admin, sign-in theme) | **done**, merged into `main` (fast-forward) on 2026-12-18 | frontend `f1fadd5`…`dd9ae1e` (parts below) |
| 11b. Follow-ups after step 11 | **done**, merged into `main` (fast-forward) on 2026-12-19 | backend `bf72df7`, (this file); frontend `ff07a7d`…`7334e88` |
| 11c. Landing hero in 4.5 s | **done**, merged into `main` (fast-forward) on 2026-12-19 | frontend `160af53`; backend (this file) |
| 12. Classrooms and Live | **done**, merged into `main` (fast-forward) on 2026-12-19 | backend `9875b95`…`31e12db`, (this file); frontend `2dca44b`…`e26273a`; deploy `1270cf4` |
| 13. Labs | **done**, merged into `main` (fast-forward) on 2026-12-20; report `docs/REPORT-step13.md` | backend `5dee401`…(this file); frontend `44f4c1b`…`528b28e`; deploy `a27e408`…`517f977` |
| 13b. Follow-ups after step 13 (problem codes, the 4409 test, a lab host and the KubeVirt driver) | **done**, merged into `main` (fast-forward) on 2026-12-20 | backend `bfc9660`…`e6aa150`, (this file); frontend `f8620f5`, `08e1de3`; deploy `2fc75f0`, `05c8837` |
| 13c. Follow-ups after 13b (lab host firewall, linux points root cannot fake, token renewal) | **done**, merged into `main` (fast-forward) on 2026-12-20 | backend `b9a671c`, `2c6a7ba`, (this file); deploy `79debba`, `bb9f698` |
| 14. The lab host on k3s and the real lab tests (part 1); the lab catalogue (part 2); the owner's answers (part 3) | part 1 **done**; part 2: the three k8s tracks **done** (30 labs `ready`), the seven linux tracks wait for the bare-metal host; part 3: answers 1–6 done, tracks 2 and 3 **done** (20 labs `ready` after their e2e on the lab host in step 16) | backend `5517b63`…`8265f9d`, `f51d1d1`, `616cb09`, `69cdc2b`, `b6e9298`, `2906530`, `1b982fb`, (this file); frontend `d81c1de`, `269170e`; deploy `47eb38e`, `8dd4b4b`, `3cc5f9f`, `4d25fa2`, `62bf41a`, `2fe8a1d`, `9a263bc`, `ab3fafe` |
| 15. The learners' lab catalogue | **done**, merged into `main` (fast-forward) on 2026-12-21 | backend `a81c257`, `b5e7e30`, `c423a21`; frontend `a807904`, `ffe9146` |
| 16. Design v2.4: /play and the dashboard heatmap; catalogue passes in `/me/stats`; the Bash and Git labs `ready` | **done**, merged into `main` (fast-forward) on 2026-12-21 | backend `4a165b7`, (this file); frontend `3a24574` |
| 17. The wordmark's ".uz" in green; the 30 k8s labs rerun on image 2026.12.21.3 | **done**, merged into `main` (fast-forward) on 2026-12-21 | backend `6da9c20` (this file); frontend `9beaf28` |
| 18. Faster local builds: cache mounts, the `fast` profile, `make up` builds only what changed, images from CI, `make dev` | **done**, merged into `main` (fast-forward) on 2026-12-21 | backend `9d0b834`, (this file); frontend `eb45a76`, `00ce28c`, `10b5067` (answers), `4447598`, `e9ad669` (CI run #19); deploy `79163e7`, `0efd60c` (README) |
| 19. Three languages, phase 1 (brief `STEP16.md`): uz, ru, en for the platform's own texts | **done**, merged into `main` (fast-forward) on 2026-12-22 | backend `b557cb4`…`5e30efa`, (this file); frontend `2f79519`…`8f93477`; deploy `397e564` |
| 19b. Step 19 follow-ups: LIVE in English, the leftover texts, refund refusal keys, the sign-in page language offered once | **done**, merged into `main` (fast-forward) on 2026-12-22 | backend `820ff82`, `f641ece`, `318db7a`, (this file); frontend `99cdeb6`, `d52f112`, `07f20c0`, `027f612`, `1cce141` |
| 19c. YouTube OAuth on the local stack: redirect URI on localhost, sessionless callback with a sealed single-use state and PKCE | **done**, merged into `main` (fast-forward) on 2026-12-22 | backend `7a75430`, (this file); frontend `61185aa`, `a64c865`; deploy `115c70f` |
| 19d. Lab host address: the VirtualBox VM on a host-only network (192.168.56.10), `LAB_KUBECONFIG` from `.env` | **done** on 2026-12-22 (deploy branch `wip/lab-env` fast-forwarded into `main`) | backend (this file, D-220); deploy `909e75f`, `cd813a0` |
| P. Production: one server (HAProxy, compose, Watchtower, random labels, wildcard certificate), the lab host through SSH tunnels, Gmail for e-mail | **running** on the server since 2026-12-22; waits for the owner (below); deploy `main`; step 22's way to deploy is not on the server yet | backend (this file, D-221…D-224); deploy `a767f89`, `5c8975a`, `2904fed`, `472c891`, `2392a63`, `06df443`, `7ca50d1`, `22b181c` |
| 20. Pricing notice, editable pages (About), the CTF engine | **done**, on `main` since 2026-12-23 | backend `b8d4fce`…`ba02604` (D-227…D-237); frontend `a09f6be`…`ae42588` (D-19.54…D-19.63); deploy `84474dc` (branch `wip/production`) |
| 21. One content model (lessons, docs), visual lessons, teacher pages, lesson drafts, repository docs | **done** on local `main` in all three repositories (2026-12-26); the content is drafts that wait for the owner's review (below) | backend `d2fb1f5`…`61c2b21`, (this file) (D-240…D-260); frontend `0dae3af`…`0d8b8ac` (D-19.64…D-19.85); deploy `cdc1d6f`…`8fe6e3f` |

## Step 10 (done)

Theme, realm, labs need a confirmed e-mail, profile at the first request (D-68), confirmation mail
with its own subject (D-69), hidden admin console, stack tests. Verified from empty volumes: backend
260 tests, frontend unit and fixture browser tests, `make check` 19 of 19, stack browser tests 5 of 5
(kubesec-deploy `docs/verification.md`). Not verified: the CI jobs (nothing is pushed), a Docker
server, a GitHub identity provider (needs an OAuth app).

Note for local runs: on 2026-12-18 another stack (not started by this work; root-owned
`kubesec-deploy/docker-compose.yml`, a copy of `compose.yaml`) held ports 8000/8001, so the checks ran
with ports 8100/8101 from a copy of `.env`.

## Follow-ups after step 11 (11b)

| Item | Result | Commits |
| --- | --- | --- |
| 1. WCAG 2.2.2: loops stop within 5 s | float once (5 s), blink 5×, pulse 3× (4.2 s), hero grid 5 s; only spinner and skeleton band loop (while loading). `reduced.spec.ts` runs every route with motion on too (62 tests): nothing over 5 s, everything still after 20 s. Exempt: the lab terminal's caret and the hero's one-shot 6 s lab-card bar (reference table; the ~10 s hero intro is flagged in frontend `docs/decisions.md`) | frontend `ff07a7d` |
| 2. Unsaved changes: Back, Forward, tab close | held through the Navigation API's `navigate` event (popstate is too late: Next's listener runs first, measured); leaving uses `navigation.traverseTo`; tab close: `beforeunload`. Known to hold in Chromium; elsewhere Back leaves as before | frontend `ad8e86e` |
| 3. Lesson page mobile Lighthouse 75 | cause: the video (1.79 MB) loaded with the page; now it loads on play. Mobile 75 → 100 (LCP 7,379 → 892 ms), desktop 96 → 100. Left as is, with numbers: fonts 226 KB, hls.js 179 KB gzip (Firefox only), legacy JS 14 KiB, unused JS 27 KiB | frontend `36e1bcb` |
| 4. Rust build cache | `debug = "line-tables-only"` for dev and test in `Cargo.toml` (CI env vars dropped), README "Disk space" (`cargo clean`, `cargo sweep`). From empty: build 120 s, tests 31 s (all pass), `target/` 7.7 GB (full debug info: 158 s, 19 GB) | backend `bf72df7` |
| 5. Stack images | `web`, `admin` and `auth-theme` `:dev` rebuilt in Podman from frontend `7334e88` with the repo's `.env`, as `make up` builds them (admin links to port 8000, as before). Their files carry the follow-ups (loop counts, `preload:"none"`, `traverseTo`); the stack on 8100/8101 started healthy from them and `check.sh` passed 19 of 19; stopped again | — |
| Found while testing | a dialog opened from a menu item lost the focus return in 8 of 10 runs (race with the menu's exit); now 10 of 10. The lab page's reduced check raced xterm's lazy load (mask fixed) | frontend `7334e88`, `ff07a7d` |

Checks on frontend `7334e88`: browser tests web 49, admin 22, reduced 124, a11y 124; turbo lint,
typecheck, test 23/23; prettier clean. All pages: Lighthouse mobile 99/100/100/100, desktop 100
everywhere; shipped code vs step 11 +118 B JS / +9 B CSS (web), +174 B / +2 B (admin).

**Next action (11b):** none. Then 11c (below).
Cleaned up: the stack and the test containers are stopped, the Podman service is stopped, the
port-override `.env` copy is deleted. Not done: a run on Firefox or Safari (holding Back is
measured on Chromium only).

## Landing hero in 4.5 s (11c)

Brief: keep the hero's sequence, compress it to at most 4.5 s (faster typing, bar about 2 s,
overlaps), meet WCAG 2.2.2 without a pause control, remove the test exception. Done: everything in
the hero, its loops included, runs from 0 to 4.5 s (measured: 4,500 ms over 143 animations; it was
13,000 ms); the lab-card bar exception is gone; the review video is recorded again. Checks on
frontend `160af53`: web 50, admin 22, reduced 124, a11y 124; turbo 23/23; prettier clean. Landing
mobile Lighthouse: median score 99 before and after (blocking time median 126 → 139 ms, within the
run-to-run spread; main-thread work unchanged). Times and reasons: kubesec-frontend
`docs/decisions.md`, "The landing hero in 4.5 s".

The stack's `web:dev` image is from `7334e88` (11b): it has the old hero timing until it is built
again.

**Next action:** none (step 12 below).

## Step 12: classrooms and live lessons

Brief: `~/code/Kubesec/STEP12.md` (lead and four workers; Phase 0 contract, Phase 1 in parallel
worktrees, Phase 2 merge and checks).

| Phase | Status | Commits |
| --- | --- | --- |
| 0. Contract: OpenAPI (classroom 23, live 17 new, admin 5 operations), WebSocket messages, migrations pre-assigned per worker, frontend types | done | backend (this file); frontend `2dca44b` |
| 1. W1 classroom, W2 live, W3 providers, W4 frontend | done (worktrees under `.work/wt`, branches `wip/12-*`) | W1 `5fc36c9` `df6ab34` `4d97cb9`; W2 `b3029aa`…`cd382bf`; W3 `5c7a68b`…`857756a`; W4 `1b6f568`…`f53b053` |
| 2. Merge, all checks, real-stack browser test, images | done | backend `44718d7` (W2), `31e12db` (W3); frontend `4d901d9` `be09aa5` `e496811` `e26273a`; deploy `1270cf4` |

Phase 0: every new route is a stub that answers 501, so the generated OpenAPI is the contract
(D-70); decisions D-70 to D-79; owners, rules and migrations in `docs/step12-contract.md`. Checks:
fmt, clippy `-D warnings`; tests of live 9, admin 3 + 44, notifications 7 + 11, core-api 13 + 6
(all migrations applied, classroom included); frontend turbo 23/23. The test Postgres had 1,293
leftover test databases (tests never drop theirs); PostgreSQL 18 loads the statistics of all of
them into dynamic shared memory at start and filled the container's 64 MB `/dev/shm`, so every
test failed with "No space left on device". The leftover `t_*` databases were dropped.

Phase 1: four workers in parallel worktrees, each running only its own tests. Decisions: W1
D-80 to D-84, W2 D-90 to D-99, W3 D-100 to D-109 (provider documentation read once, into
`docs/providers-notes.md`, with the live calls to verify with real credentials).

Phase 2 (lead): W1 fast-forward, then W2 and W3 merged with conflicts resolved by keeping both
sides (worker jobs, pipeline tests, notification arms, decisions); the recording poll lives once,
in `PgLive::poll_recordings`. D-110: the BigBlueButton callback answers 410 for an unknown meeting
(the documented code that stops its retries); contract and frontend types follow. Checks, once on
the merged trees:

- backend: fmt; clippy `-D warnings`; `cargo deny check` ok; `cargo audit` (7 allowed warnings, as
  before); `cargo test --workspace` 342 passed, 0 failed, 6 ignored (52 binaries).
- frontend: turbo lint, typecheck and test 23/23 (web 55, admin 22, ui 100, api-client 14, auth 12,
  auth-theme 8, tokens 4 + 1 skipped); prettier; e2e tsc; builds. Playwright with `--retries=0`:
  web 65, admin 26, a11y 138 (1440 and 390, axe, overflow), reduced 138 (incl. motion ≤ 5 s).
  The fixture suites need the CI build settings (`NEXT_PUBLIC_USE_MOCKS=true`,
  `NEXT_PUBLIC_LESSON_HLS_URL`); a build without them fails 15 web tests on the "not ready" screens.
- real stack (Podman, 8100/8101, `KUBESEC_LIVE_FAKE=true`, images core-api, worker, web, admin
  rebuilt; auth-theme unchanged, from cache): `scripts/check.sh` 19/19; stack Playwright 7/7, twice
  back to back (class: create, join by code, assign, complete, teacher sees progress; live lesson on
  the fake provider: schedule, join, chat, end; the sign-in tests).

Found and fixed in Phase 2: the web class list called the administrators' `GET /classes` (403 for
everyone else; the fixture API had the two routes swapped) instead of `GET /me/classes`; the
reduced-motion test raced the live chat's first message (flaky on two live pages); the stack spec
signed in a learner as the teacher and read the lesson URL before navigation; one-time codes were
refused at a window boundary and when reused across runs (`freshStaffCode` waits for a new window);
the step 10 lab stack test expected "Bajardim", which motion step 5g replaced with "Tekshirish" when
the sample shell is on. The test Postgres filled its 64 MB `/dev/shm` again (1,238 leftover test
databases; one full workspace run leaves 226); the `t_*` databases were dropped.

Open: tests never drop their databases (see above); the brief's heatmap names 5 colours, the
board's profile heatmap has 4 levels (0–3) and the API returns 0–3, so 4 are used; assignment
targets carry no course slug (links use the first 100 catalog courses); the admin schedule form
lists the first 100 users as teachers (no teacher list in the API); BigBlueButton join links have
no documented expiry (`expiresAt` stays null). YouTube (14 checks) and BigBlueButton (9 checks) need
the user's credentials to verify: `docs/providers-notes.md`, "Live calls to verify".

**Next action:** none; step 12 is done. Real providers wait for YouTube/BigBlueButton credentials.
Nothing is pushed; CI has not run on these commits.

## Follow-ups after step 12 (12b)

The product owner's answers of 2026-12-20 to the step 12 report, items 1–7. All on `main`.

| Item | Commits |
| --- | --- |
| 1. Heatmap levels 0–4 in five colours (#161B22, #0E4429, #006D32, #26A641, #39D353), D-112 | backend `82e22ab`; frontend `d7a4e4c` |
| 2. Assignment targets carry `courseSlug` and `lessonSlug`; no catalog lookup | backend `ac5f2fe`; frontend `013b0aa` |
| 3. `GET /admin/teachers` (teacher role from Keycloak, search, cursor), D-113; admin picker | backend `05b6208`; frontend `51d4702`; deploy `2f2a25a` |
| 4. BigBlueButton join: our single-use link (60 s), room URL made on open | backend `a2c01eb`; frontend `c813cd9` |
| 5. Tests drop their databases; test containers and volumes removed, D-111 | backend `e417fac` |
| 6. BBB recording callback: JWT (HS256, shared secret) verified before any lookup, cited | backend `6464ff9` |
| 7. `NEXT_PUBLIC_USE_MOCKS=false` by default in kubesec-deploy; how to turn it on | deploy `9d45637` |

Item 3 needs the realm-management role `view-realm` for core-api's service account (role and
client scope; Keycloak checks `requireView(realm)` before listing a role's users). Measured: 403
without it; the role alone still 403; both: works. The realm file has it; a kubesec-deploy stack
started before needs `make keycloak-roles` once. D-110 got a dated correction: BigBlueButton 4.0
posts the callback once and does not retry.

Checks on the final trees:

- backend: fmt; clippy `-D warnings`; boundaries; `cargo deny check` ok; `cargo audit` (7 allowed
  warnings, as before); `scripts/test.sh --workspace --all-features` 350 passed, 0 failed, 6 ignored
  (52 binaries); test databases left 0; test containers removed; the volume list is the same as
  before the run. OpenAPI drift test 5/5. `make test-keycloak`, accounts half: passes on a fresh
  import.
- frontend: turbo lint, typecheck, test 23/23 (web 58, admin 24, ui 101, api-client 14, auth 12,
  auth-theme 8, tokens 4 + 1 skipped); prettier; e2e tsc. Playwright on CI-like builds,
  `--retries=0`: web 65, admin 26, a11y 138, reduced 138. Heatmap colours read from the built
  pages: exactly the five above; the admin schedule dialog checked at 1440 and 390 px.

Found and fixed: the a11y spec sometimes ran axe on `/learn` before React revealed the streamed
dashboard (the h1 still in a hidden segment in 2 of 12 loads; 4 of 16 runs failed); it now waits
for the skeletons to go, like the reduced spec (frontend `afdd4dd`; after: 20/20 and 138/138).

Open: `make test-keycloak`'s platform half (`keycloak_live`) fails since D-62 (2026-12-18): its
temporary `kubesec-admin` user is staff and must set up a one-time code before a token is issued.
Not changed here (fixed in 12c below). The step 12 "Open" items above are answered by this section except the live
provider checks, which still need YouTube and BigBlueButton credentials.

**Next action:** none. Nothing is pushed; CI has not run on these commits.

## Follow-ups after 12b (12c)

The product owner's two follow-ups of 2026-12-20. All on `main`.

| Item | Commits |
| --- | --- |
| 1. `keycloak_live` signs in as staff: enrols TOTP with `KUBESEC_DEV_TOTP_SECRET` on Keycloak's setup page, then password + code (a wrong code refused); D-12 note | backend `7a3310e` |
| 2. Least privilege: no `view-realm` for core-api; roles kept in `accounts.profiles` (gate + admin API), `GET /admin/teachers` from our database, D-114 (replaces D-113's source) | backend `a6bf710`, `c083ac9`; deploy `509e65d`; frontend `7e08473`, `b37eedb` |

Item 1: the setup page keeps the key the form posts back (Keycloak 26.8.2
`UpdateTotp.processAction`). `KUBESEC_DEV_TOTP_SECRET` is in `.env.example` (placeholder); the
user's git-ignored `.env` got the line from kubesec-deploy's `.env` (the 43 lines before it unchanged).
A code from another key is refused (mutation).

Item 2: roles stored are the `Role` values, as of `roles_at` (token `iat`, or `clock_timestamp()` of an
admin change); an older token never takes them back (also checked inside the upsert; mutation without
that check fails the accounts test). Limits in D-114: Keycloak-console changes arrive with the
person's next call; profiles from before fill at the next call. Realm file: core-api gets
`manage-users` and `view-users` (role and scope), guarded by a CI test. `make keycloak-roles` is
gone; this machine's deploy Keycloak, which had `view-realm` from it, was set back with kcadm. A stack
where someone ran it keeps `view-realm` until it is taken back the same way or `make reset`.

Checks on the final trees:

- backend: fmt; `make lint` (clippy `-D warnings`, boundaries); `cargo deny check` ok; `cargo audit`
  (7 allowed warnings, as before); `scripts/test.sh --workspace --all-features` 352 passed, 0 failed,
  6 ignored (52 binaries); test databases left 0, volumes unchanged; OpenAPI regenerated (teachers:
  no 503). `make test-keycloak` (Keycloak from the current realm file: "view-users manage-users",
  role and scope): all three pass (staff sign-in, every Admin API call with a 403 for a role's members,
  core-api's admin routes and teacher list); against the old realm file (with `view-realm`) the 403
  check fails, as it should.
- frontend: turbo lint, typecheck, test 23/23; prettier; e2e tsc and eslint.
- real stack (Podman, 8100/8101; core-api, worker, web, admin rebuilt, 27 min): migration 0004
  applied; the teacher's profile had no roles before, `{teacher}` after the sign-in; stack Playwright
  8/8 twice (new: the admin's schedule form finds the teacher, a learner is not found); core-api
  logged no error.

**Next action:** none. Nothing is pushed; CI has not run on these commits.

## Follow-ups after 12c (12d)

The product owner's three items of 2026-12-20. All on `main`.

| Item | Commits |
| --- | --- |
| 1. Segmented tab control: one shared component (padding, gaps, pill sized to its label, no wrapping, focus ring, scrolling track), every page uses it; browser test at 1440 and 390 on a demo with short and long labels and on 12 routes | frontend `a38180b` |
| 2. Community and CTF gaps: thread page, "Savol berish", moderation for teachers and admins (D-115), tag filter and paging, tabs in the address, per-tab error and empty states, comment paging and errors, notification links; the gap list is in kubesec-frontend `docs/decisions.md` | backend `a589dba`; frontend `17241d5` |
| 3. Bootstrap admin, no default password (D-116, runbook section 7) | backend `83ef530`; deploy `af7ffef`; frontend `f3b55d6` |

Not buildable without an API (item 2):
- CTF competitions and "Mening bayroqlarim" (Phase 3 ctf-service);
- the "Yechilgan" column and the board's BAYROQLAR/LABLAR columns;
- event sign-up.

The Telegram button is hidden until its address is known.

Checks on the final trees:

- backend:
  - `make lint`;
  - `scripts/test.sh --workspace --all-features`: 364 passed, 0 failed, 8 ignored; test databases
    left 0;
  - `cargo deny check` ok; `cargo audit`: 7 allowed warnings, as before;
  - `make test-keycloak` against the compose Keycloak 26.8 and Mailpit: all four pass (staff
    sign-in with a one-time code, Admin API calls, admin routes, the bootstrap admin).
- frontend:
  - turbo typecheck, lint and test 23/23; prettier;
  - full e2e with fixtures: 411 passed (3.2 min), after the community work;
  - segmented project 78/78 with `--repeat-each=3`.
- mutations, each caught:
  - segmented: the old look;
  - moderation: the teacher branch, the reply link;
  - community UI: five breaks, 6 tests fail;
  - bootstrap: lock, resume, blocked admins, existence check.
- Not done: a real-stack run (Podman, 8100/8101) of the community screens. The fixture API is typed
  against core-api's OpenAPI, and the moderation routes are tested in the admin module.

**Next action:** none. Nothing is pushed; CI has not run on these commits.

## Follow-ups after 12d (12e)

The product owner's two items of 2026-12-20. All on `main` (backend and frontend fast-forwarded
from `wip/12e`).

| Item | Commits |
| --- | --- |
| 1. D-115 narrowed (D-117): realm role `moderator` (staff, so a one-time code); moderators and administrators hide any thread, reply or comment; a teacher hides only comments on lessons their own (not archived) classes have, by a lesson or by its whole course. Lesson comments are new (`lesson:{id}`), because without them the teacher rule had nothing to act on. Permission matrix 13 callers × 7 kinds, rights read, audit `as`/`on`, admin role editor, runbook section 8 | backend `8e4ec39`; frontend `7cafe4d`; deploy `9f36860` |
| 2. Real-stack run of the community screens: question, reply, notification opening the thread, moderator hiding a reply and the question, what the author sees, a teacher on lesson comments, the role editor | frontend `78957fd` (the bug it found), `c3d4e47` (stack specs) |

What the run found: in the admin app, saving roles never said "Saqlandi". The form was keyed by
the roles, so the save's revalidation mounted a new form (frontend `78957fd`). Everything else that
failed at first was in the new stack test itself (selectors, state the stack keeps between runs).

Checks:

- backend:
  - `make lint`;
  - `scripts/test.sh --workspace --all-features`: 366 passed, 0 failed, 8 ignored; test databases
    left 0;
  - mutations 8 of 8 caught: archived classes, any class member, a lesson assignment covering its
    course, teachers forum-wide, no `teacher` role needed, a rights read without classes, comments
    and the thread ignoring the viewer;
  - runbook section 8 on the backend compose Keycloak, whose realm was imported before the
    change: `moderator` missing; after the two kcadm lines as written, present with `staff`;
  - `make test-keycloak` against that Keycloak (26.8) and Mailpit: all four pass, among them
    `e2e::admin_routes_work_without_view_realm`, where an account given only `moderator` has
    `staff`;
  - not run: `cargo deny` and `cargo audit` (no dependency change).
- frontend:
  - turbo typecheck, lint and test 23/23; prettier;
  - full fixture e2e 413 passed (2.9 min);
  - mutations 4 of 4 caught (teachers forum-wide, a teacher on every lesson, own hidden comments
    unmarked, a hidden thread keeping its reply form); the roles form fix failed its test before;
  - stack suite on a fresh kubesec-deploy stack (Podman, 8100/8101, images rebuilt from these
    trees): 11 passed (3.6 min), with `community.spec.ts` (3 tests).

**Next action:** none. Nothing is pushed; CI has not run on these commits.

## Step 13: three bugs before the labs

Found on the owner's local stack (deploy 9f36860), fixed before Phase 0 of the labs. All on `main`.

| Bug | Commits |
| --- | --- |
| 1. `/live/studio` crashed (core-api's 400 for id `studio` thrown from `generateMetadata`): a studio page of its own (guest → sign in, learner → "no access", teacher → the studio of their next lesson); every `[id]`/`[slug]`/code parameter of web and admin checked before the API is called; broken percent escapes are a 404 instead of Next's 500; a walk over every navigation link per role | frontend `44f4c1b` |
| 2. An older `.env` lacked eight later variables: `make up` adds what `.env.example` has and `.env` lacks, never changes a value, generates `KUBESEC_SEALER_KEY`, prints names only | deploy `a27e408` |
| 3. `POST /api/v1/checkout` → 503 on a stack without payments: billing is a switch, off by default (D-118); off, checkout and the provider webhooks are not routed (404) and the web app offers no checkout | backend (this commit); frontend `f523e38`; deploy `dd73966` |

Also: the merged branches `wip/12e` and `wip/step-12` deleted in backend and frontend
(`git branch -d`); `wip/step-11*` stay (not named in the brief).

Checks:

- backend: `make lint`; `scripts/test.sh --workspace`: 367 passed, 0 failed, 8 ignored;
  `e2e::billing_off_hides_checkout_and_webhooks` fails with the payment routes mounted (checkout
  answered 503);
- frontend: turbo lint, typecheck and test; prettier; fixture e2e 426/426 (3.5 min), with project
  `routes` (6 of 12 failed on the old build) and `billing-off` (fails against the billing-on
  server); the bug-1 commit checked as staged (typecheck 3/3, eslint, unit 63, prettier);
- deploy: `make test` (4 cases; the old script fails them);
- real stack: project `ks13` on 8100/8101 with images rebuilt from these trees and a copy of the
  owner's `.env` completed by `sync-env.sh` (it added the eight names plus the billing switch;
  a second run added none): stack suite 13/13 (4.2 min), with the new `routes.spec.ts` and
  `billing.spec.ts`.

## Step 13 Phase 0: the labs contract

Brief: `~/code/Kubesec/STEP13.md`. The lead wrote the contract; workers have not started.
`docs/step13-contract.md` says where each part is, who owns what and the rules the code does not
show; decisions D-119 to D-126.

| Part | Where |
| --- | --- |
| Template format: JSON Schema (draft-07, strict) and the types; 3 seed lab drafts | `api/lab-template.schema.json`, `crates/labs/src/template.rs`, `labs/*.yaml` |
| Sessions (state machine with `error`), checks (10 types, one result shape), SSE events, terminal tickets and frames | `crates/labs/src/{session,check,events,terminal}.rs` |
| Driver trait, fake driver (usable across processes), skeleton of the real drivers | `crates/labs/src/{driver,fake}.rs`, `crates/lab-drivers` |
| 11 learner routes, 13 admin routes (501 stubs) | `crates/labs/src/adapters/http.rs`, `crates/admin/src/adapters/labs.rs`; `api/openapi.json` |
| Tables: templates, sessions, seeds, check runs, usage, outbox, settings, pools, warm pool | `crates/labs/migrations/0001`–`0003` (spare 0004 W1, 0005 W2, 0006 W3) |

Checks: `make lint` (the boundary check now covers `labs`); `scripts/test.sh --workspace`: see the
commit message for counts; the 3 seed labs validate against the schema and 4 broken variants
fail it (ajv, from the frontend's dependencies).

The owner's answers (2026-12-20) are in the contract: D-127 (KubeVirt preferred, a passed lab
closes after at most 10 minutes, seed labs imported as drafts, `KUBESEC_DEV_AUTOPUBLISH_LABS`).
Before the workers started: D-128 (`labs::seed`, `labs::keys`, `LabNudge`, pinned `kube` and
`k8s-openapi`, the lab cluster moved to W3) and one admin trait per owner (backend `1354bde`,
`1963ce6`, `5647e02`; frontend `343a7a2`).

**Workers** (started 13:52, due 16:45), worktrees under `~/code/Kubesec/.work/wt/`:

| Worker | Branch | Worktrees |
| --- | --- | --- |
| W1 orchestrator (sessions, limits, orchestrator, vcluster driver) | `wip/13-orchestrator` | `be-orchestrator`, `dp-orchestrator` |
| W2 checker and templates (validator, checker, seed labs, linux driver) | `wip/13-checker` | `be-checker`, `dp-checker` |
| W3 lab cluster and terminal-gateway | `wip/13-terminal` | `be-terminal`, `dp-terminal` |
| W4 frontend | `wip/13-frontend` | `fe-frontend` |

Shared for the workers, on the lead's Podman (`.work/podman/storage`): test servers
`kubesec-w13-postgres` (127.0.0.1:44791) and `kubesec-w13-redis` (127.0.0.1:45771); the lab
cluster (W3) with its kubeconfig at `.work/lab-cluster/kubeconfig`; `.work/tools/bin/podman`
wraps Podman for that storage. Worker rules: the session scratchpad `w13-rules.md`.

Next (lead): merge W1 → W2 → W3 → W4 into `main`, full checks, the three services in
kubesec-deploy, real-stack run, cleanup (`target/`, Podman storage), report.

## Step 13 Phase 2: merging the workers

All four workers finished (W1 82 min, W2 75 min, W3 49 min, W4 55 min). The lead merges into
`wip/step-13` in each repo; `main` moves only when everything there is green.

| Merge (backend `wip/step-13`) | Commit | Tests after it |
| --- | --- | --- |
| W1 sessions, lab-orchestrator, vcluster driver (D-130–D-136) | `2663f16` | 410 passed, 10 ignored |
| W2 templates, lab-checker, seed labs, linux driver (D-140–D-149) | `f43ef4c` | 439 passed, 13 ignored |
| W3 terminal tickets, terminal-gateway, lab cluster (D-150–D-158) | `fdaa8ac` | 457 passed, 0 failed, 13 ignored; `make lint` clean; OpenAPI unchanged |

Conflicts were in the shared seams (`LabsState`, `labs::lib` re-exports, the admin labs module,
core-api's router, `labs-notes.md`); each worker's part is kept and the tests use W1's
`LabsState::new` with local ports.

Blocked on this host without sudo (isolation not weakened; the report lists the owner's commands):

- gVisor: `runsc` needs the `cpuset` cgroup controller, which systemd does not delegate to users.
  The vcluster driver reports `LAB-RUNTIME` and marks the pool unhealthy (D-135); k8s labs never
  fall back to runc.
- KubeVirt (the chosen linux driver, D-127): virt-controller crashes at the inotify limit (128)
  and virt-handler cannot chmod `/dev/kvm` in a rootless node (D-147). Linux labs run on the fake
  driver locally.

Since the merges (lead, decisions D-129, D-160–D-163):

- deploy `wip/step-13`: W3 `850b0f0`, W1 `02b0c84`, W2 `18cbdac` merged (no conflicts); `7d2e60b`
  adds the three lab services to compose (fake driver, D-129), the proxy's terminal host (socket
  path only, D-160) and a kubeconfig per lab service from `make lab-cluster` (checked: each
  identity's rights; the orchestrator's admission policy refuses writes outside labelled `lab-*`).
- frontend `wip/step-13`: W4 merged (`5a15246`, tree identical to W4's branch); lint, typecheck,
  prettier; unit 232 passed, 1 skipped; fixture browser suite 459 passed, 1 flaky (below).
- backend: `make test-labs` (`009b68a`, D-161) with a second right way per k8s seed lab; a test of
  the learner's network position on the real cluster (`68bb88b`, D-162); seed lessons `lab-02`,
  `lab-03` for the k8s seed labs (`466c74d`).
- `make test-labs` is three targets (`d5a1af8`), so `make -k` runs every suite. Here: k8s seed
  labs 4 passed (62.7 s); vcluster control plane and network tests passed, the gVisor shell test
  fails as designed (LAB-RUNTIME); the linux lab on systemd passed once (15.2 s) and failed twice
  while images were building ("systemd did not start": the inotify instance limit, 128).
- Real stack (project `ks13` on 8100/8101, my Podman storage; the user's stack untouched): all 13
  services healthy, `check.sh` all ok, the seed labs imported (inserted=3, then 0 on restart),
  terminal Origin check (other origins 403, web origin 101), frontend `528b28e` adds the stack
  test `e2e/stack/labs.spec.ts`; the whole stack suite 14 passed.
- Bug found there and fixed in `0526d10`: the orchestrator picked the driver by name only, and
  both fakes are named `fake`, so linux environments were destroyed through the k8s fake; the
  reaper then removed them as leftovers about 60 s later and the shared `fake-pool` row flipped
  kind. It now picks by kind and name; the fakes report pools `fake-k8s` and `fake-linux`; the
  orchestrator tests run with the production driver order (4 of 6 failed before, 6 of 6 now).
  Workspace 457 passed, 16 ignored; `make lint` clean.

Flaky, not changed: fixture test `labs.spec.ts:196` (terminal reconnect, the 4409 text) failed
once in the full suite and passed on retry; 40 of 40 alone. Cause not found; a fix would be a
guess. Under 16 workers, `labs.spec.ts:247` once ran axe before the page title arrived.

After the rebuilt lab images (lead):

- On the stack, the expired linux session's environment was removed by the orchestrator 4 ms
  after expiry, with no reaper line; the whole stack suite passed again (14).
- `7cad75e` (D-164): the renamed pool's old row `fake-pool` stayed in `labs.pools`, healthy with
  capacity 10, and counted for the queue limit, the admin overview and the metrics. Each round now
  forgets the pools no driver reports (except a kind whose driver did not answer). The new test
  fails without it; workspace 458 passed, 16 ignored; lint clean. On the stack: `removed=1`.
- deploy `517f977`: `make lab-cluster-down` now removes all three service kubeconfigs.
- `make test-labs-linux` passed (5.0 s) once the lab cluster was down (121 of 128 inotify
  instances were in use while it ran, 69 after).

Done: `main` fast-forwarded in all three repos, `wip/13-*` deleted (`wip/step-13` kept); cleanup
in the report, section 12 (`target/` removed, my Podman storage 82 GB → 4.7 GB).

## Follow-ups after step 13 (13b)

Brief: (1) machine-readable codes for refused lab starts and other lab errors, in the existing
problem `code` field, with one Uzbek text per code in the frontend and a test per code; (2) the
intermittent 4409 test in `labs.spec.ts`, fixed at its race, with no retries added; (3) no lab
cluster as root on the laptop. KubeVirt is developed against a separate bare-metal lab host, which
needs a `LAB_KUBECONFIG` setting, a host guide from the official docs, and the KubeVirt driver
written from the docs with unit tests. Branch `wip/step-13b` in all three repos.

| Item | Status | Commits |
| --- | --- | --- |
| 1. Problem codes (D-165, frontend D-W4.23) | done | backend `bfc9660`, `adb1d9c`, `e6aa150`; frontend `08e1de3` |
| 2. The 4409 test | done | frontend `f8620f5` |
| 3. Lab host, `LAB_KUBECONFIG`, KubeVirt driver (D-166, D-167) | done; **not yet run on a host** | backend `82c4863`; deploy `2fc75f0`, `05c8837` |

1. **Problem codes.** The codes are kebab-case like the existing ones: EMAIL_NOT_VERIFIED is
   `email-unverified`, then `lab-active-exists`, `lab-daily-limit`, `lab-queue-full`,
   `lab-paused`, `lab-template-unpublished`, and eleven more (the table is in D-165). LAB_RUNTIME
   stays a session `errorCode` (`LAB-RUNTIME`): a start while the runtime is down is queued, not
   refused. The frontend has one Uzbek text per code. Both tables are typed over the generated
   schema, so a new code does not compile until it has a text.
   **Red commit:** `adb1d9c` fails `openapi::enum_values_are_machine_keys`. That test took
   `LAB-RUNTIME` for a Rust variant name; the lab crates' tests I ran at that commit did not
   include it. `e6aa150` narrows the check to UpperCamelCase and adds a test that it still
   catches variant names.
2. **4409.** Cause: "Qayta ulanish" switched to connecting while the closed connection's address
   was still kept, so the terminal opened the used ticket again. When `close(4409)` hit that extra
   socket, the text never came. The fix clears the connection first. The fixture terminal now
   refuses a reused ticket with 4401, as the gateway does. Before: 3 of 3 runs failed. After: 30
   of 30 passed (`--repeat-each 30`, no retries).
3. **Lab host.**
   - `make lab-cluster LAB_KUBECONFIG=<admin kubeconfig>` (`lab-cluster/remote.sh`), `make up
     LAB_KUBECONFIG=...` (`compose.lab.yaml`) and `make lab-cluster-verify LAB_KUBECONFIG=...`
     target the host.
   - kubesec-deploy `docs/lab-host.md` covers Kubernetes 1.37, containerd, gVisor, Calico,
     local-path-provisioner and KubeVirt 1.10 on Fedora or Ubuntu.
   - The backend driver is `crates/lab-drivers/src/linux/kubevirt/`: SSH through the VMI's
     port-forward, host keys pinned per environment, one key file per service.
   - RBAC is trimmed: no console, and no VMI reads for the checker or the gateway.
   - Tests: 47 unit tests here; `#[ignore]` real tests run by `make test-labs-kubevirt` on the
     host.
   - Measured on the laptop: with `cpuset` delegated, gVisor still fails in the rootless kind
     node ("loading device filter: operation not permitted"). `verify.sh` says BLOCKED.

Checks at `e6aa150` / `08e1de3` / `05c8837`:
- **Backend:** workspace 493 passed, 0 failed, 18 ignored; `make lint` clean; `cargo deny` ok;
  `cargo audit` shows only the 7 allowed warnings, as before; `api/openapi.json` current.
- **Frontend:** lint, typecheck and prettier pass; unit tests 237 passed, 1 skipped (fresh, no
  cache); generated `schema.ts` current; fixture browser suite 461 passed, 0 flaky, 0 failed (3.8 min, after a CI-like rebuild of the committed tree; the 4409 test passed on its first try).
- **Deploy:** `make test` passes. The local `make lab-cluster-verify`: kvm, mirror, netpol and
  rbac PASS, gvisor BLOCKED.

**Waiting for the owner:** set up the lab host as kubesec-deploy `docs/lab-host.md` says, then,
from the laptop:

```
make lab-cluster LAB_KUBECONFIG=../.work/lab-host/admin.conf
make lab-cluster-verify LAB_KUBECONFIG=../.work/lab-host/admin.conf
(cd ../kubesec-backend && make test-labs-kubevirt)
```

The last command prints the VM boot time, which sizes the warm pool.

## Follow-ups after 13b (13c)

Brief: (1) `docs/lab-host.md` must not turn the host firewall off: the rules Calico, Kubernetes and
KubeVirt need, from their docs, a version that keeps the host firewall on, and the host on its own
network segment; (2) the D-166 mitigation: in every linux seed lab the points rest on checks the
learner's root cannot fake, with a validator rule and the threat in the template guide; (3) a
documented way to renew the lab services' 7-day tokens: a make target in a systemd user timer on
the laptop, and a note on how the services get credentials on the lab host. Branch `wip/step-13c`
in the repos it touches.

| Item | Status | Commits |
| --- | --- | --- |
| 1. A firewall that stays on (D-169) | done | deploy `79debba`; backend `2c6a7ba` |
| 2. Linux points root cannot fake (D-168) | done | backend `b9a671c` |
| 3. Token renewal (D-170) | done | deploy `bb9f698`; backend (this commit) |

1. **A firewall that stays on.**
   - `docs/lab-host.md` has three layers. Step 0 (new) puts the host on a segment of its own:
     22 in from the admin network, 6443 from the platform, nothing else, and outbound only DNS,
     NTP and HTTPS. firewalld or ufw stays on through the install. From step 7 on, Calico's host
     endpoint protection (`lab-cluster/host-firewall.yaml`) is the firewall.
   - The guide's ports appendix lists what Kubernetes, Calico and KubeVirt document, with links.
   - `make lab-cluster` refuses a lab host without the firewall. `make lab-cluster-verify` reports
     it on the line `hostfw`. Its netpol line now checks that default-deny keeps a pod off its
     node's kubelet.
   - Measured in a throwaway kind cluster with Calico v3.33.1. Only the admin machine reached 22
     and only the platform reached 6443; 10250, 2379, 2380, 179 and 5473 were dropped. With
     Calico's default failsafe ports, 22, 6443, 2379, 2380, 179 and 5473 were reachable by anyone.
2. **Points root cannot fake.**
   - `http` and `tcp` checks take `from: outside`. The checker then reaches the machine's port
     from outside it, through the driver's new `connect_outside`; on KubeVirt that is the VMI's
     port-forward, the same path SSH takes. It runs nothing in the machine.
   - The validator wants the checks that hold against root (seeded `answer`, outside `http` and
     `tcp`) to reach `pass_points`. It also wants the in-machine checks unable to make up for a
     missing one.
   - `logs-find-crash` is version 2: answer 40, outside `/health` 50, `service` 10, pass 90.
     payment-api binds `0.0.0.0`.
   - The guide is the new `docs/lab-templates.md`.
   - Measured: a systemd container with a fake `systemctl` passes the in-machine check and gets 50
     points, no pass. With the real service, 100.
   - An existing dev database keeps its published version 1 of the lab until an administrator
     publishes version 2.
3. **Token renewal.**
   - Each lab service has a directory with `kubeconfig` and `token`; the kubeconfig names the token
     by a relative `tokenFile`. kube-client re-reads the file once its copy is 50 s old, so a
     renewed token reaches a running service within a minute, without a restart. The stack mounts
     the directories, because a mounted file would keep showing the old token.
   - `make lab-tokens [LAB_KUBECONFIG=…]` renews the tokens. `make lab-tokens-timer` installs a
     daily systemd user timer (`Persistent=true`) that runs it; `make lab-tokens-timer-remove`
     removes it. The owner installs it: `~/.config` is outside the workspace.
   - In production the services run as pods on the lab cluster, with tokens the kubelet rotates,
     on a node with no learners' workloads (kubesec-deploy `docs/lab-host.md`). `lab_drivers::client`
     then needs an in-cluster fallback, which is not written yet.
   - Measured: a 51 s test shows kube-client picking up a renamed token; a mounted directory showed
     the new token in a running container and a mounted file did not.
   - A lab host set up before this change needs `make lab-cluster LAB_KUBECONFIG=…` once for the
     new layout.

## Step 14: the lab host on k3s, real lab tests

Brief: turn the VirtualBox VM "kuber" (Rocky Linux 10.3, 8 vCPU, 19 GiB, nested VT-x, 192.168.100.189)
into the lab host with k3s, adapt `docs/lab-host.md` for k3s (kubeadm path kept), log every host
command, run the real lab tests from the laptop, measure capacity, and write the in-cluster
credentials fallback. Branch `wip/step-14` in all three repos.

| Item | Status | Commits |
| --- | --- | --- |
| Read-only survey, then the k3s path of `docs/lab-host.md` and the install (D-171, D-172) | done; every host command in deploy `docs/lab-host-install-log.md` | backend `5517b63`; deploy `47eb38e`, `3cc5f9f` |
| gVisor under SELinux (D-173), KubeVirt's launcher seccomp (D-175) | done | backend `5517b63`, `4954df5`; deploy `8dd4b4b` |
| In-cluster credentials fallback (D-174) | done; tested in a pod on the lab host | backend `8e8d1a9` |
| `make lab-cluster`, `make lab-cluster-verify` | done: 7 PASS (hostfw, kubevirt, mirror, gvisor, netpol, tenants, rbac); `kvm` FAIL by design on VirtualBox (D-176) | deploy `8dd4b4b`, `3cc5f9f` |
| `make test-labs` (k8s, linux, vcluster) | done: k8s 4/4, linux 1/1 (podman), vcluster 3/3 | backend `5517b63`, `9bacd47` |
| `make test-labs-kubevirt`, VM boot time | **not possible on this host**: a lab VM's boot stopped the whole VirtualBox VM, BIOS and UEFI (D-176) | backend `4954df5` |
| The k8s shell's home and files (D-177), learners' NetworkPolicies behind a Calico tier (D-178), probe time (D-180) | done; found by the real runs | backend `dc759ad`, `403046c`, `8265f9d`; deploy `3cc5f9f` |
| Real-stack lab tests (`make up LAB_KUBECONFIG=…`) | done: lab-02 and lab-03 each solved two ways and once wrongly, with the lab's own message; an expired session ended and its environment left the cluster (58 s); lab-01 skipped, linux simulated here (D-176). Run 9, with the stack's shells on the track image (D-184), passed the same | frontend `d81c1de` |
| Capacity, "8 vCPU / 19 GiB nested-virt test VM" (D-179) | done: 6 k8s sessions at once, warm pools 2 in all; linux not measurable (D-176) | backend `9bacd47` |

Versions on the host: Rocky Linux 10.3 (kernel 6.12.0-264.28.1.el10_3), k3s v1.37.4+k3s1
(containerd 2.3.8-k3s1, runc 1.6.0, local-path v0.0.38), container-selinux 2.250.0, k3s-selinux
1.7-5.el10, gVisor release-20261214.0, Calico v3.33.1 (operator v1.44.1), KubeVirt v1.10.0. SELinux
enforcing, firewalld on until Calico's host endpoints take over at boot, IPv6 off.

- **Linux labs on this host:** none. VirtualBox 7.2.22's nested VT-x could not run a KubeVirt VM: two
  Guru Meditations with BIOS, a guest panic with UEFI and the default CPU, and an oops in the host's
  KVM with UEFI and Nehalem (kdump kept the log). The stack runs linux labs with
  `KUBESEC_LABS_LINUX_DRIVER=fake` there; `make lab-cluster-verify` reports `kvm` FAIL on purpose.
- **Capacity:** Ready 37.6 s alone, 37.7–39.7 s for 6 at once, one to four of 8–10 at 69.7–73.5 s;
  about 0.44 GiB per idle session. Production is measured again (D-179).
- **Found by the real-stack runs, fixed:** the checker's probe pods did not fit in a session's
  quota and time (D-180); the web app's expiry warning toast covered a passed lab's
  "Labni toʻxtatish" (a passed session ends 10 minutes after the pass); the test's skipped lab-01
  left its simulated session live, which blocked the next test (one live session per learner).
- **The owner:** remove `/etc/sudoers.d/90-kubesec-setup` on the lab host.

## Step 14 part 2: the lab catalogue

Brief: 10 tracks × 10 labs, Uzbek, all offline; per track 3 easy, 4 medium, 3 hard. A lab is
`ready` only when its end-to-end test passed on the lab host: two different solutions pass and one
wrong solution fails with the lab's own message, each in a fresh session (D-181). Everything else
is `draft` with its reason. Nothing is published in production; the dev stack's autopublish flag
only.

| Track | Labs | Ready | Draft | Why not ready |
| --- | --- | --- | --- | --- |
| 1 Linux basics | 0 | – | – | not started: linux labs run in lab VMs (KubeVirt), and this VirtualBox lab host cannot run them (D-176) |
| 2 Bash scripting | 10 (3, 4, 3), written in part 3 as `k8s` labs (D-186, D-187) | 10 | 0 | – (e2e of record in step 16) |
| 3 Git | 10 (3, 4, 3), written in part 3 as `k8s` labs (D-190) | 10 | 0 | – (e2e of record in step 16) |
| 4 Docker/Podman | 0 | – | – | not started, as track 1 |
| 5 Networking | 0 | – | – | not started, as track 1 |
| 6 Kubernetes basics | 10 (3 easy, 4 medium, 3 hard) | 10 | 0 | – |
| 7 Kubernetes security | 10 (3, 4, 3) | 10 | 0 | – |
| 8 Ansible | 0 | – | – | not started, as track 1 |
| 9 OpenTofu | 10 (3, 4, 3) | 10 | 0 | – |
| 10 Observability | 1 (`logs-find-crash`, from step 13) | 0 | 1 | linux (D-176) |

- **Images.** One base image for tracks 6, 7 and 9, built by kubesec-deploy `make lab-images`,
  scanned with Trivy and pushed to the lab host's images registry:
  `10.96.100.101:5000/kubesec/lab-k8s@sha256:1cf69ee9…` (tag `2026.12.21.2`, Trivy CRITICAL 0,
  HIGH 16, MEDIUM 11, all HIGH in the upstream kubectl and tofu binaries). It holds kubectl 1.36.8,
  OpenTofu 1.13.12 with an offline provider mirror (kubernetes 3.6.0, random 3.9.1, local 2.9.1,
  null 3.3.2), bash, jq, yq, vim, nano and dig. Workload images, pinned by digest and scanned, not
  rebuilt: `busybox:1.38` (no OS packages for Trivy to read) and `nginx:1.30-alpine` (CRITICAL 0,
  HIGH 9, busybox CVEs fixed in Alpine and not yet in nginx's image).
- **Decisions.**
  - D-181: the catalogue block, and `ready` only by the end-to-end test.
  - D-182: RBAC graded by the API server's authorizer.
  - D-183: OpenTofu graded by field managers.
  - D-184: the learner's kubeconfig, so `kubectl --as` works.
  - D-185: every namespace in a session is Pod Security baseline.
- **Runs on the lab host.** Each run used 3 sessions at once.
  - Runs 1 to 3 found three lab bugs, now fixed:
    - a Recreate rollout's history race in k8s-rollout-undo;
    - a Namespace that keeps no field manager;
    - Services whose managers vcluster rewrites.
  - Run 4 (90 runs) passed 28 labs. It found two platform gaps, both fixed:
    - `kubectl --as` in the shell (D-184);
    - Pod Security labels in sessions (D-185, sec-pss-restricted rewritten).
  - Run 5, the run of record, on the final image and content: 30 labs × 3 runs = 90 runs, all
    as intended. It took 1992 s in all; a run takes 65 s on average (42 to 170 s).
  - Run 6, a stability run on the committed content: again 90 of 90 runs, in 1761 s. Every lab
    has passed six runs in a row.
- **Versions.** Every lab changed since its last commit has a new version: a changed template is a
  new version (D-181).
- **Commits.** backend `616cb09` (the catalogue block, the access probe, tracks 6 and 7 as
  drafts), `69cdc2b` (checker and test: field managers, Secrets, the learner's kubeconfig, D-183
  to D-185), `b6e9298` (track 9 and the 30 labs `ready`), (this file), and the report
  `docs/REPORT-step14.md`; deploy `4d25fa2` (the images registry and the k8s track image),
  `62bf41a` (the learner's kubeconfig, workload images, install log).
- **Not done:** the seven linux tracks, 70 labs. Of these only logs-find-crash (track 10) exists,
  as a draft. They need a lab host that runs KubeVirt VMs (bare metal, or a cloud VM with nested
  virtualization), plus a package mirror for offline installs.

## Step 14 part 3: the owner's answers (2026-12-21)

The answers to report section 5, same rules (no push).

| Answer | What was done | Commits |
| --- | --- | --- |
| 1. Linux tracks later, on the bare-metal Ryzen server | no VM-dependent labs written; the seven linux tracks wait | – |
| 2. Environment per lab (amends D-181); tracks 2 and 3 as k8s-shell labs, 10 each | D-186 (kind per lab), D-187 (sandbox pods: `script_test` in k8s, new `probe_script`, `{shell_image}`), D-190 (a Git lab's own `git daemon`); 10 Bash and 10 Git labs with specs; the track image gets git and GNU tools | backend `2906530`, `1b982fb`; deploy `2fe8a1d` |
| 3. Keep vcluster's baseline; say so in sec-pss-restricted | sec-pss-restricted v3 tells the learner the pod spec is checked against the restricted rules, not the namespace label | backend `2906530` |
| 4. Own workload images before production | in the backlog below | – |
| 5. Weekly CI job: rebuild, Trivy, new fixes for kubectl, tofu, nginx | D-189: `.github/workflows/lab-images.yml` and `make lab-images-check` | deploy `9a263bc` |
| 6. Dev autopublish only `ready` labs | D-188; the stack's labs test publishes logs-find-crash as an admin first | backend `2906530`; deploy `ab3fafe`; frontend `269170e` |

- **Tracks 2 and 3.** 20 labs, each with its spec (two solutions, one wrong), all `draft` with
  "e2e test not yet run on the lab host". A local pre-check passes all 20: it runs the specs in
  containers of the track image, with setup, git server and checks as grade.rs grades them. Both
  solutions reach 100/100 and each wrong one stays below pass on its named check (60 runs). On the
  lab host only smoke runs happened: bash-hello-args 100/100 through sandbox pods (5 to 7 s a
  case), and git-first-commit's wrong run failed with the lab's own message.
- **Why no e2e of record yet.** Two things measured on 2026-12-21:
  1. The lab VM runs on this laptop (VBoxHeadless, 8 of 22 threads). While the laptop was saturated
     (the owner's `make images` plus my builds, load 31 to 34), one session drove the guest to load
     30 to 40 with 33 % `hi`. Operators crash-looped and kubectl timed out at 10 s, so a session took
     about 350 s instead of about 60 s.
  2. From 09:46 the owner's kubesec-deploy stack ran with the real driver against the lab host.
     Its reaper (every 60 s) destroys every environment its database does not hold, so the
     catalogue test cannot share the host with it, and the stack is not mine to stop.
- **To finish** (stack down, laptop quiet): `CATALOGUE_SESSIONS=3 make test-labs-catalogue
  LAB_KUBECONFIG=…/admin.conf` for all 50 k8s labs on image 2026.12.21.3 (the 30 ready ones
  passed on 2026.12.21.2), then set each status from the report. Step 16 did this for the 20 Bash
  and Git labs, step 17 for the 30 k8s labs: all 50 are `ready` on 2026.12.21.3.

## Step 15: the learners' lab catalogue (2026-12-21)

Brief: `/play` gets the tab "Topshiriqli lablar" (stats, active session, filters, one section per
track, "Tez orada"). The "Labs" design board the brief names was not found (D-191), so the page
follows the brief in the v2.3 design system.

- **Backend** (D-191, D-192):
  - `GET /api/v1/labs/catalogue`: stats, the active session, tracks with labs, upcoming tracks;
  - catalogue labs start without a lesson (purpose `catalogue`, migration 0005);
  - the first pass earns KUBE by difficulty (20/30/50), once per learner and lab
    (`labs.awards`, event `lab.passed`, consumed by gamification; the worker relays `labs`);
  - the admin template figures count catalogue sessions too, in the overview and in the template
    list (`b5e7e30`).
- **Tests:** labs `learner_catalogue` (3), catalogue unit tests (2), gamification (1), lab-checker
  runs (1), admin template figures (1). Workspace: 531 passed, 0 failed, 24 ignored, 81 suites;
  fmt, clippy, boundaries, deny and audit pass.
- **Frontend** (kubesec-frontend `a807904`, `ffe9146`; UI decisions D-15.1 to D-15.5 in its
  `docs/decisions.md`):
  - `/play` has three tabs: "Topshiriqli lablar" (the catalogue), "Erkin muhitlar" (the
    playgrounds, now `/play/free`) and "CTF arena";
  - stats row, active-session banner, search, difficulty, status and track filters kept in the
    address, one section per track (first 4 cards, "Hammasi (N)"), "Tez orada";
  - turbo lint, typecheck and test 23/23; prettier; fixture browser suite 474 passed, 0 flaky,
    0 failed (new `catalogue.spec.ts`: filters, start and pass, the daily limit, a11y and overflow
    at 1440/390, motion).
- **Real stack** (project `ks15` on 8100/8101, the fake lab driver, every image rebuilt from these
  trees; the owner's stack untouched): the new `e2e/stack/labs-catalogue.spec.ts` passed as the
  seeded learner; the whole stack suite 15 passed, 4 skipped (`labs-real`, real driver only).
- **Found there and fixed** (`b5e7e30`): `GET /api/v1/admin/labs` answered 500 once a counted
  session had ended (the pass rate was a Postgres `numeric`, decoded as f64; there since step 13).
  After the fix, the same stack suite (15 passed) logged no core-api error, where the first run
  logged four.
- **Open** (step 16 did the board, `/me/stats` and the 20 labs' e2e; the sudoers file stays):
  - the "Labs" design board: once it is shared, compare the page with it;
  - `/me/stats` `labs` still counts lab lessons only (D-192);
  - from step 14: the real-host e2e of the 20 Bash and Git labs, and removing
    `/etc/sudoers.d/90-kubesec-setup`.

## Step 16: design v2.4, catalogue passes in /me/stats, the Bash and Git labs (2026-12-21)

Brief: compare /play with the v2.4 Labs board and fix the differences (real data and D-192's points
stay); check the dashboard heatmap against the v2.4 Dashboard board; count catalogue passes in
`/me/stats`; run the catalogue e2e for the 20 Bash and Git labs with the owner's stack down and mark
ready only labs whose three runs pass.

- **Labs** (`4a165b7`): the e2e ran on the lab host with image 2026.12.21.3. Each of the 20 labs
  had three runs (two solutions, one wrong), and all 60 ended as expected. All 20 labs are `ready`
  at version 2. The run took 1333.6 s, 49 to 118 s a run. The lab host's load peaked at 13.2, with
  a mean of 5.4, and no session namespace was left.
- **Backend** (`4a165b7`, D-193):
  - `/me/stats` `labs` adds the catalogue labs passed, each lab once (gamification's own ledger);
  - the catalogue sends all KUBE from labs (`stats.points`) and, for each coming track, its labs
    in preparation (`upcoming[].preparing`).

  Workspace: 531 passed, 0 failed, 24 ignored, 81 suites. fmt, clippy, boundaries, deny and audit
  pass.
- **Frontend** (kubesec-frontend `3a24574`; UI decisions D-16.1 to D-16.3):
  - /play follows the Labs board: the hero with four captioned tiles and the tabs, the banner below
    them, blue difficulty pills, track chips, sections with a track-coloured tile and bar, the
    board's cards, and "Tez orada" tiles with their count;
  - the heatmap follows the Dashboard board: "FAOLLIK · 3 OY" with the count of active days,
    months "Okt", "Seriya", the 10 px legend, days after today drawn empty and the 12 px link.
    Weeks stay Monday-first;
  - turbo lint, typecheck and test 23/23; prettier; fixture browser suite 474 passed, 0 flaky,
    0 failed (3 workers).
- **Real stack** (project `ks15` on 8100/8101, the fake lab driver; core-api, web and admin
  rebuilt; the owner's stack down): the stack suite 15 passed, 4 skipped (real driver only);
  core-api seeded 50 labs published and 1 draft; no service logged an ERROR. actionlint (1.7.12,
  pinned) is clean in both repositories.
- **Not in scope:** the v2.4 VisualLesson and HeroMotion boards.
- **Open** (step 17 ran the 30 k8s labs on image 2026.12.21.3):
  - removing `/etc/sudoers.d/90-kubesec-setup` on the lab host (from step 14).

## Step 17: the wordmark's ".uz" in green, the 30 k8s labs on image 2026.12.21.3 (2026-12-21)

Brief: ".uz" in the wordmark takes the v2.4 Logo board's green everywhere (`#10D47A` on dark,
`#078A57` on light; web, admin, the sign-in theme and its e-mails), replacing the 2026-12-18 "blue
everywhere"; the avatar stays blue. Rerun the 30 Kubernetes, Kubernetes security and OpenTofu labs
on image 2026.12.21.3 with the stack down and the laptop idle; keep `ready` only for labs whose
three runs pass.

- **Labs:** all 30 stay `ready` (no lab file changed). Each lab had three runs (two solutions,
  one wrong), and all 90 ended as expected. The run took 1725.5 s, 41 to 126 s a run (mean 56.4 s).
  The lab host's load peaked at 8.7, with a mean of 5.9; no session namespace was left.
- **A first attempt was stopped** after 7 minutes, at 15:42. From 15:37 the owner's own image build
  (19 rustc processes) drove the laptop to load 34 to 38 and the lab host, a VM on it, to 50; its
  API server answered 504 Gateway Timeout. The runs that had passed by then do not count. My three
  session namespaces of that attempt were deleted. The rerun started at 17:09, with no build and no
  stack running (laptop load 1.9, lab host 1.5).
- **Frontend** (kubesec-frontend `9beaf28`, UI decision D-17.1): a token `color.text.greenOnLight`
  (`#078A57`); `Wordmark` and `Logo` take `surface="dark"|"light"` (dark by default). The sign-in
  e-mails keep their dark body (`#07090F`), so their ".uz" is `#10D47A`. Checks: turbo
  lint/typecheck/test 23/23, a vitest for the e-mail markup, the browser tests check the ".uz"
  colour in web and admin; the fixture suite has 474 passing tests.

## Step 18: faster local builds (2026-12-21)

Brief: local builds took about 30 minutes; make them fast. Cache mounts (cargo registry, git and
target, the pnpm store; check that Podman supports each); a fast Cargo profile for local images,
release only in CI and production (mold if it helps); `make up` rebuilds only what changed; CI
pushes images to GHCR (private, by commit SHA) and `make up` pulls them for unchanged commits
(read-only token, documented, never committed); `make dev` (dependencies in containers, core-api
and worker with `cargo run`, web and admin with `pnpm dev`, one `.env`); measure before and after.

- **Measured** (kubesec-deploy against my Podman 6.2.1, Intel Core Ultra 7 165H, 22 threads; base
  images present, build caches empty for the cold run; "before" is main at step 17):

  | | Before | After |
  | --- | --- | --- |
  | Cold `make build`, then `make up` | 80 min 19 s | 17 min 37 s |
  | `make up`, nothing changed | 46 s | 4.2 s |
  | One line changed in `crates/platform`, `make up` | 26 min 37 s | 98 s |
  | One line changed in a web page, `make up` | 135 s | 35 s |
  | `make dev` from a fresh checkout, until the proxy serves | | 3 min 57 s |
  | `make dev` again, nothing changed | | 8.1 s |
  | `make dev` again after a one-line Rust change | | 28 s |
  | A one-line web change under `make dev`, until served | | 0.8 s |

  mold links core-api in 1.0 s, GNU ld in 8.4 to 9.2 s. Details in D-194.
- **Backend** (D-194, D-196): one builder stage for the five binaries with cache mounts for
  Cargo's home and `target/`, the toolchain's components in their own layer, `[profile.fast]`,
  mold; `scripts/smoke-test.sh` covers the five binaries; CI builds, smoke-tests, scans and
  pushes the five images with the full commit SHA tag (GitLab's mirror the same, without push).
- **Frontend** (D-18.1): admin reads `KUBESEC_WEB_URL` at run time; `ARG APP` after the install;
  `.next/cache` cache mounts; build arguments as labels; CI pushes `auth-theme` too and tags the
  full SHA.
- **Deploy** (D-195, D-197): `scripts/images.sh` (fingerprints, reuse, pull from CI), `make
  up`/`images`/`build`/`dev`, `compose.dev.yaml`, the Caddyfile's upstreams as variables,
  `.env.example`, README. `make dev` runs the binaries of one `cargo build`, not `cargo run`
  (which compiled shared crates again per binary, D-197).
- **Checks:** backend cargo fmt, check-boundaries, cargo deny, cargo audit (no Rust source
  changed, `Cargo.lock` unchanged); the five images built and smoke-tested in `fast` and in
  `release` (release: 19 min 50 s for the five, 75 min 36 s before); actionlint clean in both
  repositories; `.gitlab-ci.yml` parses. Frontend turbo lint/typecheck/test 23/23 (a new unit test
  for admin's `webUrl`), prettier. Deploy `make test` (sync-env 4 cases, images 7), `compose
  config` for `make up` and `make dev`. The stack's browser suite (kubesec-frontend `pnpm stack`):
  15 passed, 4 skipped (the real-driver lab tests) against `make up` and against
  `make dev LABS=1`; without LABS=1 the two lab tests fail, as expected (no terminal-gateway).
- **Open:**
  - No image was pulled from GHCR: nothing is pushed (no remote), and this run sent no request to
    ghcr.io. The pull is covered by `scripts/test-images.sh` only.
  - CI's image job compiles from scratch each run (GitHub's cache does not keep cache mounts;
    `buildkit-cache-dance` not adopted). The owner's answer: later, so it is in the backlog below.
  - The `maven-repo` cache mount of the theme build stays empty after a build, so its Maven
    downloads are not cached; older than this step, not looked into.
- **The owner's answers** (2026-12-21, frontend `00ce28c`, `10b5067`):
  - The sign-in e-mails are white, and their wordmark takes `#078A57` (D-18.2). All six e-mails
    were checked in Mailpit, sent by Keycloak with the new theme. That check also found and fixed
    an older fault: the general action e-mail showed "markupOutput(…)" instead of the action's
    name.
  - `next dev` no longer writes `AGENTS.md` (D-18.3). This needs `agentRules: false` and
    `experimental.agentUpgrade: false`; with the first alone the file still appeared.
  - The CI build cache waits (backlog).
- **Frontend CI run #19** (`eb45a76`, 2026-12-22, frontend `4447598`, `e9ad669`): the three
  Scan jobs failed, for two reasons.
  - **The upload.** As in this repository on 2026-12-15, the job uploaded to code scanning before
    its CRITICAL gate, so the gate never ran. The scan job now works like `abf0a10`: the gate
    first, the SARIF artifact always, and the upload only when `CODE_SCANNING_ENABLED` is
    `true` (frontend D-18.5). This is inferred: the run's logs could not be read from here.
  - **One CRITICAL in all three images.** It is `cross-spawn` 7.0.6 (CVE-2026-137199) in the
    npm 10.9.9 that `node:22.24.0-alpine` bundles. No newer Node 22 image exists. The owner
    chose to stay on Node 22: the final images now come without npm, corepack and yarn, and the
    base is pinned by digest (frontend D-18.4). Trivy 0.70.0 now reports 0 CRITICAL and 3 HIGH
    (busybox), and the smoke tests pass.

## Step 19: three languages, phase 1 (2026-12-22)

Brief (`~/code/Kubesec/STEP16.md`, recorded as step 19): Uzbek (Latin, default), Russian, English
for everything the platform says by itself — UI, sign-in pages, e-mails, problem texts, dates and
numbers, SEO; Russian and English are machine drafts listed in review files for a proofreader; a
glossary; the build fails on a missing key or a placeholder mismatch; the language in web's
address; profile `locale`; per-locale content model for phase 2 (no content translated); the
realm and theme in three languages; tests in all three languages.

- **Phase 0 (lead)**: `@kubesec/i18n` and the glossary (frontend `2f79519`, D-19.1, D-19.2);
  `platform::i18n` and [the contract](docs/step19-contract.md) (backend `b557cb4`, `c8f63b3`,
  D-198).
- **Workers** (worktrees under `.work/wt/19-*`, removed after the merge): W1 web routing and
  browser tests (D-19.10–D-19.15), W6 web texts and formats (D-19.40–D-19.45), W5 admin
  (D-19.20–D-19.25), W2-ru and W2-en catalogues, W3a backend texts and locale (D-200–D-206),
  W3b content model (D-210–D-214), W4 sign-in theme, e-mails and realm (D-19.30–D-19.32, D-215).
- **Decisions.** The library is next-intl (already in use). Web keeps the language in the address
  (`/uz`, `/ru`, `/en`, always prefixed). `/` goes by the profile, then the cookie, then
  `Accept-Language`, then `uz`. Admin uses the profile, then a cookie, without prefixes (D-19.1).
- **Keys per language** (each complete in all three): web 1297, admin 707, sign-in pages 579,
  sign-in e-mails 93; the backend's texts: 324 in 13 modules.
- **Review files for the proofreader.** Frontend: `docs/i18n-review-ru.md` (2596 texts) and
  `docs/i18n-review-en.md` (2472). Backend: `docs/i18n-review-ru.md` and
  `docs/i18n-review-en.md` (324 each, `make i18n-review`).
- **Integration (lead):**
  - Russian and English lists stay lists when merged over Uzbek (they had broken the ru/en pages).
  - Uzbek dates, numbers and relative times come from fixed rules. Playwright's Chromium claims
    Uzbek but has no Uzbek data; server and browser disagreed and hydration failed (frontend
    D-19.3).
  - Server actions revalidate every language.
  - `kc_locale` on the forgot-password link.
  - The admin can choose a new user's language.
  - The fixture API follows the step 19 API: content language, and notifications in the request's
    language.
  - Two Russian pages changed at 390 px (frontend D-19.4).
  - On the real stack: the Russian sign-in tabs are nouns again; the admin's "Tarjimalar"
    progress bars name the language in the page's language; a new account has one language in
    the profile and at Keycloak (D-199).
- **Checks.**
  - Backend: fmt, clippy `-D warnings`, the boundary check, 583 tests (0 failed, 26 ignored),
    `cargo deny` and `cargo audit` (no dependency changes in this step).
  - Frontend: lint, typecheck and unit tests (26 of 26 tasks), Prettier, `i18n:check`.
  - Fixture browser suite: 888 of 888. In the full run 887 passed; the admin create-user test was
    fixed and passed on its own; `admin.spec.ts` passed again in full, 37 of 37, after the last
    admin change.
  - The real stack on 8100/8101 (project `ks19`, fake lab driver):
    - the realm already had `uz`, `ru` and `en`; runbook section 9's `kcadm.sh update` ran as
      written and changed nothing;
    - stack suite 26 passed, 4 skipped (the real-lab specs);
    - the new `stack/languages.spec.ts` covers learners in ru and en (18 pages, a 404, `/` by
      the profile, the confirmation and welcome e-mails in the language) and the admin in ru and
      en (13 pages), plus the reset page via `kc_locale` and the sign-in page at 390 px;
    - no `ERROR` in any service's log.
- **Images**: the eight `localhost/kubesec/*:dev` images rebuilt from these commits (core-api 11
  min cold, 3 min after D-199); the stack was stopped and its volumes and env copy removed.
- **Open, for the owner**:
  - Proofread the review files. Translator choices to check: «Договорная» for "Kelishuv
    asosida", covers «Янтарный»/«Ржавый», Kabinet → "Dashboard", EFIRDA → "ON AIR".
  - Texts that stay as they were:
    - classroom gradebook CSV headers are English;
    - some quiz texts show raw ids;
    - a payment provider's `{reason}` stays in English;
    - the lab admin's test-run and stop texts are Uzbek;
    - playgrounds sort by their Uzbek title;
    - design boards (`/ui`, `/dev`) are Uzbek only (D-19.45).
  - Limits:
    - message argument types are not checked;
    - Keycloak has one subject for the invitation and the "execute actions" e-mails;
    - a language chosen later on the sign-in page does not change an existing profile (only a
      new one, D-199);
    - a11y and overflow run three times longer in CI.
  - Disk: `kubesec-backend/target/` is 37 GB (`cargo clean` frees it); my Podman storage
    6.5 GB, its build cache 7.2 GB; the worktrees (73 GB) are gone.

## Step 19 follow-ups (19b, 2026-12-22)

The owner's answers to the step 19 report (same rules, no push). Branches `wip/step-19b` in
backend and frontend, fast-forwarded into `main`.

| Item | Result | Commits |
| --- | --- | --- |
| 1. EFIRDA in English | the live badge says "LIVE" (web and admin); ru keeps «В ЭФИРЕ»; «Договорная» and "Dashboard" stay | frontend `99cdeb6` |
| 2a. Gradebook CSV, quiz ids, lab admin | the CSV's headers and cells in the teacher's profile language (`classroom.csv-*`, cells as words); quiz refusals name a question by its number, not its id; the lab admin's test run and stop answer in the request's language (D-216) | backend `820ff82` |
| 2b. Playgrounds A–Z | sorted with `Intl.Collator` for the page's language; the search lowercases by it too | frontend `d52f112` |
| 2c. Refund refusals | `RefundRefusal` keys instead of the provider's words (`insufficient-funds`, `too-late`, `not-refundable`, `other`), stored, returned and shown in the reader's language; only the sandbox gateway exists, which never refuses (D-217) | backend `f641ece`; frontend `07f20c0` |
| 3. Design boards | `/ui` and `/dev/states` stay Uzbek only: README and D-19.45 say so; no code | frontend `027f612` |
| 4. Sign-in page language for an existing account | a one-time card in the picked language ("Use English from now on?"); yes saves it to the profile and moves the page, no keeps the profile's and gives it back to Keycloak, so the next sign-in does not ask (frontend D-19.50, backend D-218) | backend `318db7a`; frontend `1cce141` |

This answers step 19's "Texts that stay as they were" (all but the design boards, which stay
Uzbek by the owner's choice) and its limit "a language chosen later on the sign-in page does not
change an existing profile": it still does not, but the web app now asks.

- **Checks**: backend fmt, clippy `-D warnings`, boundaries, 584 tests passed (26 ignored),
  OpenAPI and review files current; frontend lint, typecheck and unit tests (26 of 26 tasks),
  prettier, i18n:check (web 1305, admin 711 keys ×3); fixture browser suite 890 of 890; real stack
  (project ks19, the seven changed images rebuilt) 28 passed, 4 skipped, among them the two new
  sign-in page language tests against Keycloak; no `ERROR` in any service's log.
- **Cleanup**: the stack is down with its volumes and env copy removed; the test containers and
  the Podman service are stopped.

## YouTube redirect URI (19c, 2026-12-22)

The owner's request: Google rejects `http://kubesec.localhost:8000` as a redirect URI
(`.localhost` is not a public suffix; plain http only for `localhost`). Same rules, no push. The
owner chose "admins only, back to the admin app". Branches `wip/youtube-redirect` in all three
repos, fast-forwarded into `main`.

**Register at Google (local stack):** `http://localhost:8000/api/v1/youtube/oauth/callback`
(`make youtube-redirect-uri` in kubesec-deploy prints it; core-api logs it at start).

| Item | Result | Commits |
| --- | --- | --- |
| 1. Configurable redirect URI | `KUBESEC_YOUTUBE_REDIRECT_URI` (backend and deploy `.env.example`; default `http://localhost:8000/api/v1/youtube/oauth/callback`), checked at start: https, or http only on localhost/127.0.0.1/[::1]; no user info, query or fragment; the callback's path | backend `7a75430`; deploy `115c70f` |
| 2. Caddy | `localhost:<port>` (and 127.0.0.1) serves only `/api/v1/youtube/oauth/callback` to core-api; every other path is a 302 to `kubesec.localhost:<port>` with the same path and query; `make check` covers both | deploy `115c70f` |
| 3. Sessionless callback | `GET /api/v1/youtube/oauth/callback` replaces the admin page and the bearer `POST` (D-79). State `{admin, verifier, nonce, expires}` sealed with the platform sealer (AES-256-GCM, its own context); nonce in Redis, taken with `GETDEL`; 10 minutes; PKCE S256; the administrator must still be active and is audited as before. 303 to `<KUBESEC_ADMIN_URL>/live?youtube=connected|denied|expired|refused&reason=…|unavailable|failed`; the admin's live page explains each in uz/ru/en, once (D-219, frontend D-19.51) | backend `7a75430`; frontend `61185aa` |
| 4. URI and tests | the address above; backend tests for a changed, foreign, over-long, resealed (late, unknown nonce, other admin) and replayed state, denial, refusals, a blocked admin, the redirect address rules and the PKCE pair; a stack test through the proxy (Google stubbed in the browser) | backend `7a75430`; frontend `a64c865` |
| 22. Ready for production: security, deploying, backups, monitoring, the beta switch, feedback | **done**, on `main` since 2026-12-28; the server still runs the older files | backend `e1c24dd`…`532e610` (D-261…D-297); frontend …`954cb3a`… (D-19.86…D-19.99); deploy `8e53c40`…`58ee5a2` |

- **Checks**: backend fmt, clippy, boundaries, 589 tests passed (26 ignored), OpenAPI and review
  files current; frontend lint, typecheck and unit tests (26 of 26 tasks), prettier, i18n:check
  (admin 715 keys ×3); fixture browser suite 889 passed, 1 flaky (a web classroom test, passed on
  retry; it does not touch the admin app); real stack (project ks19, core-api and admin rebuilt):
  with YouTube switched on by a scratch override (fake client id, no Google call) 28 passed,
  4 skipped, 2 failed: the two fake-provider live tests, which need `KUBESEC_LIVE_FAKE=true`.
  Back on the fake provider those two pass and the YouTube state test skips itself. No `ERROR` in
  any service's log.
- **Open, needs real credentials** (providers-notes "Live calls to verify"): a real consent with
  PKCE. Google's web-server page does not mention PKCE; the installed-app page documents it on the
  same endpoints. If Google refuses it, the admin sees "refused, code" and core-api logs
  `invalid_grant`.
- **Production**: the redirect URI is `https://<domain>/api/v1/youtube/oauth/callback`, and that
  path must reach core-api; `https://api.<domain>/…` works with no proxy change.
- **Cleanup**: the stack is down with its volumes; the env copy, the scratch override and the test
  containers are removed; the Podman service is stopped.

## Lab host address (19d, 2026-12-22)

The owner: "labs don't work". Measured: the laptop had moved to another Wi-Fi (10.22.0.190), the
bridged VM got 10.22.0.50, and k3s, the host firewall and every kubeconfig still named
192.168.100.189 and the laptop's old 192.168.100.146; the firewall dropped the laptop (`No route
to host` on 6443, ping answering). The owner's stack also ran the fake lab driver, because
`make up` had no `LAB_KUBECONFIG`. NAT with a port forward was ruled out: rootless Podman
containers cannot reach the laptop's loopback (`Connection refused`, measured).

- **VirtualBox**: host-only `vboxnet0` 192.168.56.1/24; the VM's first adapter on it (the
  settings file kept it), the NAT adapter for downloads.
- **On the VM** (console via `VBoxManage controlvm kuber keyboardputstring`, script sent as base64
  because the console's layout has dead keys; the owner typed the sudo password): enp0s3 manual
  192.168.56.10/24, no gateway, never-default; k3s `node-ip` and `tls-san`; firewalld's boot-window
  rules for 6443 and SSH from 192.168.56.1/32; `systemctl restart k3s` (the certificate then named
  192.168.56.10); Calico `nodeAddressAutodetectionV4: {kubernetes: NodeInternalIP}`; the host
  firewall re-applied with 192.168.56.1/32 as admin and platform network (D-169, D-220).
  Re-applying it before the restart failed: Calico's webhooks had no endpoints while the
  `kubernetes` Service still named the old address.
- **On the laptop**: the four kubeconfigs and `lab.env` name 192.168.56.10 (`lab.env`'s linux
  driver is `fake`); kubesec-deploy `.env` has `LAB_KUBECONFIG=../.work/lab-host/admin.conf` and
  `KUBESEC_LABS_LINUX_DRIVER=fake`, and its Makefile reads `LAB_KUBECONFIG` from `.env` (command
  line and environment win); kubesec-backend `.env` got the 30 keys `.env.example` had and it
  lacked (example values, which are the code's defaults; no value changed). Backups in
  `.work/env-backups/` (mode 600).
- **Checks**: `make lab-cluster-verify` (no argument, from `.env`): hostfw, kubevirt, mirror,
  gvisor, netpol, tenants, rbac PASS; kvm FAIL by design on VirtualBox (D-176). The owner's stack
  (real driver) started a `git-tag-release` session in 48 s; three sessions started during the
  restart failed with `LAB-PROVISION` (webhook) and the reaper removed them. deploy `make test`:
  sync-env 4, images 7 cases pass.

## Production (2026-12-22 to 2026-12-23)

kubesec-deploy `production/` ([docs/deploy-production.md](../kubesec-deploy/docs/deploy-production.md));
step 22 replaced Watchtower and the way to deploy.

- **The server** (Hetzner, Ubuntu 24.04; D-221): HAProxy on 80/443, the rest in compose, Watchtower;
  the web app at kubesec.uz, every other service at a random 20-character label (only in the
  server's `.env`); one wildcard certificate by DNS-01 (Cloudflare token typed by the owner on the
  server), renewal dry run passed. All services healthy.
- **The lab host** (D-222): the owner's VMware VM behind NAT, reverse SSH tunnels to the server,
  kubeadm 1.37.4 with gVisor, Calico, KubeVirt. `make lab-cluster-verify`: all PASS but kvm (no
  nested virtualization, so Linux labs stay fake). `lab-connect.sh` put the real driver on the
  server; the services started with `driver: real`, the reaper reached the cluster, and
  `kubesec-lab-tokens.service` renewed all four tokens under systemd with no auth errors after.
- **E-mail** (D-223): live through Gmail's port 587 as kubesecuz@gmail.com since 2026-12-22
  (the owner ran `scripts/smtp.sh`; its read-back used `--fields smtpServer`, which prints `{}`,
  fixed to `smtpServer(*)` in deploy `2392a63`; a test message went out).
- **Keycloak at auth.kubesec.uz** (D-224, deploy `06df443`), the owner's choice; issuer, sign-in
  from web and admin, and the old label's 404 measured.
- **CI** (the owner's logs, 2026-12-23): no image newer than web/admin e9ad669 and core-api c9be1d0
  was published because the test jobs failed. Backend: a race in the chat test
  `messages_and_viewer_counts_cross_instances` (3 in 153 local runs; fixed in `9f821d2`, 0 in 150);
  every integration test passes locally (350 passed, 21 ignored). Frontend: the generated-types test
  ran past vitest's 5 s on the runner (fixed in frontend `a308611`; 26 of 26 turbo tasks pass). Seen,
  not fixed: `signed_out_sockets_only_read_and_lost_access_closes` passes but sometimes takes 60 s.
- **First administrator** (2026-12-23): the owner's address had signed up on the site already
  (unconfirmed), so the bootstrap would leave it; `kubesec-admin` was given in Keycloak behind
  `VERIFY_EMAIL`, with sessions ended and the verification e-mail sent (deploy `22b181c`).
- **YouTube**: the production OAuth client is in the server's `.env` (deploy `7ca50d1`,
  `scripts/youtube.sh`); connecting needs a core-api image with D-219.
- **Tests leave Actions** (D-225, frontend D-19.53; the owner: the organisation's Actions minutes
  ran out): `ci.yml` in both repositories only builds, smoke-tests, Trivy-checks (fail on
  CRITICAL) and pushes the images, on pushes to main and v* tags; the test jobs moved unchanged to
  `tests.yml`, run by hand. Before a push: `make check` here, `scripts/check.sh [--e2e]` in the
  frontend.
- **Waiting for the owner**: opening the verification e-mail, then signing in to admin (one-time
  code setup); pushing both repositories once Actions minutes are back, so core-api (still
  c9be1d0) gets D-219; a real lab session from the site; nested virtualization on the VM.

## Step 20: pricing notice, editable pages, CTF (2026-12-23)

Contract: [docs/step20-contract.md](docs/step20-contract.md). Lead and workers in worktrees.

- **Pricing** (frontend only, D-19.54): the page says "coming soon" while billing is off.
- **Editable pages** (D-227…D-229; frontend D-19.55…D-19.57): `catalog.pages` and
  `catalog.page_revisions` (draft, published, superseded, per language), typed blocks with no
  HTML, image uploads through the new `platform::objects` (`media/` in the certificates'
  bucket, 2 MiB, PNG/JPEG/WebP), a 60-second Redis cache of the public answer. `about` is
  seeded from the web app's messages; the admin app edits it block by block.
- **CTF** (D-230…D-237; frontend D-19.58…D-19.63): the new crate `ctf`. Challenges (static or
  instance), flags as keyed hashes under `KUBESEC_CTF_FLAG_KEY` (regex flags sealed), events
  with derived states, teams, hints, dynamic scoring, a scoreboard with freeze, rate limits and
  incidents, attachments (`ctf/`, 20 MiB), YAML import and export, instances as lab sessions
  with the purpose `ctf` (labs migration 0007), `ctf.solved` → KUBE and `first-flag`.
  D-238 and D-239 were reserved and not used.
- **Deploy**: `KUBESEC_CTF_FLAG_KEY` in both compose files, generated by `scripts/sync-env.sh`.
- **Only the lab cluster shows** (D-231): the flag inside an instance's pod, two players'
  instances not reaching each other. Attachments were not run against a real S3 server (D-237).
- Docs written in step 21: [docs/ctf.md](docs/ctf.md), [docs/content-model.md](docs/content-model.md).

## Step 21: content model, visual lessons, teacher pages (2026-12-23 to 2026-12-26)

Plan and contract: [docs/step21-plan.md](docs/step21-plan.md),
[docs/step21-contract.md](docs/step21-contract.md). Workers in worktrees under
`.work/step21/`. Everything written in this step is saved as a draft; nothing new is published.

Merged on backend `main`:

- **Content model** (W1a, D-240…D-249): one block module for pages, lessons and docs;
  `catalog.content_revisions` with the states draft, submitted, published, superseded; lesson
  metadata (level, sources, related labs, last checked, tool versions); the docs tree with
  per-language paths, history and full-text search; course teachers and the `/teach/content`
  routes with review; the reading position and time left; Markdown with front matter;
  `core-api content import <dir> [--dry-run]`. Migration `catalog/0004_content.sql` copies
  today's lessons and docs into revisions and keeps their state.
- **Visual lessons, backend** (W3a, D-250…D-254): one JSON document per revision for all
  languages (`api/visual-lesson.schema.json`), the lesson kind `visual`, admin, teacher and
  reader routes, public reading only where a public text shows the lesson.
- **Teacher pages, backend** (W4a, D-255…D-259): `GET /teach/home` (classes, lessons today,
  stuck students, drafts, overdue work), lab and quiz assignments, class and student progress,
  announcement edits with their own audit table, the public teacher page with an
  administrator's take-down.
- **Lesson drafts** (W5): 35 lessons for the five lab tracks in uz, ru and en
  (`content/lessons/`, 105 files), five course files, four visual
  lessons (`content/visual/`), and the writers' check logs with every
  `[TEKSHIRISH]` (`content/checks/`).
- **Repository docs** (W6): README, `docs/architecture.md`, `content-model.md`, `ctf.md`,
  `live.md`, `i18n.md`, `security.md`, `backup-restore.md`, the runbook's known failures.

Frontend:

- **Reading pages** of lessons and docs (W2, D-19.69…D-19.73): the 760 px layout, the table of
  contents, the docs tree, search and edit history.
- **Editor and admin content screens** (W1b, D-19.64…D-19.68): `packages/content-editor`,
  language tabs, status and history, the review queue, the docs tree, import and export.
- **Visual lessons** (W3b, D-19.74…D-19.78, D-19.84): `packages/visual-lesson` draws and plays a
  lesson; `packages/visual-editor` is the one editor that staff and teachers share.
- **Teacher pages** (W4b, D-19.79…D-19.83, D-19.85): `/teach` with the teacher's lesson texts and
  visual lessons, the class page's progress, the public page `/teachers/<slug>`.

Verified on 2026-12-26 (backend `61c2b21`, frontend `0d8b8ac`): `make check` 697 passed, 27
ignored, plus the MinIO, Keycloak and Mailpit tests (6); the frontend's fixture suite 1459
passed; on the real stack `step21.spec.ts` 15 of 15 three times in a row and the whole stack
suite 63 passed, 5 skipped (four need a real lab driver, one was then run on its own with the
fake live provider off). The real stack found three bugs that the other suites had missed, all
fixed: a draft saved without a base replaced someone else's (D-260), and the visual editor sent
`null` for empty fields, which the API refuses (two places).

Not done in this step, by the contract's own notes: the content migration on a copy of the
production database (D-240); the search limit behind the production proxy (D-246); a lab session
through the real orchestrator for lab assignments (D-256). Found while writing the docs and not
changed: the Makefile's `MODULES` lacks `labs` and `ctf`, so `make migrate` skips them
(README, "Run locally").

## Step 22: ready for production (2026-12-27 to 2026-12-28)

Contract: [docs/step22-contract.md](docs/step22-contract.md). Eight workers in worktrees; all merged,
nothing pushed. The production server was not touched. Decisions: D-261 to D-266, D-270 to D-297;
frontend D-19.86 to D-19.99. kubesec-deploy's `wip/production` is part of its `main` now.

- **Security.** Each service has a PostgreSQL role of its own (`postgres/roles.sh`, the job
  `db-roles`); `KUBESEC_ENV=production` refuses a missing flag key and the fake live provider; the
  flag key can be rotated (`scripts/ctf-key.sh`); a YouTube recording becomes private after the
  lesson unless the lesson or the platform's setting says unlisted; a strict Content-Security-Policy
  with nonces; limits per address in HAProxy and per account in Keycloak and core-api, with higher
  numbers for partner networks (`haproxy/partners.lst`, on the server only).
- **Deploying** (kubesec-deploy `docs/deploy-production.md`): a pair of pinned tags,
  `production/scripts/deploy.sh`, `release.sh rollback`, `first-run.sh`, `scripts/smoke.sh`, memory
  and CPU limits; no Watchtower, no mail catcher. `docs/release-checklist.md` has the steps.
- **Backups and monitoring** (`docs/backup.md`, `docs/monitoring.md`): nightly restic snapshots, a
  drill, a live restore, alerts by webhook or e-mail. Both are off until the owner sets a target and
  a destination.
- **Beta** (`docs/beta.md`): `scripts/beta.sh on|off|status`; invite codes in the admin app. Off by
  default.
- **Feedback**: the button on the web app's pages, the admin app's list; screenshots are private.

Verified on the merged code: backend `make lint` and 765 tests (29 ignored); the frontend's
`scripts/check.sh` and 1575 fixture tests; kubesec-deploy `make test` and `make haproxy-test`; the
real stack in uz, ru and en 63 passed, 5 skipped (four need a real lab driver, one the YouTube
client), plus the new `feedback.spec.ts`; no "permission denied" in any log. The smoke test passed on
a local copy of the production compose file with the beta on (11) and off (8). Restore after deleting
every volume: 55 s (5,005 accounts, 1,505 files). Trivy: no HIGH or CRITICAL in the eight product
images. Gitleaks: clean over the whole history of the three repositories.

Not verified: the real server, Docker in place of Podman, ghcr.io pulls, GitHub Actions, Google's
answer to changing a finished broadcast, a real backup target, Telegram.

Open:

- **MinIO's image** is the last public build and has 34 CRITICAL findings; it is not reachable from
  outside except for signed downloads. It needs a replacement.
- PostgreSQL's official image has one CRITICAL (gosu, CVE-2025-68121) until upstream rebuilds it.
- No AAAA records before the compose network has IPv6: HAProxy would see one address for everybody.
- YouTube lessons that are public from before stay public until somebody hides them.
- `scripts/test-beta.sh` runs in `make test` only, not in CI.
- Russian and English texts of this step wait for a proofreader; the new screens have no design board.
- The sign-in page may lose what is typed in its first moment (seen once by a script, cause unknown).

## Before the first deploy (2026-12-28)

- **HSTS** starts at one day, without subdomains, and is a setting (D-298).
- **Malformed addresses** are a 404 in web and admin (frontend D-19.101).
- **Wrong passwords** make an address wait, not the account; wrong one-time codes still make the account
  wait (D-299, frontend D-19.100). kubesec-deploy `scripts/test-sign-in.sh`: 19 checks at a real Keycloak.
- **Passwords** have at least 12 characters and are not the e-mail (D-300, frontend D-19.102); the pages
  say so in uz, ru and en. A deploy gives the rule to a realm that exists. Older passwords keep working.
- **MinIO's replacement** is planned in `STEP23.md` beside the repositories: Garage. The owner answered its
  questions; it starts after the first production deploy.

Open: somebody behind the same public address can make an owner wait there, up to 5 minutes at a time
(D-299). Common passwords of 12 characters or more are not refused (D-300).

## Backlog: before production

- **Own workload images** (the owner's answer 4). busybox and nginx come from Docker Hub through the
  mirror, pinned by digest (kubesec-deploy `lab-images/workloads.lock`) and scanned, not built by
  us. Build them like the track image, push them to the lab images registry, and give templates a
  placeholder for that registry.
- **The weekly check needs a remote.** kubesec-deploy has none, so `lab-images.yml` has not run on
  GitHub yet; `make lab-images-check` runs it locally.
- **The stack's labs test after D-188** has not run against a stack yet.
- **A build cache for CI's image jobs** (the owner's answer of 2026-12-21: later). Backend and
  frontend images compile from scratch on every CI run. The cache mounts of D-194 and D-18.1 help
  only local builds: "BuildKit doesn't preserve cache mounts in the GitHub Actions cache by
  default" ([Cache management with GitHub
  Actions](https://docs.docker.com/build/ci/github-actions/cache/)). That page names the
  workaround `reproducible-containers/buildkit-cache-dance`. Measure a CI run before and after,
  once there is a remote.

## Step 11 in parts (motion)

Brief: motion foundation (tokens, primitives), component states, overlays, navigation and data,
page by page, review material (`/dev/states`, videos in kubesec-frontend `docs/motion/`), checks
(bundle ≤ +40 KB gzip for both apps, Lighthouse not lower than 3 points).

| Part | Status | Commits |
| --- | --- | --- |
| 11.0 Baselines: bundle sizes and Lighthouse before any change (`docs/motion/baseline.json`) | done | frontend `f1fadd5` |
| 11.1 Motion foundation: tokens, `motion.css`, primitives (Reveal, Stagger, CountUp, TypeLines, Skeleton, Presence, useFlip) | done | frontend `e8192b4` |
| 11.2 Shared components: hover, focus, pressed, disabled, loading; card lift; input glow/shake/check; copy "Nusxalandi" | done | frontend `29ca827` |
| 11.3 Overlays (dialogs, drawers, menus, tooltips, toasts) | done | frontend `d23497d` |
| 11.4 Navigation and data (route bar, content fade, skeletons, optimistic updates, empty/error states) | done | frontend `7a6f2b2` |
| 11.5 Page by page (landing hero first) | done: landing, catalog/course/articles/docs, sign-in pages, dashboard, lesson, lab, exam, leaderboard, notifications/settings/certificates, admin, 404/error | frontend `e79e706`, `91c4eb0`, `f30eb9d`, `6bfd4f9`, `14973b1`, `91d9efe`, `aaf357e`, `c69bea5`, `7c3ec91`, `a01d4c7`, `e74bf0b`, `a5ffd39` |
| 11.6 Review material (`/dev/states`, videos in `docs/motion/`) | done: `/dev/states`; eight videos (VP9, 6.7 MB) and `docs/motion/README.md` | frontend `d8953b7`, `e66ea2b` |
| 11.7 Checks, bundle and Lighthouse after | done: reduced-motion sweep (62 routes) and focus-return tours, two findings fixed; all suites green; shipped code +35,944 B gzip for both apps (limit 40 KB); no Lighthouse score changed | frontend `288dc29`, `dd9ae1e` |

**Next action (step 11):** none; the follow-ups (11b) are above. Nothing is pushed (frontend
`main` is ahead of `origin/main`); CI has not run on these commits. Cleaned up: the Podman
service is stopped, the stack's containers are stopped (as before), `.work/base-src` and the
port-override `.env` copy are deleted. Results: kubesec-frontend `docs/motion/README.md`.

Bundle note: "all JS" on disk grew more (+180 KB) than the code users get (+35.9 KB), because
Turbopack copies small shared modules into each route's chunk (its `requestCost` trade-off) and the
dev-only states page counts there too; `e2e/perf/shipped.ts` measures each module once.

Skeletons are page-level `<Suspense>` boundaries, not `loading.tsx` (that would turn the real 404s
of child routes into 200); see kubesec-frontend `docs/decisions.md` → "Navigation and data".

Checking "nothing changed at rest": `pnpm --filter @kubesec/e2e visual -- --design <pkg> --out <dir>`
with the old build, then again after the change with `--design` pointing at a folder whose
`design/screenshots/{desktop,mobile}/` holds the first run's `app/` images and `--threshold 0`.

Measuring: `pnpm --filter @kubesec/e2e perf <out.json>` after a CI-like build (see
`e2e/perf/measure.ts`); Lighthouse 13.9.0 lives in `~/code/Kubesec/.work/tools/lighthouse`, Chromium
in `.work/node/browsers/chromium-1259`.

## How to resume

- Tools live in `~/code/Kubesec/.work` (Node 22, pnpm, Maven 3.9.16, Podman storage); Rust in `~/.cargo`.
- Containers: rootless Podman as Docker API, started with `.work/podman/service.sh`.
- Finished steps are merged from `wip/step-<n>` to `main` only when their checks are green.
