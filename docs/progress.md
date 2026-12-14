# Progress

| Step | Status | Notes |
|---|---|---|
| 0. API mapping | done | `docs/api-mapping.md`, 28 questions |
| 1. Skeleton | done | platform crate, core-api/worker binaries, compose, realm, CI, Dependabot. Image built and smoke-tested with Podman (see below) |
| 2. catalog + learning + accounts | done | 3 modules, migrations, seed, OpenAPI, unit + integration + end-to-end tests |
| 3. assessment + gamification + certificates | done | Exams and attempts, KUBE ledger + achievements + Redis leaderboards, certificates with typst PDFs in S3/MinIO and public verification; worker consumers and jobs (D-30–D-35) |
| 4. billing (Payme, Click) | done | Plans, checkout with Idempotency-Key, orders, derived subscriptions, entitlements; Payme Merchant API (all 6 methods, verified against the official docs) and Click Prepare/Complete (from Click's reference code, unverified); 3 ignored "verify this" tests (D-36–D-39) |
| 5. community, notifications, admin | not started | |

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

## Environment limits

- No Docker daemon access; rootless Podman serves the Docker API (D-03). `docker exec` and container
  healthchecks fail in this sandbox (`oom_score_adj` write denied), so `compose up --wait` reports
  "unhealthy" although the services answer; BuildKit (`docker build`) cannot run, `podman build` can.

## Blocked

None yet.
