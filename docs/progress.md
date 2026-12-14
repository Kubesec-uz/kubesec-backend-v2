# Progress

| Step | Status | Notes |
|---|---|---|
| 0. API mapping | done | `docs/api-mapping.md`, 28 questions |
| 1. Skeleton | done | platform crate, core-api/worker binaries, compose, realm, CI, Dependabot. Image built and smoke-tested with Podman (see below) |
| 2. catalog + learning + accounts | done | 3 modules, migrations, seed, OpenAPI, unit + integration + end-to-end tests |
| 3. assessment + gamification + certificates | not started | |
| 4. billing (Payme, Click) | not started | |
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

## Environment limits

- No Docker daemon access; rootless Podman serves the Docker API (D-03). `docker exec` and container
  healthchecks fail in this sandbox (`oom_score_adj` write denied), so `compose up --wait` reports
  "unhealthy" although the services answer; BuildKit (`docker build`) cannot run, `podman build` can.

## Blocked

None yet.
