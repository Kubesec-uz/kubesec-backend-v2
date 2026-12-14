# Decisions

Format for decisions taken without the owner during the overnight run:
`DECISION (overnight) — <what> — <why> — <how to reverse>`. Each has an anchor (`D-NN`) that the
overnight report links to. Questions about the frontend contract are in `docs/api-mapping.md`.

## Environment and repository

### D-01
DECISION (overnight) — The repository lives in `~/code/Kubesec/kubesec-backend` (git repo, branch
`main`, no remote). Tools, caches, the read-only frontend clone and container storage live in
`~/code/Kubesec/.work/` (outside the repo). — The brief says `~/code/kubesec/`; the existing folder is
`~/code/Kubesec` (capital K) and holds only the spec zip; a sub-folder keeps the zip out of git and
matches the GitHub repo name. — Move the folder; nothing refers to the absolute path.

### D-02
DECISION (overnight) — The frontend was read from a shallow, read-only clone of
`Kubesec-uz/kubesec-frontend` at `05c923c` in `.work/kubesec-frontend` (SSH key of this machine,
fetch only). — It was not on disk. Nothing was pushed or changed there. — Delete `.work/kubesec-frontend`.

### D-03
DECISION (overnight) — The Docker daemon refuses this user (`permission denied` on
`/var/run/docker.sock`), so containers run on rootless Podman through its Docker-compatible API
(`.work/podman/service.sh`; image storage in `.work/podman/storage`, runtime socket on tmpfs).
Testcontainers and `docker compose` use it through `DOCKER_HOST`. — No global changes; Podman was
already installed. — Use Docker by unsetting `DOCKER_HOST`.

## Identity

### D-04
DECISION (overnight) — The Keycloak realm export does not exist in the frontend repo (not at `main`,
not in any open PR, not on disk), so the backend creates `infra/keycloak/realm-kubesec.json` as the
one provisional source of truth: realm `kubesec`, realm roles from spec §4.5, clients `kubesec-web`
(public, PKCE) and `kubesec-admin` (confidential) — the client ids the frontend `.env.example` files
already use — and no users, no secrets (the admin client secret is an `${ENV}` placeholder). — The
brief says "copy it, do not fork it"; with no original, one file in one place is the simplest reading
that avoids two diverging realms. — When the frontend (or `kubesec-gitops`) owns the file, replace ours
with a copy of theirs and keep the test that checks the token claims.

### D-05
DECISION (overnight) — Both realm clients get an audience mapper that adds `kubesec-api` to the access
token `aud`; core-api requires that audience, the realm issuer, RS256 and `exp`. Roles are read from
`realm_access.roles`. — Without an audience check any token from the realm (for example one issued to
an unrelated client) would be accepted. — Set `KUBESEC_AUTH_AUDIENCE` to another value, or remove the
mapper and the check together.

## External services

### D-06
DECISION (overnight) — The official Click docs (docs.click.uz) block automated clients with a web
application firewall, so the SHOP API was implemented from Click LLC's own reference implementation
(`github.com/click-llc/click-integration-php`, commit `1ca66fe`) and marked "verified against vendor
reference code, not against the docs". Unverified parts are listed in the overnight report and in an
ignored test. — The brief forbids inventing protocol fields; the vendor's own code is the closest
official source reachable. — Compare with the docs page in a browser and fix the constants in
`crates/billing/src/adapters/click.rs`.

### D-07
DECISION (overnight) — MinIO no longer publishes community images (Docker Hub `minio/minio` has no
tags; `quay.io/minio/minio` needs a login), so compose pins the last public build
`bitnamilegacy/minio:2025.7.23-debian-12-r5` for local development only. — The spec names MinIO and
the code only speaks S3, so any S3-compatible store works. — Pick a maintained S3 store (for example
RustFS, SeaweedFS or Garage) and change one service in `compose.yaml`.

## API contract

### D-08
DECISION (overnight) — Mock display values become raw API values: machine keys instead of Uzbek labels
(course tag, cover), seconds and counts instead of formatted strings, RFC 3339 times instead of
`[SANA]`, integer levels 1–3 in both apps, `provider` instead of card network. Every case is listed as
a question (Q1–Q28) in `docs/api-mapping.md`. — §8.1: differences must be decided explicitly; raw
values keep copy and formatting in the frontend. — Change the DTOs in the module's `adapters/http.rs`
and regenerate `api/openapi.json`.

## Skeleton (step 1)

### D-09
DECISION (overnight) — Each module crate has its own `sqlx.toml` (`migrate.table-name =
"<schema>._sqlx_migrations"`, `create-schemas = ["<schema>"]`) and its own `migrations/`. `core-api
migrate` runs every module's `sqlx::migrate!()`; `make migrate` runs the same files with sqlx-cli. —
"Migrations per module schema" with independent version numbers and no shared migrations table;
sqlx 0.9 supports this directly. — Merge the folders into one `migrations/` and drop the per-crate
`sqlx.toml` files (migration history tables would need copying).

