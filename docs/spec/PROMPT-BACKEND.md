# Task: Build the KubeSec.uz backend — Phase 1 (MVP)

Read `BACKEND-ARCHITECTURE.md` (v2) in full first. It is the source of truth for scope, boundaries,
data, events, payments, security and delivery. The frontend (`Kubesec-uz/kubesec-frontend`) is finished
and renders every screen from typed mock data — section 8.1 explains how that becomes our API contract.

## Repository
New private repo `Kubesec-uz/kubesec-backend` (Cargo workspace):
- `bins/core-api`, `bins/worker`, `crates/<module>` for: accounts, catalog, learning, assessment,
  gamification, certificates, billing, community, notifications, admin.
  `classroom` and `live` get empty crates with their `app` traits only (implemented in Phase 1b).
- Shared: `crates/platform` (config, tracing/OTel, db pool, auth middleware, outbox, problem+json errors).
- OpenAPI 3.1 generated with `utoipa`, exported to `api/openapi.json`; CI fails if the committed file is stale.
- Migrations per module schema; seed data for local dev with neutral placeholders only
  (never realistic fake people, prices or statistics).
- `compose.yaml`: PostgreSQL, Redis, MinIO, Keycloak (the realm export copied from the frontend repo's
  `infra/keycloak/realm-kubesec.json` — one realm, do not fork it), Mailpit. Images pinned, ports on 127.0.0.1,
  secrets only from a git-ignored `.env` with a fake-value `.env.example`.
- Dockerfiles: multi-stage with `cargo-chef`, final image distroless or scratch (musl), non-root.
- CI: `.github/workflows/ci.yml` with the same rules as the frontend repo (actions pinned to full commit
  SHAs — check each action's releases page, don't guess; least-privilege permissions; only GITHUB_TOKEN;
  PRs never push images). Stages: fmt + clippy → unit → integration (testcontainers) → cargo deny/audit →
  build → container smoke test → Trivy → push to GHCR on main/tags. Dependabot without semver-major updates.

Out of scope now: lab-orchestrator, media-service, classroom/live implementation, Kafka, OpenSearch.
Stub their interfaces so `core-api` compiles and tests run.

## Tech choices
Rust (stable, edition 2021 or newer), tokio, axum, tower/tower-http, sqlx (PostgreSQL, compile-time checked
queries, offline mode for CI), sqlx migrations, utoipa, serde, validator, thiserror/anyhow, jsonwebtoken + a JWKS
cache for Keycloak, tracing + opentelemetry, redis (async), testcontainers, typst for PDFs.
Module boundaries are enforced by the crate dependency graph.

## Auth
- Validate Keycloak JWTs via JWKS (cache with rotation). Roles come from `realm_access.roles`.
- Admin API requires `kubesec-admin` (the same role the admin frontend checks). Write a test that decodes a
  real token from the compose Keycloak and asserts the claim path — don't assume it.

## Work in steps — stop and report after each
0. **Contract first:** read the frontend's `apps/web/lib/mock/` and `apps/admin/lib/mock/` types and produce
   `docs/api-mapping.md`: mock type → endpoint → response schema, plus every mismatch with
   BACKEND-ARCHITECTURE.md as a question. No code in this step.
1. Skeleton: platform crate, config, health/readiness, auth middleware, problem+json, outbox table and
   worker loop, compose, CI. Show `make dev` and the CI run working.
2. catalog + learning + accounts, with OpenAPI, migrations, tests.
3. assessment + gamification (points ledger, Redis leaderboard) + certificates (PDF job in worker,
   public verify endpoint).
4. billing: Payme Merchant API (CheckPerformTransaction, CreateTransaction, PerformTransaction,
   CancelTransaction, CheckTransaction, GetStatement) and Click SHOP API (prepare/complete with MD5
   sign check); idempotent, with a test for every state transition and error code.
   Follow the official Payme and Click documentation exactly; list anything you could not verify.
5. community, notifications (in-app + email; Telegram later), admin endpoints. Final OpenAPI review
   against docs/api-mapping.md.

## Rules
- Respect module boundaries: no cross-schema SQL; modules use each other only via `app` traits or events.
- No `unwrap()`/`expect()` outside tests and startup; `#![forbid(unsafe_code)]`.
- Every side effect across modules goes through the outbox; consumers are idempotent.
- Money is integer tiyin. Primary keys UUIDv7. Times are timestamptz (UTC).
- No secrets in the repo; read from env / Vault Agent files.
- Tests: unit tests for domain logic, integration tests for each endpoint and webhook.
- Git: small logical commits, author "Axmedov Jaloliddin". Do NOT add "Co-Authored-By" or any AI
  attribution lines. Don't push; I push myself.
- Report format: same as the frontend phases — what's done, checks run, decisions, open questions.

Before writing code, reply with a short plan for step 0 and step 1, your choice between the listed
libraries, and any questions or conflicts you found in BACKEND-ARCHITECTURE.md. Wait for approval.
