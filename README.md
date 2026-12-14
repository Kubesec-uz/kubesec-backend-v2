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
make test            # unit + integration (testcontainers: PostgreSQL, Redis)
make test-keycloak   # real token from the compose Keycloak (after `make up`)
make deny audit      # licenses, bans, advisories
make openapi         # regenerate api/openapi.json (CI fails when it is stale)
make event-schemas   # regenerate api/events/*.schema.json (CI fails when one is stale)
make sqlx-prepare    # refresh .sqlx after changing SQL
```

See [docs/runbook.md](docs/runbook.md) for operations (migrations, key rotation).