### D-10
DECISION (overnight) — Every writing schema has the same `outbox` table (spec §5) with three extra
columns: `available_at` (retry backoff), `failed_at` (parked after 10 attempts for a human), `attempts`
and `last_error`; consumers dedupe in an `inbox(consumer, event_id)` table in their own schema. The
whole event is retried when one handler fails, so handlers must be idempotent. The outbox SQL is the one
place with runtime-built SQL (schema names come from a `[a-z_]` allow-list, wrapped in `AssertSqlSafe`).
— At-least-once delivery without a broker; no cross-schema writes. — Per-consumer delivery state
(one row per handler and event) if retries of healthy handlers become expensive.

### D-11
DECISION (overnight) — Unit tests live in `src/` (`cargo test --lib --bins`), integration tests in
`tests/` (`cargo test --test '*'`). Testcontainers start one reusable PostgreSQL and one Redis
(`kubesec-test-postgres`, `kubesec-test-redis`); every test gets a fresh database, and databases older
than one hour are dropped. `KUBESEC_TEST_DATABASE_URL` / `KUBESEC_TEST_REDIS_URL` use existing servers.
— One container per test is slow on CI runners; one per binary leaks containers because statics are
never dropped. — Remove `ReuseDirective::Always` in `platform::testing`.

### D-12
DECISION (overnight) — The real-token test (`crates/platform/tests/keycloak_live.rs`, `make
test-keycloak`) creates a temporary user with `kubesec-admin` through the admin REST API, signs in with
the real `kubesec-web` client (authorization code + PKCE through the login form), checks
`realm_access.roles`, `aud` and `azp`, validates the token with `JwksVerifier`, and deletes the user.
It is `#[ignore]`d in CI because it needs the compose Keycloak. — Tests the real client configuration,
not a test-only client with password grant. — Run it in CI with a Keycloak service container.

### D-13
DECISION (overnight) — Admin 2FA (spec §4.5: "required for all admin roles") is not in the realm export
yet: a conditional-OTP browser flow written by hand could break the import, and it could not be checked
against the docs overnight. The realm has the TOTP policy; the flow is listed under Unverified. —
Safer than an unverified authentication flow in the one shared realm. — Add a copy of the browser flow
with "Condition - user role" + "OTP Form" for the admin roles, export the realm, replace the file.

### D-14
DECISION (overnight) — Identity providers (GitHub, Telegram) are not in the realm export: GitHub needs
an OAuth app's id and secret, Telegram is open decision #1. The frontend's `kc_idp_hint` buttons fail
until they are added. — No invented client ids. — Add `identityProviders` with `${ENV}` placeholders.

### D-15
DECISION (overnight) — Builds use `SQLX_OFFLINE=true` by default (`.cargo/config.toml`), so compiling
never needs a database; `make sqlx-prepare` refreshes `.sqlx` from the compose database. — The
checked-in query data is what CI and Docker builds use anyway. — Remove the `[env]` entry.

### D-16
DECISION (overnight) — Workspace lints forbid `unsafe_code` and deny `unwrap_used`, `expect_used`,
`panic`, `todo`, `dbg_macro` (clippy); tests are exempt (`clippy.toml`, and an `allow` at the top of
integration-test files). — Enforces "no unwrap()/expect() outside tests and startup" mechanically. —
Edit `[workspace.lints]`.

### D-17
DECISION (overnight) — One Dockerfile builds either binary (`--build-arg BIN=core-api|worker`):
cargo-chef layers, static musl build on `rust:1.100.1-alpine3.25`, final image
`gcr.io/distroless/static-debian13:nonroot` pinned by digest, user 65532. — Same pattern as the
frontend's `APP` argument. — Split into two Dockerfiles if the images diverge.

### D-18
DECISION (overnight) — `sqlx-cli` was reinstalled with the `sqlx-toml` feature (`cargo install
sqlx-cli --version 0.9.1 --no-default-features --features postgres,rustls,sqlx-toml`); without it the
CLI refuses the per-module `sqlx.toml`. Image builds and the container smoke test run from a
`git archive HEAD` export in `.work/build-ctx`, so edits made while a build runs cannot race it. — The
first build failed because `Cargo.toml` changed under `--locked` mid-build. — Use the Makefile targets
directly once nothing edits the tree.

## Step 2: catalog, accounts, learning

