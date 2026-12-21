# kubesec-backend

Backend of KubeSec.uz: a Rust modular monolith (`core-api`) and a `worker`, as described in
[docs/spec/BACKEND-ARCHITECTURE.md](docs/spec/BACKEND-ARCHITECTURE.md). The API contract is
[api/openapi.json](api/openapi.json) (OpenAPI 3.1, generated from the code); the frontend's
`packages/api-client` is generated from it.

## Layout

| Path | What |
|---|---|
| `bins/core-api` | HTTP API (`serve`, `migrate`, `openapi` commands) |
| `bins/worker` | Outbox consumer and periodic jobs |
| `crates/platform` | Config, telemetry, DB/Redis, Keycloak auth, problem+json, outbox, pagination |
| `crates/<module>` | One crate per module (`domain`, `app`, `adapters`), one PostgreSQL schema each, own migrations |
| `infra/keycloak/realm-kubesec.json` | The one realm export for frontend and backend |
| `seed/dev.sql` | Neutral placeholder data for local development |
| `docs/` | API mapping, decisions, progress, runbook |

Module crates may use each other only through `app` traits and events; their adapters are private
and `scripts/check-boundaries.sh` rejects SQL that names another module's schema.

## Run locally

```sh
cp .env.example .env          # replace every change-me value
make dev                      # PostgreSQL, Redis, MinIO, Keycloak, Mailpit + migrations + seed + API + worker
```

The API listens on `http://127.0.0.1:8080` (`/healthz`, `/readyz`, `/api/v1/...`), Keycloak on
`http://127.0.0.1:8081`, Mailpit on `http://127.0.0.1:8025`.

## Checks

```sh
make lint            # fmt --check, clippy -D warnings, module boundaries
make test            # unit + integration (testcontainers: PostgreSQL, Redis; removed afterwards)
make test-keycloak   # tokens and Admin API of the compose Keycloak (after `make up`)
make deny audit      # licenses, bans, advisories
make openapi         # regenerate api/openapi.json (CI fails when it is stale)
make event-schemas   # regenerate api/events/*.schema.json (CI fails when one is stale)
make sqlx-prepare    # refresh .sqlx after changing SQL
```

## Disk space

Cargo keeps every build in `target/` and never removes anything itself. Builds for other
features, toolchains and old dependency versions pile up there. One local `target/` reached
about 200 GB. The dev and test profiles in `Cargo.toml` keep only line tables as debug info
(backtraces keep file and line; a debugger shows no local variables), which more than halves a
build. To see the size and free space:

```sh
du -sh target
cargo clean                  # delete target/ entirely; the next build starts from scratch
cargo clean -p core-api      # only one package's artifacts
```

[cargo-sweep](https://github.com/holmgr/cargo-sweep) deletes old artifacts and keeps the rest,
so the next build stays incremental. It is a separate tool (`cargo install cargo-sweep`), and its
README says it is no longer maintained.

```sh
cargo sweep --time 30        # delete artifacts older than 30 days
cargo sweep --installed      # delete artifacts of Rust toolchains that are no longer installed
cargo sweep --maxsize 20GiB  # delete the oldest artifacts until target/ is below 20 GiB
cargo sweep --dry-run --time 30   # show what would go, delete nothing
```

## CI

`.github/workflows/ci.yml` runs on pushes to `main`, on `v*` tags and on pull requests. These jobs
must pass:

- **checks:** fmt, clippy and module boundaries.
- **unit:** unit tests and the OpenAPI check.
- **integration:** integration tests against testcontainers.
- **supply-chain:** `cargo deny` and `cargo audit`.
- **image:** builds the five images (core-api, worker, lab-orchestrator, lab-checker,
  terminal-gateway; release profile, one compile for all five) and smoke-tests each. On `main` and
  tags it also pushes them to GHCR as `ghcr.io/<owner>/kubesec-<binary>`, tagged with the full
  commit SHA, `sha-<short>`, and `main` or the tag (D-194, D-196).
- **scan:** Trivy, once per image. The job fails on any CRITICAL finding.

Trivy's HIGH and CRITICAL findings are always saved as a SARIF artifact named `trivy-<image>`,
kept for 14 days, so you can read them without code scanning.

**Repository variable**

| Variable | Default | Effect |
|---|---|---|
| `CODE_SCANNING_ENABLED` | unset | When set to `true`, the `code-scanning` job uploads the SARIF reports to GitHub code scanning. Code scanning needs a public repository or GitHub Code Security. In a private repository without Code Security, leave the variable unset: the upload would fail. |

To set it, go to Settings → Secrets and variables → Actions → Variables, or run
`gh variable set CODE_SCANNING_ENABLED --body true`. Only the `code-scanning` job has
`security-events: write`.

See [docs/runbook.md](docs/runbook.md) for operations (migrations, key rotation).
