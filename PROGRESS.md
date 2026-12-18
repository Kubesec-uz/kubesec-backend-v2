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
| 10. Hide Keycloak from users | **partial** | branch `wip/step-10` in backend and frontend (see below) |

No commit exists after backend `63e3bea`, frontend `be2b77a`, deploy `9a7dc5d` on `main`.

## Step 10 in parts

Branch `wip/step-10` in all three repositories.

| Part | Status | Commits |
| --- | --- | --- |
| 10.1 Theme `apps/auth-theme` (pages, Uzbek texts, e-mails) | done, seen in a scratch server 26.8.2; wording unit tests | frontend `b64c94a`, `8b08865` |
| 10.1 JAR in CI and as a Dockerfile target | done: target builds with Podman, JAR checked, actionlint clean; the CI jobs themselves have not run (nothing is pushed) | frontend `fcad9bb` |
| 10.1 JAR mounted in deploy; 10.2 hostnames (public `auth.`, console on `auth-admin.…:8001`) | **partial**: compose, Caddyfile, check script, README edited in deploy, **not committed, stack not yet started with them** | — |
| 10.3 Realm: registration signs in at once, `student` default, staff one-time code | done | backend `e7119fc`, `249b4e9` |
| 10.3 The app returns the user to the page they came from | done (unit tests and fixture browser tests) | frontend `8b08865` |
| 10.4 Backend: confirmed e-mail for labs, verification mail, resend | done, 257 tests pass | backend `585b709` |
| 10.4 Lab screen: "confirm your email" with resend button | done (fixture browser test) | frontend `8b08865` |
| 10.5 No password grant | holds (all clients have direct access grants off); check again at the end | — |
| 10.6 Browser tests on the real stack: registration lands signed in, unverified cannot start a lab, staff needs a code | **partial**: `e2e/playwright.stack.config.ts` and `e2e/stack/env.ts` exist, the tests are not written | — |

**Next action:** in kubesec-deploy build the images one at a time (`DOCKER_BUILDKIT=0 podman compose
build <service>` for core-api, worker, web, admin; auth-theme is built), `make reset && make up`,
`make check`, open the console on `auth-admin.kubesec.localhost:8001`, then commit deploy. Then write
`e2e/stack/*.spec.ts` in kubesec-frontend and run it with
`pnpm --filter @kubesec/e2e exec playwright test -c playwright.stack.config.ts`. Then merge
`wip/step-10` into `main` in the three repositories (no push).

## How to resume

- Tools live in `~/code/Kubesec/.work` (Node 22, pnpm, Maven 3.9.16, Podman storage); Rust in `~/.cargo`.
- Containers: rootless Podman as Docker API, started with `.work/podman/service.sh`.
- Finished parts are merged from `wip/step-10` to `main` only when their checks are green.