### D-19
DECISION (overnight) — Course text: the short catalog-card text is stored as `courses.blurb` and sent as
`CourseCard.description`; the course page's long text is `CourseDetail.description`, and the page also
has `summary` (lead). `CourseDetail` is its own schema (not card + fields) and has no `hasExam`: the
catalog may not depend on assessment, and the frontend learns about an exam from
`GET /courses/{slug}/exam` (404 when there is none). — The mock uses `description` for both texts. —
Add `hasExam` through a port in `core-api/src/ports.rs` if the page needs it before loading the exam.

### D-20
DECISION (overnight) — Catalog order: featured courses first (`featured_rank` ascending), then the rest
in creation order (UUIDv7); the cursor is `(rank, id)`. `?featured=true` returns only featured courses
(home page "top" tab). Text search `q` matches title and code (`ILIKE`, wildcards escaped, ≤100 chars). —
Stable keyset pagination without a separate sort field. — Add a `sort` parameter.

### D-21
DECISION (overnight) — Lesson pages, lab content (`GET /courses/{slug}/labs/{labSlug}`) and progress
are served by `learning`, which checks enrolment (else 404 `not-found`) and the plan on every request
(else 402 `plan-required`). A downgraded user keeps enrolment and progress but cannot open paid
lessons until the plan returns. Lesson `previous`/`next` are plain neighbours in course order (the
mock's "previous video / next non-video" rule is a design artefact). — Course content of paid courses
must not be public. — Move lab content to catalog if labs become public previews.

### D-22
DECISION (overnight) — Progress rules: `completed` is final; `secondsWatched` only grows; values are
clamped to 0–86 400 and out-of-range input is 422. In Phase 1 every lesson kind, including labs and
quizzes, is completed by the client's `PUT /lessons/{id}/progress`, because lab-checker does not exist
yet and quizzes have no server-side grading. — Without it no course could be completed. — When
lab-checker emits `lab.passed`, reject client completion of `lab` lessons and complete them from the
event.

### D-23
DECISION (overnight) — No separate `course.completed` event: `lesson.completed` carries
`courseCompleted: true` on the lesson that finished the course (spec §6 lists `lesson.completed` as the
certificates trigger). Completion is serialized by locking the enrolment row, so concurrent reports
complete a course exactly once (tested). — Fewer event types; follows the spec table. — Add the event
and emit it next to `lesson.completed`.

### D-24
DECISION (overnight) — Activity heatmap: count = lessons started + lessons completed per UTC day;
levels 0 → 0, 1–2 → 1, 3–5 → 2, ≥6 → 3. `GET /me/activity` defaults to the last 30 days and allows at
most 366 days. — The mock's shading is a design formula, not data. — Change `domain::activity_level`.

### D-25
DECISION (overnight) — Recommendations: published courses the user is not enrolled in, at the highest
level they are enrolled in or one above (level 1 when none), same level first, at most 4; only
`kind: "course"` in Phase 1 (labs and paths later). — Simple, explainable rule as the mapping planned. —
Change `recommendations` in `learning`.

### D-26
DECISION (overnight) — Accounts: a profile is created on the first authenticated accounts call
(`GET /me`, `PATCH /me`, settings); `user.registered` is emitted once and carries only `userId` (PII
minimization, spec §9) — consumers read the profile via `AccountsQueries`. The e-mail is copied from the
token on each call; the first display name is the token's `name`, else the e-mail's local part, else
`[ISM]`. — Keycloak has no webhook to the API in Phase 1. — Add a Keycloak event listener later.

### D-27
DECISION (overnight) — Settings are `locale` (`uz` | `ru` | `en`, default `uz`) and `profilePublic`
(default `false`, privacy by default). Request bodies reject unknown fields (422) so typos never
silently do nothing; in PATCH bodies an absent field is kept and `null` or `""` clears an optional one.
— Q13 is open. — Edit `domain::Locale` / remove `deny_unknown_fields`.

### D-28
DECISION (overnight) — Blocked accounts: `platform::auth::UserGate` runs after token verification for
every authenticated extractor; `accounts::BlockedAccountGate` checks `accounts.profiles.blocked_at`
(one primary-key lookup per authenticated request) and answers 403 `account-blocked`. This does not end
Keycloak sessions. — Must hold across all modules without each one checking. — Also disable the user
in Keycloak when the admin API gets a service account (Phase 2); cache the flag in Redis if the lookup
shows up in latency.

### D-29
DECISION (overnight) — Cross-module wiring: a module that needs another module defines a port trait in
its own `app` (e.g. `learning::app::Entitlements`, `CertificateCounter`), and `core-api/src/ports.rs`
adapts the provider's `app` trait to it. Module crates keep `adapters` private; others see `app` and
`domain` only. No cross-schema foreign keys: `learning` stores catalog ids and filters missing or
unpublished courses at read time. Until steps 3–4, `core-api` wires `FreePlanOnly` and `NoCertificates`.
— Keeps the crate graph acyclic (catalog ← learning ← certificates ← …) and boundaries compile-checked.
— None needed.
