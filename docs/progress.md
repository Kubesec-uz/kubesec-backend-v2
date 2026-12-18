# Progress

| Step | Status | Notes |
|---|---|---|
| 0. API mapping | done | `docs/api-mapping.md`, 28 questions |
| 1. Skeleton | done | platform crate, core-api/worker binaries, compose, realm, CI, Dependabot. Image built and smoke-tested with Podman (see below) |
| 2. catalog + learning + accounts | done | 3 modules, migrations, seed, OpenAPI, unit + integration + end-to-end tests |
| 3. assessment + gamification + certificates | done | Exams and attempts, KUBE ledger + achievements + Redis leaderboards, certificates with typst PDFs in S3/MinIO and public verification; worker consumers and jobs (D-30–D-35) |
| 4. billing (Payme, Click) | done | Plans, checkout with Idempotency-Key, orders, derived subscriptions, entitlements; Payme Merchant API (all 6 methods, verified against the official docs) and Click Prepare/Complete (from Click's reference code, unverified); 3 ignored "verify this" tests (D-36–D-39) |
| 5. community, notifications, admin | mostly done | Notifications (in-app, preferences, e-mail queue over SMTP), community (threads, comments, events, rate limits, moderation), admin API with audit log, JSON Schema per event, final OpenAPI review (D-40–D-46). Not built, answering 501: admin create/edit of courses, exams and articles, and `/admin/labs` |

## Checks after step 2

- `cargo fmt --all --check` — OK
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — OK (only Cargo's
  "unused dependency" notes for empty module crates, which are not rustc lints)
- `cargo test --workspace --all-features` (SQLX_OFFLINE=true, Podman via DOCKER_HOST) — 73 passed,
  0 failed, 2 ignored (live Keycloak test, run separately)
- `cargo deny check` / `cargo audit` — see the overnight report
- `api/openapi.json` — current (`committed_openapi_is_current`)
- Container: `podman build --build-arg BIN=core-api` from `git archive` of `b623cc5` → 24.3 MB image;
  `scripts/smoke-test.sh core-api localhost/kubesec-core-api:ci` passed (migrate, `/readyz`, `/healthz`)

## Checks after step 3

- `cargo fmt --all --check` — OK
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` (SQLX_OFFLINE=true) — OK
- `cargo test --workspace --all-features --no-fail-fast` (SQLX_OFFLINE=true, Podman) — 108 passed,
  0 failed, 2 ignored. Includes an S3 test against a MinIO container (upload, signed download,
  tampered link refused).
- `cargo deny --locked check` — advisories ok, bans ok, licenses ok, sources ok (2 quick-xml advisories
  ignored with a reason, D-32)
- `cargo audit` — exit 0; 7 allowed "unmaintained" warnings (chrono via testcontainers; bincode,
  paste, rustybuzz, ttf-parser, unsafe-libyaml, yaml-rust via typst)
- `api/openapi.json` — regenerated and current

## Checks after step 4

- `cargo fmt --all --check` — OK
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` (SQLX_OFFLINE=true) — OK
- `cargo test --workspace --all-features --no-fail-fast` (SQLX_OFFLINE=true, Podman) — 130 passed,
  0 failed, 5 ignored (2 live Keycloak, 3 billing "unverified" tests that fail on purpose)
- `cargo deny --locked check` — advisories ok, bans ok, licenses ok, sources ok
- `cargo audit` — exit 0, 7 allowed warnings (D-32)
- `api/openapi.json` — regenerated and current
- Worker image: `podman build --build-arg BIN=worker` from `git archive` of `f1e4cd9` → 91 MB
  (typst and its fonts; core-api links them too through the certificates crate)

## Checks after step 5 (final, on the closeout commit)

- `cargo fmt --all --check` — OK
- `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` (SQLX_OFFLINE=true)
  — OK, with no Cargo warnings. Four unused workspace dependencies were removed: the leftovers
  `tokio-util` and `testcontainers-modules`, then `classroom` and `live`. The last two stay
  workspace members until a crate depends on them. `Cargo.lock` did not change.
- `bash scripts/check-boundaries.sh` — OK (scope: `src/` and `migrations/`, D-46)
- `cargo test --workspace --all-features --no-fail-fast` (SQLX_OFFLINE=true, Podman) — **170
  passed, 0 failed, 5 ignored**:
  - unit tests: 61 passed;
  - integration tests: 109 passed, 4 ignored, in 20 test binaries;
  - doc-tests: 1 ignored (a doc example).

  The 4 ignored integration tests are the live Keycloak test and 3 billing tests that fail on
  purpose until the Click and Payme points are checked.
- `cargo deny --locked check` — advisories ok, bans ok, licenses ok, sources ok
- `cargo audit` — exit 0, 7 allowed warnings (D-32)
- `cargo test -p core-api --test openapi` — 2 passed (`api/openapi.json` current, 62 paths)
- `cargo test -p worker --test event_schemas` — 2 passed (9 files in `api/events/` current)
- `docker compose --profile app config --quiet` — OK

**Fixed during closeout.** The compose `app` profile loaded `.env` host addresses into the
containers: the API listened on `127.0.0.1` inside its container, and S3 pointed at the container
itself. `compose.yaml` now overrides both (commit `7e274a4`). This was checked only with
`docker compose config`; see Environment limits.

**Not rebuilt for step 5.** The container images. The last builds are core-api at `b623cc5` (smoke
test passed) and the worker at `f1e4cd9`.

## Environment limits

- No Docker daemon access; rootless Podman serves the Docker API (D-03). `docker exec` and container
  healthchecks fail in this sandbox (`oom_score_adj` write denied), so `compose up --wait` reports
  "unhealthy" although the services answer; BuildKit (`docker build`) cannot run, `podman build` can.

## Blocked

None.

# Second overnight run (2026-12-15/16)

| Step | Status | Notes |
|---|---|---|
| 1. CI disk headroom | done | `.github/actions/free-runner-disk` before every workspace build |
| 2. Verified completions (D-22 → D-47, D-48) | done | Reported labs and quizzes do not count, quizzes graded on the server, audited single-lesson override. 182 tests pass, 5 ignored |
| 3. Atomic audit log (D-44 → D-49) | done | Change and audit row in one transaction for every admin mutation; crash tests with a lost connection and a SIGKILLed process |
| 4a. Admin: users (D-50) | done | Create with invitation, detail, roles, invitation and reset links, end sessions through the Keycloak Admin API; tested with a fake provider, a fake HTTP Keycloak and once against the compose Keycloak 26.8 (mail arrived in Mailpit) |
| 4b. Admin: courses (D-51) | done | Draft, texts, modules, lessons of all four kinds, order, publish check; every edit is in the atomicity test |
| 4c. Admin: exams and questions (D-52) | done | Draft, settings, questions, order, publish check; a published exam only takes corrections |
| 4d. Admin: payment page and refund (D-53) | done, sandbox only | No provider call exists for real refunds: neither provider's merchant refund API could be verified |
| 4e. Admin: CSV export (D-55) | done | Accounts and payments, made by the worker, own exports only, deleted after 24 h |
| 4f. Admin: articles (D-54) | done | Not named in the brief, but the design has the screen: create, edit, publish, schedule, unpublish |
| API fixes found by the frontend | done | Enum values and operation ids in the OpenAPI document, author and video length on course cards, the leaderboard's own periods |
| `healthcheck` command (D-56) | done | core-api and worker probe their own `/readyz`, for container healthchecks |
| 5. Frontend on the real API | done | In kubesec-frontend; screens without an API are listed in its README |
| 6. One compose for the whole stack (D-58) | done | In kubesec-deploy; tested from empty volumes with Podman, not with a Docker server |
| 7. Live lessons, foundation (D-57) | done | `provider` per lesson, `LiveProvider` with a fake, teacher and admin routes. YouTube and BigBlueButton need their own spec |

Final state: 250 tests pass, 6 ignored. The record of this run is [REPORT-overnight-2.md](REPORT-overnight-2.md).

## Step 10: the identity server is hidden from users

The resume file is [../PROGRESS.md](../PROGRESS.md). Work is on the branch `wip/step-10`.

| Part | Status | Notes |
| --- | --- | --- |
| Realm: theme, `uz`, registration without forced verification, staff one-time code (D-59, D-60, D-62, D-63) | done | Seen in a scratch server 26.8.2 with the theme JAR |
| Confirmed e-mail for labs, verification mail, resend (D-60, D-61) | done | `email-unverified`, `POST /api/v1/me/email-verification`, worker consumer `accounts.verify-email` |
| Profile at the first authenticated request of any module; confirmation through `send-verify-email` (D-68, D-69) | done | Concurrent first requests: one profile, one event, one message |
| Whole stack with the theme and the separate admin host (kubesec-deploy) | done | `make check` 19 of 19; see kubesec-deploy `docs/verification.md` |
| Browser tests on the real stack (kubesec-frontend `e2e/stack`) | done | 5 of 5: registration lands signed in with no identity-server text; unconfirmed users cannot start a lab; staff one-time code; no console on the public host; no password grant |

State after these parts: 260 tests pass, 6 ignored. Step 10 is merged into `main` in all three
repositories (2026-12-18).
