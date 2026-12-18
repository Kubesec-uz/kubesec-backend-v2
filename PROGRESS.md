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

| Part | Status |
| --- | --- |
| 10.1 Theme `apps/auth-theme` (pages, Uzbek texts, e-mails), JAR in CI, mounted in deploy | pages, texts and e-mails written; JAR builds; **not yet** seen in a server, no CI job, not mounted |
| 10.2 Hostnames: public `auth.`, admin console on a separate internal hostname | not started |
| 10.3 Realm: registration signs in at once, no forced verification, `student` default | `verifyEmail` off (wip commit); themes, locale, staff one-time-code flow open |
| 10.4 Verification e-mail after registration; labs need a confirmed e-mail; resend | not started |
| 10.5 No password grant | holds today (all clients have direct access grants off); keep checking |
| 10.6 Tests: registration lands signed in, unverified cannot start a lab, staff needs a code | not started |

**Next action:** start a scratch Keycloak 26.8.2 with the JAR and the realm, look at every page,
then build the staff one-time-code flow and export it into `infra/keycloak/realm-kubesec.json`.

## How to resume

- Tools live in `~/code/Kubesec/.work` (Node 22, pnpm, Maven 3.9.16, Podman storage); Rust in `~/.cargo`.
- Containers: rootless Podman as Docker API, started with `.work/podman/service.sh`.
- Finished parts are merged from `wip/step-10` to `main` only when their checks are green.
