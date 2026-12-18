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
| 10.1 Theme `apps/auth-theme` (pages, Uzbek texts, e-mails) | done, seen in a scratch server 26.8.2 | frontend `b64c94a` |
| 10.1 JAR in CI, mounted in deploy | **partial**: Dockerfile stage and compose edits written, not built, not committed; no CI job | — |
| 10.2 Hostnames: public `auth.`, admin console on a separate internal hostname | **partial**: Caddyfile and compose edited in deploy, untested, not committed | — |
| 10.3 Realm: registration signs in at once, `student` default, staff one-time code | done | backend `e7119fc`, `249b4e9` |
| 10.3 The app returns the user to the page they came from | not started (frontend) | — |
| 10.4 Backend: confirmed e-mail for labs, verification mail, resend | done, 257 tests pass | backend (this commit) |
| 10.4 Lab screen: "confirm your email" with resend button | not started (frontend) | — |
| 10.5 No password grant | holds (all clients have direct access grants off); check again at the end | — |
| 10.6 Browser tests: registration lands signed in, unverified cannot start a lab, staff needs a code | not started | — |

**Next action:** frontend web app: `/login` and `/register` go straight to the themed pages and
return to the page the user came from; the lab screen shows the e-mail notice with a resend button;
regenerate the API client from `api/openapi.json`. Then the CI job for the JAR, then bring up
`kubesec-deploy` and run the three browser tests.

## How to resume

- Tools live in `~/code/Kubesec/.work` (Node 22, pnpm, Maven 3.9.16, Podman storage); Rust in `~/.cargo`.
- Containers: rootless Podman as Docker API, started with `.work/podman/service.sh`.
- Finished parts are merged from `wip/step-10` to `main` only when their checks are green.
