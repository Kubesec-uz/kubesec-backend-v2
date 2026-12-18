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
| 11.0 Baselines: bundle sizes and Lighthouse before any change | next | — |

**Next action:** build web and admin as CI does, record bundle sizes and Lighthouse (landing,
dashboard, lesson, admin overview) into kubesec-frontend `docs/motion/baseline.md`, then start
part 11.1 (motion tokens and primitives).

## How to resume

- Tools live in `~/code/Kubesec/.work` (Node 22, pnpm, Maven 3.9.16, Podman storage); Rust in `~/.cargo`.
- Containers: rootless Podman as Docker API, started with `.work/podman/service.sh`.
- Finished steps are merged from `wip/step-<n>` to `main` only when their checks are green.
