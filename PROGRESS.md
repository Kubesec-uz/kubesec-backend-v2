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
| 11. Motion and interactions (web, admin, sign-in theme) | **started** 2026-12-18 | branch `wip/step-11` in kubesec-frontend |

## Step 10 (done)

Theme, realm, labs need a confirmed e-mail, profile at the first request (D-68), confirmation mail
with its own subject (D-69), hidden admin console, stack tests. Verified from empty volumes: backend
260 tests, frontend unit and fixture browser tests, `make check` 19 of 19, stack browser tests 5 of 5
(kubesec-deploy `docs/verification.md`). Not verified: the CI jobs (nothing is pushed), a Docker
server, a GitHub identity provider (needs an OAuth app).

Note for local runs: on 2026-12-18 another stack (not started by this work; root-owned
`kubesec-deploy/docker-compose.yml`, a copy of `compose.yaml`) held ports 8000/8001, so the checks ran
with ports 8100/8101 from a copy of `.env`.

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
| 11.7 Checks, bundle and Lighthouse after | **in progress**: reduced-motion sweep (62 routes) and focus-return tours added, two findings fixed; all suites green; measuring | frontend `288dc29` |

**Next action:** part 11.7: bundle and Lighthouse after (`docs/motion/after.json`, compared
with `baseline.json`: +40 KB gzip for both apps at most, no score more than 3 points lower);
then the report and the cleanup (stack containers stopped, `~/code/Kubesec/.work/base-src`,
`$S/d8100/.env`), and merging `wip/step-11` into main. The admin has no sort
indicator, bulk bar or wizard to animate (none in its design or API; see kubesec-frontend
`docs/decisions.md`). The lab's session states run in a frontend mock (`?labSeconds=N` shortens
one), because the API has no lab sessions yet. The sign-in theme was seen rendered with the real
identity server while recording `register-dashboard.webm` (stack on ports 8100/8101, images web
and auth-theme rebuilt on 2026-12-18; the stack is stopped again).

Bundle note for 11.7: "all JS" on disk grew more than the code did, because Turbopack copies small
shared modules into each route's chunk (its `requestCost` trade-off). Code added, each module counted
once, was +24 KB gzip for both apps after 11.4. A build of the pre-motion commit for that comparison
is in `~/code/Kubesec/.work/base-src` (delete it at the end).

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
