# kubesec-backend

Backend of KubeSec.uz: a Rust workspace with one HTTP API (`core-api`, a modular monolith), a
`worker` for events and periodic jobs, and three lab services. The API contract is
[api/openapi.json](api/openapi.json) (OpenAPI 3.1, generated from the code); the frontend's
`packages/api-client` is generated from it.

The whole product (these services, the web and admin apps, Keycloak, the proxy) runs from the
separate `kubesec-deploy` repository. This repository builds and tests the backend.

## Layout

| Path | What |
|---|---|
| `bins/core-api` | The HTTP API. Commands: `serve` (default), `migrate`, `openapi`, `healthcheck`, `content import <dir> [--dry-run]` |
| `bins/worker` | Delivers outbox events to their consumers and runs periodic jobs. Commands: `serve`, `healthcheck` |
| `bins/lab-orchestrator` | Provisions and removes lab environments, enforces their limits and expiry |
| `bins/lab-checker` | Runs the queued checks of a lab session and stores the result |
| `bins/terminal-gateway` | The lab terminal's WebSocket |
| `crates/platform` | Config, telemetry, PostgreSQL and Redis, token checks, problem documents, HTTP layers, outbox, object storage, texts and languages |
| `crates/<module>` | One crate per module: `accounts`, `admin`, `assessment`, `billing`, `catalog`, `certificates`, `classroom`, `community`, `ctf`, `gamification`, `labs`, `learning`, `live`, `notifications`. Each has its own PostgreSQL schema (named like the crate) and its own `migrations/` |
| `crates/lab-drivers` | The real lab drivers (virtual clusters, KubeVirt machines). Only the three lab services link it, so `core-api` and `worker` compile no Kubernetes client |
| `api/` | `openapi.json`, the outbox event schemas (`events/`), and the JSON Schemas of lab templates, CTF challenges and visual lessons |
| `labs/` | The lab templates (YAML) that `core-api` imports when it starts |
| `content/` | Lesson drafts as Markdown, course files, a visual lesson and the writers' check logs ([docs/content-model.md](docs/content-model.md)) |
| `infra/keycloak/realm-kubesec.json` | The one realm export, for frontend and backend |
| `infra/keycloak/common-passwords.txt` | Leaked passwords that nobody may choose; [sources and licences](infra/keycloak/README.md) |
| `seed/dev.sql` | Placeholder data for local development |
| `scripts/` | `test.sh` (tests with their containers), `check-boundaries.sh`, `smoke-test.sh` (an image) |
| `docs/` | See [Documentation](#documentation) |

Module crates use each other only through `app` traits and events. Their adapters are private, and
`scripts/check-boundaries.sh` rejects SQL that names another module's schema.

## Run locally

Needs: Rust (the version in `rust-toolchain.toml`), Docker or Podman with Compose, `sqlx-cli`,
`cargo-deny`, `cargo-audit`. `make help` lists every target.

```sh
cp .env.example .env    # replace every change-me value; .env is git-ignored
make dev                # make up + make migrate + make seed, then core-api and worker with cargo
```

- `make up` starts PostgreSQL, Redis, MinIO, Keycloak and Mailpit from `compose.yaml` and waits
  until they are healthy. `make down` stops them and keeps the volumes.
- `make migrate` runs the migrations of the modules in the Makefile's `MODULES` with `sqlx-cli`.
  That list has 12 of the 14 modules: `labs` and `ctf` are missing. To apply all 14, as
  production does, run `core-api migrate`:

  ```sh
  set -a; . ./.env; set +a; cargo run -p core-api -- migrate
  ```

- `make run-api` and `make run-worker` run one service against the compose stack.
- The API listens on `http://127.0.0.1:8080` (`/healthz`, `/readyz`, `/api/v1/...`), Keycloak on
  `http://127.0.0.1:8081`, Mailpit on `http://127.0.0.1:8025`.
- The lab services have no Makefile target. kubesec-deploy starts them (`make up`, or
  `make dev LABS=1` there).

Details and the optional integrations: [docs/runbook.md](docs/runbook.md).

## Test

```sh
make check             # everything to run before a push: lint, test, deny, audit
make lint              # cargo fmt --check, clippy -D warnings, scripts/check-boundaries.sh
make test              # all tests (scripts/test.sh --workspace --all-features)
make test-unit         # --lib --bins, no containers
make test-integration  # --test '*'
scripts/test.sh -p catalog --test it        # one crate; the arguments go to cargo test
make deny audit        # licences, bans, advisories, sources; RustSec
```

The integration tests start one PostgreSQL and one Redis container (`kubesec-test-postgres`,
`kubesec-test-redis`). `scripts/test.sh` removes them afterwards and fails the run when a test
left its database behind. After a plain `cargo test`, `make test-clean` removes them.

| Variable | Effect |
|---|---|
| `KUBESEC_TEST_DATABASE_URL`, `KUBESEC_TEST_REDIS_URL` | Use servers you already run (the database URL must be an admin URL: every test makes its own database). `scripts/test.sh` then only runs `cargo test` and touches no container |
| `KUBESEC_TEST_KEEP_DB=1` | A failed test keeps its database, and the containers stay |
| `DOCKER` | The container CLI of the scripts (default `docker`). For Podman, set `DOCKER_HOST` to its socket or `DOCKER=podman` |

Builds use the committed `.sqlx` data, so compiling needs no database. After a change:

```sh
make sqlx-prepare    # after changing a query! macro (runs make migrate first: see the note above)
make openapi         # after changing the API: regenerates api/openapi.json
make event-schemas   # after changing an event: regenerates api/events/*.schema.json
make i18n-review     # after changing a text: regenerates docs/i18n-review-{ru,en}.md
```

A test fails when `api/openapi.json`, an event schema or a review file is stale.

Ignored tests (`#[ignore]`) need something the ordinary run does not have:

| Tests | Need | Run with |
|---|---|---|
| Keycloak: tokens, the Admin API, the first administrator | `make up` and `.env` | `make test-keycloak` |
| The object store against MinIO | `make up` and `.env` | `make test-s3` |
| Labs on a cluster: `lab-checker` `real`, `lab-drivers` `vcluster_real` | The lab cluster of kubesec-deploy (`make lab-cluster` there), or a lab host with `LAB_KUBECONFIG=` | `make test-labs-k8s`, `make test-labs-vcluster` |
| A Linux lab in a systemd container | Podman and a systemd image | `make test-labs-linux` |
| The KubeVirt driver | A lab host with KubeVirt | `make test-labs-kubevirt` |
| Capacity, the lab catalogue end to end | A lab host, `LAB_KUBECONFIG=` | `make test-labs-capacity`, `make test-labs-catalogue` |
| `lab-drivers` `incluster_real` | A pod on the lab cluster under a lab service's account | no Makefile target |
| `lab-drivers` token file re-read | Nothing; it waits 51 s | `cargo test -p lab-drivers --lib -- --ignored` |
| Three billing tests (`crates/billing/tests/it/unverified.rs`) | Points to confirm with Payme and Click; they are reminders | — |

## Images

```sh
make images    # the five images, one at a time: kubesec-<binary>:dev
```

One `Dockerfile` builds all five (`--build-arg BIN=<binary>`). `scripts/smoke-test.sh` starts an
image and checks its probes.

## CI

GitHub Actions runs no tests on a push (D-225). Run `make check` before every push.

- `.github/workflows/ci.yml` has one job, `image`, on pushes to `main` and on `v*` tags. It builds
  the five images, smoke-tests each, fails on a CRITICAL Trivy finding, and pushes them to GHCR
  as `ghcr.io/<owner>/kubesec-<binary>` (D-194, D-196). A push that changes only Markdown,
  `docs/`, `crates/*/tests/` or `tests.yml` builds nothing; a tag always builds. Pull requests
  start nothing.
- `.github/workflows/tests.yml` holds the test jobs. It runs only by hand: Actions → Tests → Run
  workflow.
- `.gitlab-ci.yml` is kept for a later move to self-hosting. Nothing runs it.

## Disk space

Cargo keeps every build in `target/` and removes nothing itself. One local `target/` reached
about 200 GB. The dev and test profiles in `Cargo.toml` keep only line tables as debug info, which
more than halves a build.

```sh
du -sh target
cargo clean                  # delete target/ entirely; the next build starts from scratch
cargo clean -p core-api      # only one package's artifacts
```

More, including container images and build caches: [docs/runbook.md](docs/runbook.md),
"When something does not work".

## Documentation

| File | What |
|---|---|
| [docs/architecture.md](docs/architecture.md) | Services, modules, schemas, Redis, Keycloak, storage, events, labs, live providers |
| [docs/content-model.md](docs/content-model.md) | Blocks, revisions, lessons, docs, pages, visual lessons, Markdown, the import command |
| [docs/ctf.md](docs/ctf.md) | Challenges, flags, events, scoring, limits |
| [docs/live.md](docs/live.md) | Live lessons: providers, access, recordings, chat |
| [docs/i18n.md](docs/i18n.md) | Uzbek, Russian and English: where texts live and how fallback works |
| [docs/security.md](docs/security.md) | Auth, audit, lab isolation, limits, keys, and what is not covered |
| [docs/runbook.md](docs/runbook.md) | Running, migrations, parked events, key rotation, known failures |
| [docs/backup-restore.md](docs/backup-restore.md) | What holds state, what a change must keep in mind for backups, and the commands by hand |
| [docs/api-mapping.md](docs/api-mapping.md) | How the first API was derived from the frontend's mock types (step 0) |
| [docs/decisions.md](docs/decisions.md) | Every decision, `D-nnn`, with its reason |
| [docs/lab-templates.md](docs/lab-templates.md), [docs/labs-notes.md](docs/labs-notes.md) | The lab template format; notes on the lab cluster |
| [docs/providers-notes.md](docs/providers-notes.md) | Notes on the YouTube and BigBlueButton APIs |
| [PROGRESS.md](PROGRESS.md) | Where the work stands, step by step |
