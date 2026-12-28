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
than one hour are dropped (cleanup tightened in D-111). `KUBESEC_TEST_DATABASE_URL` /
`KUBESEC_TEST_REDIS_URL` use existing servers.
— One container per test is slow on CI runners; one per binary leaks containers because statics are
never dropped. — Remove `ReuseDirective::Always` in `platform::testing`.

### D-12
DECISION (overnight) — The real-token test (`crates/platform/tests/it/keycloak_live.rs`, `make
test-keycloak`) creates a temporary user with `kubesec-admin` through the admin REST API, signs in with
the real `kubesec-web` client (authorization code + PKCE through the login form), checks
`realm_access.roles`, `aud` and `azp`, validates the token with `JwksVerifier`, and deletes the user.
It is `#[ignore]`d in CI because it needs the compose Keycloak. — Tests the real client configuration,
not a test-only client with password grant. — Run it in CI with a Keycloak service container.
*2026-12-20:* staff must give a one-time code since D-62, so the test signs in as staff does: the
first sign-in sets up an authenticator on Keycloak's setup page with `KUBESEC_DEV_TOTP_SECRET` (in
`.env`; Keycloak 26.8.2 keeps the key the form sends back, `UpdateTotp.processAction`), the second
one gives a code on the one-time-code form after a wrong code was refused. The token checks run on
the second sign-in's token.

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
clamped to 0–86 400 and out-of-range input is 422. — A player reports often and out of order. —
Change the rules in `learning::domain::apply_report`. *(Until D-47 the client could also complete labs
and quizzes; now its report of those does not count.)*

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
every authenticated extractor; `accounts::BlockedAccountGate` (since D-68 `accounts::AccountGate`) checks `accounts.profiles.blocked_at`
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

### D-30
DECISION (overnight) — Exams: `POST /exams/{id}/attempts` resumes the caller's open attempt (200)
instead of needing an `Idempotency-Key`; one open attempt per user and exam (unique partial index), and
starts are serialized with an advisory lock. An attempt left open past its deadline is graded at the
deadline when the user next starts or reads it. `attemptsAllowed: null` means unlimited. Score is
`floor(correct × 100 / total)`; an exam with no questions never passes. Answers are rejected (409) once
the attempt is closed. `exam.submitted` goes out on every submit, `exam.passed` only on the user's first
pass of that exam (points and certificates key on it). The review says per question whether the answer
was right but never reveals the right option. `kubeAwarded` is `null` while the points consumer has not
run and `0` for attempts that earn nothing (Q10). Starting needs enrolment (404 otherwise) and the
course plan (402). — Retakes must not leak answers or farm points; resume is simpler than idempotency
keys for a single-user resource. — Change `assessment::domain` / the start handler.

### D-31
DECISION (overnight) — KUBE points: video and text lessons 10, quizzes 20, labs 30, course completion
+100 (folded into the last lesson's ledger row, reason `course.completed`), first exam pass 50. One ledger
row per source event (`source_event_id UNIQUE`). Achievements: `first-lab`, `streak-7` (7 consecutive
UTC days with a completed lesson), `first-flag` (CTF, not earned in Phase 1), `first-course`,
`first-exam`; the last two have `[YUTUQ NOMI]` placeholders because the design has none. — The design
has no numbers; these are placeholders an admin can change. — Edit `gamification::domain` and the seed
rows in the migration.

### D-32
DECISION (overnight) — `cargo deny` and `cargo audit` ignore RUSTSEC-2026-0194 and RUSTSEC-2026-0195
(quick-xml 0.38). The crate comes only through typst 0.15.1 → hayagriva 0.10.1 → citationberg 0.7.0, all
latest releases, so there is no patched path. quick-xml 0.38 is called only by
`IndependentStyle::from_xml` for a user-supplied `.csl` file; the certificate renderer's `World` refuses
every file read (tested) and the template has no bibliography, so no untrusted XML reaches it. typst
also brings 6 unmaintained crates (bincode, paste, rustybuzz, ttf-parser, unsafe-libyaml, yaml-rust) that
`cargo audit` reports as allowed warnings. — The spec requires typst. — Remove both ignores (deny.toml,
.cargo/audit.toml) when typst ships a citationberg on quick-xml ≥ 0.41.

### D-33
DECISION (overnight) — Certificates are issued by the worker (`certificates.issue`) on `lesson.completed`
with `courseCompleted` or on `exam.passed`, whichever comes last, when the course has
`has_certificate`, learning reports the course completed and — if the course has a published exam — the
user passed it. One per user and course. Holder name (display name) and course title are copied at issue
time. Codes are `KS-XXXX-XXXX-XXXX`: 60 random bits from the thread CSPRNG in Crockford base32;
verification is case-insensitive and malformed codes get the same 404 as unknown ones. Signing codes with
Vault Transit (spec §9) is left for Phase 2. Revoked certificates (`revoked_at`, set by the admin API)
stay verifiable with `valid: false` but leave the learner's list and count. — Spec §4.1, §6. — Change
`IssueConsumer` / `domain::new_code`.

### D-34
DECISION (overnight) — Certificate PDFs: rendered in the worker with typst from
`crates/certificates/templates/certificate.typ`. Values reach the template only through `sys.inputs`, so
names are never evaluated as markup (tested). Fonts are the ones bundled in typst-assets (OFL notice in
`licenses/`, copied into the images); the printed date is `DD.MM.YYYY` in Tashkent time (UTC+5). The
layout and copy are placeholders until the design has a certificate page. PDFs go to S3/MinIO at
`certificates/{id}.pdf`; `pdfUrl` is a presigned GET valid for 1 hour, signed for
`KUBESEC_S3_PUBLIC_ENDPOINT` (the browser-facing host). A `certificate-pdf-backfill` job (every 5 min)
renders any certificate still without a PDF. Without `KUBESEC_S3_BUCKET` certificates are still issued
and `pdfUrl` stays `null`. This replaces `NoCertificates` from D-29. — The frontend needs a link that
works without the bearer token. — Serve PDFs through an authenticated redirect endpoint instead if
presigned links are unwanted.

### D-35
DECISION (overnight) — Leaderboards: Redis sorted sets `{prefix}:lb:all`, `:lb:month:YYYY-MM` and
`:lb:week:YYYY-Www` (ISO week, UTC), each score being the user's ledger sum for the period. The consumer
sets (not increments) a user's scores after each award, so replays cannot inflate them; a
`leaderboard-rebuild` job rebuilds all three from the ledger every 10 minutes into a temporary key and
renames it atomically. Week keys expire after 35 days, month keys after 400. `displayName` is `null` for
private profiles (D-27) except the caller's own row; `me` is `null` for anonymous callers; `ctfRank` is
`null` until CTF (Phase 3). `KUBESEC_REDIS_PREFIX` (default `kubesec`) separates environments sharing a
Redis. — Redis is a cache rebuilt from PostgreSQL (spec §5). — Change `gamification::domain::Period`.

## Billing (step 4)

### D-36
DECISION (overnight) — Billing model: an order is tied to the provider chosen at checkout (a Payme
order is unknown to Click and vice versa). `POST /checkout` needs `Idempotency-Key`; the key is unique
per user in PostgreSQL (`orders.idempotency_key`), a repeat returns the same order with 200, and the same
key with another plan/period/provider is 422 `reused`. Plans (codes, names from the design, placeholder
features) are in the migration; prices are data (`billing.plan_prices`, set by an admin; the dev seed
uses a placeholder 100 tiyin, Q15). A plan without a price is not on sale (the team plan today). The
subscription is derived: paid orders are replayed in payment order, each adding one calendar month/year
after the later of its payment time and the current end; the plan follows the latest paid order; a
refund removes that order's period. No automatic renewal. The subscription row is rewritten in the same
transaction that performs or refunds the payment (instead of billing consuming its own
`payment.succeeded`), and `payment.succeeded`, `payment.refunded` and `subscription.changed` go to the
outbox for notifications. `core-api` adapts `BillingQueries::plan` to learning's `Entitlements`
(`BillingEntitlements`, replacing `FreePlanOnly`). Providers send the buyer back to
`{KUBESEC_PUBLIC_WEB_URL}/checkout/{orderId}` (the frontend needs that route). Webhooks live under
`/api/v1/webhooks/…`. — Simple, auditable, idempotent; only `performed` grants access (spec §7). — Change
`domain::replay` for other renewal rules.

### D-37
DECISION (overnight) — Payme details beyond the docs: the account field is `order_id` (our order UUID;
set the same field in the cash register). Account errors use the documented merchant range: -31050
order not found (also malformed or another provider's order), -31051 order not payable (paid,
cancelled, refunded); both carry `data: "order_id"`. A second CreateTransaction for an order that
already has a waiting transaction gets -31008 (sandbox rule). The 12-hour timeout is measured from
Payme's `time`; an expired transaction met by CreateTransaction (repeat) or PerformTransaction is
cancelled with reason 4 and answered -31008. CancelTransaction after perform is always accepted as a
refund (state -2, order refunded, access removed); -31007 is never returned. Basic credentials are
compared in constant time; unauthenticated requests get -32504 even when the body is not JSON. Times
are stored with millisecond precision so repeated calls get identical answers. Responses include
`"jsonrpc": "2.0"` and always use HTTP 200; other HTTP methods get -32300. Payme's source IPs
(185.234.113.1–15) are to be allow-listed at the ingress, not in the app. — Payme docs leave these to
the merchant. — Listed in the ignored test `billing/tests/it/unverified.rs`.

### D-38
DECISION (overnight) — Click details (reference implementation, D-06): requests are read as
form-urlencoded, or JSON when `Content-Type: application/json`; answers are JSON with
`click_trans_id`, `merchant_trans_id`, `merchant_prepare_id`, `merchant_confirm_id`, `error`,
`error_note` (the reference's note texts). The prepare id is a bigint sequence and doubles as the
confirm id. The signature includes `merchant_prepare_id` when the request's `action` is 1. A signed
request for another `service_id` is -8. Repeated Prepare/Complete for the same `click_trans_id` get the
same answer (the reference answers a repeated Complete with -4; we answer 0, because the payment did
succeed). A new Prepare for an order replaces an abandoned created attempt. Complete with `error < 0`
cancels the attempt and the order and answers -9. Storage failures answer HTTP 500 so Click retries
(unverified). — Click's docs were unreadable. — See `billing/tests/it/unverified.rs`.

### D-39
DECISION (overnight) — The Click checkout link is built from `KUBESEC_CLICK_CHECKOUT_URL_TEMPLATE`
(`{service_id}`, `{merchant_id}`, `{amount}` in soums, `{order_id}`, `{return_url}` URL-encoded);
without it Click checkout answers 503. The Payme link follows the documented GET format:
`{checkout_url}/base64("m=…;ac.order_id=…;a=…;l=uz;c=…")` with standard base64. — The Click payment
page format could not be verified and must not be invented (brief). — Set the template from Click's
docs; replace with code once verified.

## Notifications, community, admin (step 5)

### D-40
DECISION (overnight) — Notifications: one in-app notification per (event, user), made by the worker
consumer `notifications.events` from `user.registered` (welcome), `certificate.issued`, `exam.passed`,
`payment.succeeded` and `payment.refunded`. `kind` is one of `welcome`, `certificate_issued`,
`exam_passed`, `payment_succeeded`, `payment_refunded`; the frontend maps it to a tone. Texts are fixed
Uzbek sentences (no per-locale texts yet); course titles come from catalog at delivery time and are
cleaned to one line. `exam.submitted` (failed attempts) and `subscription.changed` make no
notification: the payment events already cover the change. `thread.replied` (community) makes a
`forum_reply` notification for the thread's author, under the `community` switch. A user without a
profile (it is created by `GET /me`) still gets the in-app notification, but no e-mail. — The design has one Uzbek UI; the spec's event
table lists these consumers. — Add kinds to the `CHECK` list and `domain::Message`.

### D-41
DECISION (overnight) — Preferences: the three keys of the design (`courses`, `reminders`, `community`),
each with `email` and `telegram` switches. Defaults follow the design (courses and reminders on,
community off) and are not stored until the user changes something. `PUT` sets only the keys it
contains; a repeated or unknown key is 422. Account and payment messages are transactional: always
e-mailed, no switch. Telegram switches are stored only; nothing sends Telegram yet. `POST
/me/notifications/read` takes `{ "ids": [...] }` (max 100; other users' ids are ignored) or `{}` for
all, and always answers 204. — Q12 is open; this keeps the design's switches meaningful. — Change
`PrefKey::default_channels` and `NotificationKind::pref_key`.

### D-42
DECISION (overnight) — E-mail: queued in `notifications.emails` in the same transaction as the
notification, with the address copied from the profile (taken from the Keycloak token; the realm has
`verifyEmail: true`). No e-mail for blocked accounts or profiles without an address. The worker's
`email-send` job (every 15 s, 50 per pass) leases rows for 10 minutes with `FOR UPDATE SKIP LOCKED`,
sends plain text with lettre, retries transient failures with the outbox backoff up to 8 attempts,
and gives up at once on permanent (5xx, bad address) failures. Delivery is at-least-once. Sent and
failed rows are deleted after 30 days (`email-purge`, hourly). Without `KUBESEC_SMTP_URL` mail stays
queued and the worker logs a warning; a plain `smtp://` URL without `tls=required` logs a warning
too. — Same pattern as the outbox; minimal PII retention. — Tune in `adapters/db.rs`.

### D-43
DECISION (overnight) — Community: threads have a title (5–200), plain-text body (1–10 000) and one
tag stored without `#` (2–30 of `a-z0-9-`; input `#CKS` becomes `cks`; the frontend adds `#`).
Comments attach to `article:{slug}` (visible article), `doc:{group}/{slug}` (published page) or
`thread:{id}` (visible thread); a thread's replies are its comments and `replies` counts visible
ones. Lists: threads newest first, comments oldest first, both with cursors; events are upcoming
(`from`, default now), soonest first, at most 50. `authorName` is the poster's display name (posting is
public by choice, unlike leaderboards) or `null` without a profile. Posting is limited to 5 threads and
30 comments per user and hour (429), counted in PostgreSQL under a per-user advisory lock. Text is
stored as plain text; the frontend must not render it as HTML. Moderation hides (never deletes)
threads and comments through `CommunityModeration`, used by the admin module. Replying to someone
else's thread emits `thread.replied`. Events have no admin API yet (seeded; managed with SQL). —
Simplest model that matches the design and resists spam. — Limits are constants in `domain.rs`.

### D-44
*Note (2026-12-20, D-115, corrected by D-117):* the two hide routes also admit the realm role
`moderator`, and teachers for comments on the lessons of their classes.
DECISION (overnight) — Admin API: every `/api/v1/admin/*` route needs the realm role `kubesec-admin`
(401 without a token, 403 without the role). The admin module reads and changes other modules only
through admin traits added to their `app` (`AccountsAdmin`, `BillingAdmin`, `CatalogAdmin`,
`AssessmentAdmin`, `CertificatesAdmin`, `CommunityModeration`). Built: overview (users, active
subscriptions, 30-day revenue, `labSessions: null`, 12 months of sign-ups, latest payments as
`recentEvents`), users (filters `q`, `plan`, `status`; `invited` is not supported because invitations
live in Keycloak), block/unblock (block needs a reason; admins cannot block themselves), courses and
course outline in every status with `students` = enrolments, exams with the answer key (served only
here), articles (`views: null`), payments with the real order statuses `pending|paid|cancelled|refunded`
(the design's "failed" is `cancelled`) and totals, read-only settings from configuration (`auditLog`
always on; admin 2FA lives in Keycloak and is not reported), the audit log, certificate revocation
(reason required), and hiding threads and comments. Every mutation writes `admin.audit_log` (how: D-49,
which closed the gap this entry used to describe). Not built, answering 501:
course, exam and article create/edit, and `/admin/labs` (lab orchestrator). No admin host restriction
in the app: restrict the admin host at the ingress. — Secure reads first; editing needs its own design
(drafts, review, slugs). — Each 501 handler is a stub in `crates/admin/src/adapters/http.rs`.

### D-45
DECISION (overnight) — Event contracts (spec §6 "schemas kept in the repo as JSON Schema"): one file
per event type and version, `api/events/<type>.v<version>.schema.json`, JSON Schema draft 2020-12,
generated from the Rust payload types (utoipa) plus a hand-written envelope and `Actor`. The worker
test `event_schemas` fails when a file is stale or missing, when a reference does not resolve, or when
a real envelope's keys differ from the documented ones. Regenerate with
`make event-schemas`. — Same pattern as
`api/openapi.json`; no extra validator dependency. — A breaking payload change needs a new `VERSION`.

### D-46
DECISION (overnight) — `scripts/check-boundaries.sh` checks only shipped code (`crates/*/src` and
`crates/*/migrations`). Integration tests may insert fixture rows into other modules' tables (profiles,
enrolments, orders), which is faster and clearer than driving every module's API in each test. Found
late: the script scanned `tests/` too and had been failing since step 3, because the step checks ran
`cargo fmt`/`clippy` directly instead of `make lint`; CI would have been red. Verified after the
change: no cross-schema SQL in any `src/` or migration, and a planted violation in `src/` is still
caught. — The rule protects runtime module boundaries. — Re-add `tests` to the scanned folders to
make fixtures go through module APIs.

### D-47
DECISION (approved design A) — Only **verified** completions count. `PUT /lessons/{id}/progress`
verifies video and text lessons at once, because nothing better can prove them. A reported lab or quiz
is stored as `completed` with `verified: false` and has no effect: no `lesson.completed` event (so no
points, achievement or certificate), no course progress, no course completion; the learn page shows it
as `pending`. `learning.lesson_progress.verified_by` says who confirmed a completion: `client`, `quiz`,
`lab` (for the future lab checker) or `override`. Everything that confirms a completion goes through
`learning::app::LessonVerification::verify`, which runs in the caller's transaction and is idempotent.
The migration keeps old video and text completions, makes old lab and quiz completions unverified and
reopens the courses they had finished; points and certificates already granted are not taken back.
An admin can complete one lesson of one learner: `POST /admin/users/{id}/lessons/{lessonId}/complete`
with a required reason (1–500 characters). The change and its audit row (`lesson.override`) are in one
transaction; the override has the normal effects (event, points, certificate) but does not appear in
the learner's activity calendar. — A forged request must not earn anything. — When the lab checker
exists, call `verify(…, Verifier::Lab)` from its event; to trust clients again, change
`learning::domain::report_is_proof`.

### D-48
DECISION (overnight) — Lesson quizzes are graded on the server and live in the assessment module:
`assessment.quizzes` (one per lesson, pass mark) shares the question and option tables and the grading
function with exams. `GET /lessons/{id}/quiz` never contains the key. `POST /lessons/{id}/quiz/attempts`
accepts `{ answers: [{ questionId, optionId }] }` only; any other field, a question answered twice, or
a question or option that is not part of the quiz is 422 and stores nothing. Unanswered is wrong, a quiz
without questions is never passed, and a quiz lesson without a quiz is 404. The result says which
answers were right, not what the right option is. Passing verifies the lesson in the same transaction,
so the learner sees it at once and no extra event is needed. At most 10 submissions per learner, quiz
and hour (429), because the per-question result would otherwise make guessing fast; the number is my
choice (`QUIZ_ATTEMPTS_PER_HOUR`). — One grading path, atomic with the completion. — Move the call into
a consumer of a `quiz.passed` event if assessment becomes its own service.

### D-49
DECISION (approved step B) — A change and its audit row are one database transaction. The admin module
opens it (`PgAdmin::change` → `AuditTx`) and passes its connection to the module that owns the data;
every mutating method of an admin trait takes `&mut PgConnection` and never uses its own pool.
`AuditTx::commit` is the only way to commit and it needs the audit entry, so a handler cannot commit a
change without one, and dropping the transaction rolls both back. The schemas stay separate: each
module still runs only its own SQL; only the transaction is shared, which works because all modules use
one database. Tests (`crates/admin/tests/it/atomicity.rs`): a failing audit insert rolls back every
mutation; a connection lost, and a process killed with SIGKILL, between the change and the audit row
leave neither. All three fail when the change runs on its own connection. — No audit row can be lost. —
If a module gets its own database, write the audit entry through that module's outbox instead.

### D-50
DECISION (overnight) — User management. Sign-in, roles and sessions stay in Keycloak; core-api reaches
them through the port `accounts::identity::IdentityAdmin` (Keycloak Admin API, service account of the
confidential client `kubesec-core-api` with only `manage-users` and `view-users`; `view-realm` was added
in D-113 and taken away again in D-114). Without
`KUBESEC_KEYCLOAK_CLIENT_SECRET` these endpoints answer 503 and everything else works.
*Audit:* Keycloak cannot join our database transaction (D-49), so such an action writes its audit row
first, as `pending`, and settles it as `done` or `failed` afterwards; a row that stays `pending` means
the process died in between and somebody has to look. Nothing can happen in Keycloak without a row.
Where our database changes too (a new account), that change and the settling are one transaction.
*Invitations:* `POST /admin/users` creates the account without a password, stores an `invited` profile
and e-mails a link (valid 3 days) to confirm the address and choose a password; admins never see or set
passwords. The first API call with the person's token accepts the invitation and emits
`user.registered`. If the process died after Keycloak created the account, repeating the request
finishes it: an existing account without a profile is taken over. That account may also be somebody who
registered and never opened the site; this is safe because the realm requires a confirmed address and
the link replaces the password. *Block* stays in our database (it works at once, also for tokens already
issued); "end sessions" stops new tokens, so access lasts at most the 5-minute token life. An admin
cannot take away their own admin role. — Follows spec §4.5 (identity is in Keycloak) and D-49. — Another
identity provider is another implementation of the trait.

### D-51
DECISION (overnight) — Course editing. A course is written in small steps, each a request of its own
(draft, modules, lessons, order, status), so the admin wizard can save at any point and nothing is lost
when the browser closes. Unfinished content is allowed until the course is published; publishing needs
at least one lesson, and every lesson must have its content (video length, text blocks, lab steps, quiz
questions). While a course is published, every saved lesson must stay complete and nothing can be
deleted, because learners may be in the middle of it; set it to draft or review first. Slugs are fixed
after the first publication, and the kind of a lesson never changes. Lesson content has one JSON shape
for reading and writing, told apart by `kind`; it replaces the old content as a whole. Quiz questions
are stored by the assessment module and the question count by the catalog, in one transaction. Links in
texts may only be web or e-mail addresses, site paths or anchors (no `javascript:`). There is no
"delete course": a draft that is never published is invisible. Only `kubesec-admin` may edit; the
`content-editor` role exists in Keycloak but has no API rights yet. — Follows the course editor screen
and D-49. — Loosen `LessonContent::missing` or `Course::may_delete` in the catalog module.
*Not built:* video upload (there is no media module), so a video lesson stores only its length.

### D-52
DECISION (overnight) — Exam editing. Same model as courses (D-51): an exam starts as a draft, each
question is saved on its own, and publishing needs at least one question, each with a right option. A
question has 2–8 different options and exactly one right option, given as `correctIndex`. While an exam
is published, texts, hints, settings and the right option can be corrected, but questions and options
are not added or removed, because the score is computed over all questions. The options of a question
keep their ids when their number stays the same, so answers that learners already saved stay valid;
finished attempts are not graded again. Setting an exam back to draft hides it, also from learners in
a running attempt. — An author must be able to fix a wrong key at once. — Change `may_restructure` in
the assessment module to allow more.

### D-53
DECISION (overnight) — Refunds from the admin app work only in sandbox mode
(`KUBESEC_BILLING_SANDBOX=true`). The call to the provider is behind the port
`billing::app::RefundGateway`; its only implementation, `SandboxRefunds`, confirms every refund and
contacts nobody, because I found no documented call with which a merchant starts a refund in Payme's
Merchant API or Click's SHOP API, and protocol fields must not be invented. The server refuses to
start when the sandbox mode is on and Payme checkout points to the production host; Click has no known
test host, so for Click the operator has to take care. Outside the sandbox the endpoint answers 409 and
`refundable` is false: refund in the provider's cabinet, and the webhook (Payme CancelTransaction)
updates the order here.
*Safety:* a `billing.refunds` row is committed before the provider is called, and its id is the
idempotency key of the call. A refused refund ends as `failed` and changes nothing. If the answer is
lost, or the process or database fails after it, the row stays `requested` and the audit row `pending`;
repeating the request sends the same id and finishes the refund. The confirmed refund, the order, the
subscription, the `payment.refunded` event and the audit row are one transaction, through the same code
as a refund reported by a webhook. Only full refunds. — The brief asks for "refund only in sandbox
mode". — Implement `RefundGateway` for Payme or Click when their documentation for it is available, and
choose it in `core-api`'s `admin_state`.

### D-54
DECISION (overnight) — Article editing. The design has an article editor, so articles are part of "every
admin screen" although the brief does not name them. An article starts as a draft; `published` shows it
at once, `scheduled` needs a `publishedAt` in the future, and both need some text. No job flips the
status: readers see a scheduled article when its time has come, and the admin list then reports it as
`published`. The first publication date survives an unpublish, and the slug is fixed once readers could
see the article. The reading time is computed (200 words per minute, my choice). — Reuses the visibility
rule of the public article list. — Change `publication` in the catalog module.

### D-55
DECISION (overnight) — CSV exports. `POST /admin/exports` queues one (payments or accounts, with the
filters of the list) in the same transaction as its audit entry; the worker makes it within seconds and
stores the file in PostgreSQL. No object storage, because MinIO is optional in this setup and a file is
small (about 200 bytes a row; it is built in memory, so millions of rows would need another design). Only
the administrator who asked can see and download it, and it is deleted 24 hours after the request,
because it holds names and e-mails. Cells that start like a formula get a leading apostrophe: users
choose their own names. A worker that dies leaves the export `running`; another one takes it over after
ten minutes, three attempts in all. — "CSV export as a background job" without more detail. — Change
`crates/admin/src/adapters/exports.rs`.

### D-56
DECISION (overnight) — `core-api healthcheck` and `worker healthcheck` ask the running process for
`/readyz` and report the result as exit code. — Compose needs a healthcheck for
`condition: service_healthy`, and the distroless image has no shell, `wget` or `curl`. A second binary or a
bigger base image would only serve this. — Remove the commands and probe from outside, as Kubernetes does.

### D-57
DECISION (overnight) — Live lessons, the foundation. The brief replaces the spec's providers (Cloudflare
Stream, MediaMTX; §4.7) with YouTube and BigBlueButton, chosen per lesson: `live.lectures.provider` is
`youtube` or `bbb`. `LiveProvider` (create, start, end, join, status, recording) replaces
`VideoProvider`, which was shaped after Cloudflare's stream keys and webhooks. `join` covers both
kinds: an embedded player or a page to open, with the teacher as host. No provider is implemented, so a
server without `KUBESEC_LIVE_FAKE=true` refuses to plan lessons (`422`, code `unavailable`).
*Order of things:* planning only writes to our database. The session is created at the provider when the
lesson starts, its id is stored at once, and a repeated start asks for the status first, so a lost
answer does not start it twice. Starts by an administrator follow D-50: a `pending` audit entry before
the call, settled with the change.
*Rights:* teachers plan and run their own lessons, administrators everybody's. Every signed-in user sees
the schedule and may join.
*Not here:* stream keys (they need encrypted storage), webhooks, reminders and the `live.*` events, chat,
questions, recordings in our storage, the link to classes. — "Foundation only (no external calls
tonight)". — Implement `LiveProvider` for a provider and add it in `LiveProviders::from_env`.

### D-58
DECISION (overnight) — The stack of the whole product is in its own repository, `kubesec-deploy`. It takes
the realm and the seed from this repository and adds three development users in a second import file.
`compose.yaml` here stays: it is the infrastructure for working on the backend with `cargo`. — The brief
asks for the new repository; a copy of the realm would drift. — Delete one of the two compose files.

### D-59
DECISION (overnight) — The login pages and e-mails are a custom theme (`apps/auth-theme` in
kubesec-frontend, built with Keycloakify into one JAR). The realm names it (`loginTheme`, `emailTheme`
= `kubesec`), has one locale, `uz`, and the account console is not used: the application opens the
password, one-time-code and e-mail actions itself (`kc_action`). Without the JAR the server logs
"Failed to find LOGIN theme kubesec, using built-in themes" and shows the stock pages (measured with
26.8.2); this is what `compose.yaml` of this repository does, kubesec-deploy mounts the JAR. — The brief:
no identity-server branding anywhere. — Remove the two theme attributes and the locale settings from
the realm file.

### D-60
DECISION (overnight) — Registration signs the user in at once: `verifyEmail` is off in the realm and
"Verify email" is not a default required action. A confirmed e-mail is needed only to open a lab.
The check is in `GET /api/v1/courses/{slug}/labs/{lab_slug}` (403, code `email-unverified`), the only
lab endpoint today; a later endpoint that starts a lab session must call the same port
(`learning::app::ConfirmedEmail`). A token whose `email_verified` claim says "yes" is believed. A
token that says "no" may be older than the confirmation (tokens live 5 minutes), so the identity
server is asked then; confirmed users cost no extra request. `GET /api/v1/me` reports only the claim (`emailVerified`);
screens must not block on it.
— The brief, point 3 and 4; without the second look a user who has just confirmed would wait up to
5 minutes. — Turn `verifyEmail` on again and remove the port.

### D-61
DECISION (overnight) — The verification e-mail is sent by the worker on `user.registered`
(`accounts.verify-email` consumer, idempotent through the inbox), through the identity server
(link valid 24 hours; since D-69 its `send-verify-email` endpoint). `POST
/api/v1/me/email-verification` sends it again: 204 sent, 409 already confirmed, 429 when the last
one is younger than 60 seconds (`accounts.profiles.verification_sent_at`), 503 when the service
client has no secret. The worker now reads `KUBESEC_KEYCLOAK_URL` and
`KUBESEC_KEYCLOAK_CLIENT_SECRET` like core-api; without the secret it sends nothing and logs it. —
With `verifyEmail` off the identity server sends no e-mail itself; the brief asks for one after
registration and for a resend "through core-api". — Remove the consumer and the route.

### D-62
DECISION (overnight) — Staff must give a one-time code, learners may. A realm role `staff` is part of
`teacher`, `content-editor`, `lab-operator`, `support` and `kubesec-admin`; the browser flow
"kubesec browser" requires the code for users with `staff` (and makes them set it up at the first
login) and asks other users only when they have set one up. Before, the admin client had its own
flow; the public login page is one now, so the rule had to follow the user, not the client. —
"staff login still asks for TOTP", with one login page for everybody. — Set `browserFlow` back to
`browser` and remove the six `kubesec …` flows and the role.

### D-63
DECISION (overnight) — The registration form has one field "Ism familiya" (the design); the theme
splits it into first and last name, and the last name is optional in the realm's user profile.
After a password change all other sessions of the user are closed (hidden `logout-sessions=on`),
the screen does not ask. — The design board has one name field and no such checkbox; closing other
sessions is the more secure reading. — Make `lastName` required again in the user-profile component;
remove the hidden field in `UpdatePassword.tsx`.

### D-64
DECISION (overnight) — In kubesec-deploy the public hostname `auth.<domain>` passes only
`/realms/kubesec/*` and `/resources/*` to the identity server. `/admin`, the `master` realm, metrics
and the account pages (`/realms/kubesec/account`) are not reachable there; such addresses redirect to
the web app. The administration console has its own hostname on its own port
(`auth-admin.<domain>:8001`, `KC_HOSTNAME_ADMIN`), bound to 127.0.0.1; in production that hostname
is served only inside the internal network. core-api and worker keep calling the Admin API over the
container network. — The brief: "the admin console must NOT be reachable through the public
hostname (separate admin hostname, internal only)"; a second port is the simplest way to keep the
two apart on one machine. — Remove the path rules of the `auth.` site in `proxy/Caddyfile` and
`KC_HOSTNAME_ADMIN` in `compose.yaml`.

### D-65
DECISION (overnight) — The theme reaches the identity server as a JAR in a named volume: the
one-time service `auth-theme` (an image built from kubesec-frontend, target `auth-theme`) copies it
to the volume mounted at `/opt/keycloak/providers`. — "Build the theme JAR in CI and mount it in
kubesec-deploy"; a bind mount of a build output would need Java, Maven and Node on the machine. —
Mount a JAR file from disk instead and remove the service.

### D-66
DECISION (overnight) — The web app has no sign-in form of its own any more: `/login` and
`/register` go straight to the themed pages (Authorization Code with PKCE; the password grant stays
off on every client). After signing in the user returns to the page that asked for it, else to the
page of the site they came from, else to the dashboard; the landing page and the auth screens do not
count, so a new learner who registers from the landing page opens the dashboard. Settings open the
password and one-time-code pages with `kc_action`; "Faol sessiyalar" is left out until the API has
a session list for learners. The development staff logins get a one-time code from a shared secret
in `.env` (`make totp`), so that "staff login asks for a code" can be tried and tested. — The brief,
points 3, 5 and 6; two forms in a row (ours, then the server's) were the visible seam. —
`returnPath` in `apps/web/lib/sign-in.ts` of kubesec-frontend; `keycloak/dev-users.json` of
kubesec-deploy.

### D-67
(Since D-68 the backend no longer depends on this call; it stays as a harmless extra.)
DECISION (overnight) — The web app calls `GET /api/v1/me` once right after every sign-in
(`onSignIn` of `@kubesec/auth`; errors are logged and do not stop the sign-in). — The profile, and
with it `user.registered` and the verification e-mail, is created at the first request to an
accounts endpoint, and the dashboard calls none: a new learner got no e-mail until they opened
Profile or Settings. Creating profiles in a middleware for every module would cross the module
boundaries. — Remove `onSignIn` in `apps/web/auth.ts` of kubesec-frontend.

### D-68
DECISION (overnight) — The profile is created in the authentication step, for every module:
`accounts::AccountGate` (the `UserGate` of the authenticator, which replaces `BlockedAccountGate`)
reads the caller's profile on every authenticated request and, when there is none yet, a pending
invitation or a changed e-mail, calls the same upsert the accounts endpoints use. The upsert emits
`user.registered` only in the transaction that inserted the row, so concurrent first requests give
one profile, one event and one message (tested with eight parallel first requests). Still one
primary-key read per authenticated request when there is nothing to do, as before. Endpoints that
never read the token (the course list) authenticate nobody and create nothing; endpoints with
optional sign-in (the leaderboard) do when a token is sent. — The backend must not depend on what
a client calls first (follow-up to D-67). — Go back to `BlockedAccountGate` and let the accounts
endpoints create profiles.

### D-69
DECISION (overnight) — The "confirm your e-mail" message (after registration and on resend) uses
the identity server's `PUT /admin/realms/{realm}/users/{id}/send-verify-email` with `client_id`
and `lifespan`; invitations and support resets keep `execute-actions-email`. Tried against
26.8.2: the message gets the confirmation subject ("Emailingizni tasdiqlang — KubeSec.uz") and the
`email-verification` template, the 24-hour lifespan is honoured (link token lifetime 86400 s), no
required action is added to the account, and the link marks the e-mail confirmed after one
"Davom etish". `execute-actions-email` gives every message one subject ("KubeSec.uz hisobingiz"),
which said nothing about its purpose. — Follow-up of step 10. — `send_link` in
`crates/accounts/src/identity.rs`.

## Step 12: classrooms and live lessons (contract)

### D-70
DECISION (overnight) — The step 12 contract is code: the DTOs and `#[utoipa::path]` handlers of
every new route are committed as stubs that answer 501, so `api/openapi.json` (and the frontend's
generated types) come from the same macros that the finished handlers use. A worker branch that
changes `api/openapi.json` is changing the contract and needs the lead. — A hand-written OpenAPI
file would drift from what utoipa generates (nullability, required fields) and break the frontend
at the merge. — Replace a stub's body; nothing to reverse.

### D-71
DECISION (overnight) — An assignment points at a course or a lesson of a course (`target.kind`
`course` | `lesson`), as the step 12 brief says; the design's type picker (Lab/Modul/Imtihon/CTF)
becomes the lesson's own kind (`video`, `text`, `lab`, `quiz`) shown as its badge. Progress counts
verified completions from learning only. — Exams and CTF have no per-class completion source
yet. — Add `TargetKind` values with their completion source.

### D-72
DECISION (overnight) — The class feed holds announcements and new-assignment posts; the page adds
the class's live lessons from `GET /api/v1/live?classId=`. Students do not post in the feed in this
step (the design's composer is shown to teachers). — `live` depends on `classroom` for the
`access = class` check (`classroom::app::ClassroomQueries`); `classroom` depending on `live` would
be a cycle. — A `live.scheduled` event consumed by classroom would put live posts into the feed.

### D-73
DECISION (overnight) — The chat socket is opened with a single-use ticket valid 60 s
(`POST /api/v1/live/{id}/chat/ticket`), not with the access token: tokens stay on the web server
and never appear in a URL. Sending, asking and voting go over the socket; moderation (delete, pin,
mute, question status) is REST with the bearer token and written to `live.moderation_log`. — The
browser has no access token (Auth.js keeps it server-side). — Accept a token in the first frame
instead.

### D-74
DECISION (overnight) — Questions with approval (LiveLesson, LiveStudio and LiveStates boards:
`pending` → `approved` | `answered` | `hidden`, upvotes) and a pinned message are part of the chat
contract. — The boards show them; the brief's "chat" covers the panel with both tabs. — Leave the
routes unused.

### D-75
DECISION (overnight) — A live lesson gets the state `recording_ready` after `ended` (the brief's
"recording available"); `recordingUrl` is set exactly then. — One state field answers "can I watch
the recording" for lists and the admin table. — Fold it back into `ended` plus a URL.

### D-76
DECISION (overnight) — The admin live page shows no cost: YouTube and a self-hosted BigBlueButton
have no per-minute price, and prices are not invented. The board's provider panel (Cloudflare
Stream / MediaMTX) becomes the YouTube channel (connect with OAuth) and the BigBlueButton status,
the providers of the brief. — The design predates the provider choice. — Add a price setting.

### D-77
DECISION (overnight) — Notifications get a `link` (a web path) and the kinds `class_assignment`,
`class_announcement` (switch "courses"), `class_deadline` and `live_starting` (switch
"reminders"). Producers write one outbox event per recipient, so the consumer stays one event, one
user, idempotent by `(source_event_id, user_id)`. — Fan-out in the consumer would need a classroom
port inside notifications and a partial-failure story. — Fan out in the consumer.

### D-78
DECISION (overnight) — `platform::sealer::SecretSealer` seals provider secrets (YouTube refresh
token, stream keys) with a context per row; only the provider adapters store and open them
(`live.provider_accounts`, `live.stream_keys`). The session code asks the provider for the ingest
(`LiveProvider::ingest`). — Secrets stay in one place, behind one trait that Vault Transit can
implement. — Store them in the lesson row.

### D-79
DECISION (overnight) — Google returns from YouTube OAuth to a page of the admin app, which posts
`code` and `state` to `POST /api/v1/admin/live/youtube/callback` with the administrator's token.
— The callback is then authenticated twice (bearer and the state bound to that administrator) and
audited like every admin change. — An unauthenticated core-api callback checked by `state` only.

### D-80
DECISION (overnight) — Classroom reads courses, lessons and completions through two ports in
`classroom::app` (`CourseDirectory`, `Completions`), not through `ClassroomQueries`. `core-api`
implements them in `ports.rs` over catalog's `CatalogQueries` and a new read-only
`LearningQueries::lesson_completions`; the worker has its own two small adapters for the deadline
job (the worker does not depend on `core-api`). — Classroom stays independent of catalog and
learning, and the contract trait is unchanged. — Move the four adapters to one shared crate.

### D-81
DECISION (overnight) — Progress counts a lesson only when learning has a verified completion
(`verified_at`, status `completed`), and its time is `verified_at`, the moment it started to count;
a course is completed when every lesson of its current outline is, at the time of the last one.
A course that has no lessons (or was deleted) is never completed. Late work that is not allowed
(`allowLate = false`) is `overdue`, also after completion. — Reported labs and quizzes must never
reach a teacher's gradebook. — Use `completed_at` for the time.

### D-82
DECISION (overnight) — Wrong join codes are counted per user in Redis
(`<prefix>:classroom:wrong-codes:<user>`, 10 per 10 minutes, `SET NX EX` then `INCR`); at 10 every
attempt gets 429, a correct code included, until the key expires. Right codes are not counted.
Preview and join share the counter. — A brute-forcer must not learn a code by retrying; honest
users with typos are not blocked by other users' attempts. — Limit by IP as well.

### D-83
DECISION (overnight) — Accounts cannot tell another user's realm roles, so any member may be
promoted to co-teacher; the 422 documented on `PUT …/members/{user_id}/role` stays unused. Every
member sees the join code (the design shows it in the student header); it is hidden once it has
expired or the class is archived. Archived classes refuse new assignments, announcements, code
rotation and role changes (409) but still allow edits of name, deadlines and removal. — Matches the
contract's documented responses. — Ask accounts for realm roles and answer 422.

### D-84
DECISION (overnight) — The deadline reminder claims assignments due within 24 hours with
`UPDATE … WHERE id IN (… FOR UPDATE SKIP LOCKED)` and writes the events in the same transaction, so
two workers never send twice; changing a deadline clears `deadline_notified_at`. An assignment
created with a deadline already inside 24 hours is reminded at the next run (every 5 minutes).
Deadlines in the text are shown in Tashkent time (UTC+5). — Once per assignment, no scheduler lock
needed. — Store the reminder per student.

### D-90
DECISION (overnight) — The chat uses one Redis channel, `<prefix>:live:chat`, for every lesson.
Each core-api instance subscribes once (at its first socket) and hands each event to its own
sockets of that lesson. — Subscriptions never change per socket, a lost connection is one
resubscription, and the traffic of a few lessons at a time is small. — Use a channel per lesson,
subscribed while the instance has sockets of it.

### D-91
DECISION (overnight) — Viewers: every instance writes its socket count of a lesson into the hash
`<prefix>:live:viewers:<lesson>` (field = instance, value = count and expiry, 3 ticks), and the
total is the sum of the fields that have not expired (one Lua script, Redis time). Each instance
sends `viewers` on its 5-second tick when the total changed; the same tick raises `peak_viewers`
and adds whole socket-minutes (on air only) to `watch_minutes`. — A crashed instance's sockets
drop out of the count within 15 s without cleanup. — Keep one key per socket with a TTL.

### D-92
DECISION (overnight) — Chat rate limits are sliding windows in Redis sorted sets per user (not per
lesson): 1 message per second and 10 per 30 s checked together in one script, 3 questions per
minute; refused attempts do not count, votes are not limited. — The tabs of one user on other
instances share the limit, and Redis time avoids clock skew between instances. — Fixed windows
with `INCR`.

### D-93
DECISION (overnight) — A mute "for the rest of the lesson" is stored without an end and enforced
so, but sockets are told an end (`muted.until`, `welcome.mutedUntil`): the planned end of the
lesson, or an hour from now when that has passed, because in the contract `null` there means "not
muted". Mute ends are whole seconds. — Changing the message would be a contract change. — Add a
`forever` flag to `muted` (contract change).

### D-94
DECISION (overnight) — Opening the studio (and reading the stream key) creates the lesson's session
at the provider if it has none yet, as going on air does. — The teacher needs the ingest server
before going on air, and YouTube needs the broadcast to exist for a key. Planning still stays in
our database; the provider is fixed from the first studio visit (as after a failed start). —
Create sessions only inside the key window and answer `ingest: null` before it.

### D-95
DECISION (overnight) — Access answers: a signed-out caller who must sign in gets 401, a signed-in
outsider of a `class` lesson 403 (join, chat ticket, history, questions, reminder, recording);
reading the lesson always answers 200 with `viewer.denial`. Sockets check the rule again when they
connect and before every send, ask and vote; a member who left is closed with 4403. Lists hide
`class` lessons from outsiders; the class name is shown to whoever may read the lesson. — 401
tells the page to offer signing in. — Answer 403 for both.

### D-96
DECISION (overnight) — Socket limits: at most 5 sockets of a user in one lesson per instance
(4429; counted per instance, not across instances), frames up to 16 KiB, a socket without frames
for 90 s is closed with 1001, a socket that falls 256 pushes behind is dropped, and the shutdown
signal closes every socket with 1001. — Simple and enough against a runaway tab. — Count sockets
per user in Redis like the viewers.

### D-97
DECISION (overnight) — State changes reach sockets two ways: a teacher's start, end or cancel
publishes `state` at once; changes made elsewhere (admin app, the recording poll, the BigBlueButton
callback) are found by the 5-second tick, which reads the states of the lessons an instance has
sockets for. A cancelled lesson closes its sockets with 4410. — The admin module and the worker
have no chat hub. — Give them a publisher port.

### D-98
DECISION (overnight) — `PgLive` learns class names from `ClassroomQueries` through
`PgLive::with_classroom` (core-api wires `PgClassroom` for the live routes and the admin app);
without it every class is unknown. A teacher may attach only a class they teach (422 `classId`
`not_teacher`), an administrator any class that exists (422 `classId` `unknown`); `access = class`
without a class is 422 `classId` `required`. — The admin port stays `LiveAdmin`, with
`class_names` and `totals` added. — Give the admin module its own classroom port.

### D-99
DECISION (overnight) — The worker's `live-recordings` job (every 60 s, 20 lessons a run) asks the
provider for the recording of lessons that are `ended`, have `record` and ended in the last 7
days, and calls `PgLive::recording_ready`; it runs only when a provider is configured. Chat tickets
are 256 random bits taken with `GETDEL`; they appear in the socket URL and so in access logs,
harmless once used. — A recording that takes longer than a week is not looked for again; the
BigBlueButton callback still marks it. — Poll without a time limit.

### D-100
DECISION (overnight) — Provider secrets are sealed by `platform::sealer::LocalSealer` in this
step: AES-256-GCM (aws-lc-rs) with the key in `KUBESEC_SEALER_KEY` (base64 of 32 bytes), a random
nonce per seal, the context (`live.provider_accounts:youtube`, `live.stream_keys:<lesson id>`) as
associated data, stored as `local:v1:<key id>:<base64url(nonce ‖ ciphertext ‖ tag)>`. The key id
is 8 hex digits of a SHA-256 over the key, so a text sealed with another key is refused with a
clear message. `VaultTransitSealer` documents the Transit `encrypt` / `decrypt` calls
(`associated_data` = context) and answers "not built". — A key outside the database keeps a dump
of the database from opening the secrets, with no new service for development; the text names
its sealer and key so Vault can take over row by row. — Build `VaultTransitSealer` and re-seal
(open with the local key, seal with Vault) in a one-off job. Docs:
developer.hashicorp.com/vault/api-docs/secret/transit.

### D-101
DECISION (overnight) — A YouTube lesson gets its broadcast when the session is created (the
watch link exists in advance) and its own stream (`isReusable` false, `rtmp` ingestion with
RTMPS addresses preferred, `variable` resolution and frame rate), bound at once; the stream key is
sealed in `live.stream_keys`. Broadcast settings: monitor stream off (so `start` is one
`transition` to `live`, which the docs allow only when the bound stream is `active`; otherwise the
teacher gets "start streaming from OBS"), `enableEmbed` true, `enableDvr` true, `recordFromStart`
= the lesson's `record`, auto start / stop off, `latencyPreference` `low` (chat questions),
`selfDeclaredMadeForKids` false, a start in the past moved one minute ahead (the API refuses past
start times). The stream key is replaced only before air: a new stream is bound and the old one
deleted (there is no "new key" call). — The life-of-a-broadcast and resource pages
(developers.google.com/youtube/v3/live/life-of-a-broadcast, …/docs/liveBroadcasts,
…/docs/liveStreams); a per-lesson stream keeps one leaked key from opening other lessons.
— Turn the monitor stream on and add a `testing` step to `start`; share one reusable stream.

### D-102
(Replaced by D-270: every broadcast is `unlisted`, for `public` lessons too.)

DECISION (overnight) — Access maps to YouTube privacy as `public` → `public`, `signed_in` and
`class` → `unlisted`. `private` would hide the broadcast from everyone except Google accounts
invited one by one, which our viewers are not; `unlisted` "is visible to anyone with a link"
(developers.google.com/youtube/v3/live/getting-started). So YouTube itself cannot keep a `class`
or `signed_in` lesson closed: our page checks access before it shows the player, but anyone who
copies the video id can watch on youtube.com. Lessons that must stay closed belong on
BigBlueButton. — The only documented options. — Use `private` for `class` lessons and invite
viewers by Google account (not possible through this API).

### D-103
DECISION (overnight) — Ending a YouTube lesson: a broadcast that went on air is moved to
`complete`; one that never did (`created` / `ready`, i.e. a cancelled lesson) is deleted with its
stream, so it leaves the channel's schedule. The recording is the embedded player of the same
video id (`https://www.youtube.com/embed/<id>`) once the broadcast is `complete` and
`recordingStatus` is `recorded`; joining is that player too (`JoinKind::Embed`) and costs no API
call or quota. — A broadcast's id is its video's id; with `enableDvr` and `recordFromStart` the
playback is available right after the end (liveBroadcasts resource page). — Keep cancelled
broadcasts and transition them to `complete` instead.

### D-104
DECISION (overnight) — `live.stream_keys` has no foreign key to `live.lectures`, and BigBlueButton
settings live in their own table `live.bbb_meetings` keyed by the meeting id. — A provider may be
asked to create a session while the lesson's row is still uncommitted (inside the planning
transaction); a foreign-key check from the adapter's own connection would wait for that
transaction, which waits for the adapter. — Add the foreign key once session creation is known to
run after the commit.

### D-105
DECISION (overnight) — Connecting the YouTube channel asks for the single scope
`https://www.googleapis.com/auth/youtube` with `access_type=offline` and `prompt=consent` (Google
issues a new refresh token only on consent), checks that the scope was granted, reads the
channel with `channels.list?mine=true`, and stores the refresh token sealed; access tokens stay in
memory and are renewed a minute before expiry and after a 401. The redirect URI is derived from
the existing `KUBESEC_ADMIN_URL` (`<admin>/live/youtube/callback`, default
`http://localhost:3001`). Disconnecting revokes the refresh token at Google first (a 400 there
means it no longer works, which is the goal) and then forgets it; reconnecting does not revoke the
old token, because revocation removes every grant of the project for that user, including the new
one. Both are audited as actions outside the database (`live.youtube_connect`,
`live.youtube_disconnect`). — developers.google.com/identity/protocols/oauth2/web-server and
…/oauth2#expiration (a "Testing" consent screen makes refresh tokens expire after 7 days). — Add
a separate `YOUTUBE_REDIRECT_URI`.

### D-106
DECISION (overnight) — BigBlueButton's `create` runs when the lesson starts and again before every
join (it is idempotent), not when the lesson is planned; the adapter's `create` only stores the
meeting's name and `record` in `live.bbb_meetings` and returns our lesson id as the meeting id.
`create` sends `record`, `autoStartRecording` = `record` (a playback exists only if recording was
started), `allowStartStopRecording` true, `logoutURL` `<web>/live/<id>`, and
`meta_bbb-recording-ready-url` `<KUBESEC_PUBLIC_API_URL>/api/v1/live/callbacks/bbb/recording-ready`.
Join links use `role` (MODERATOR for the teacher, VIEWER otherwise; the passwords are deprecated),
`userID`, and the meeting's `createTime`, which makes BigBlueButton refuse the link for a later
instance of the meeting; the API documents no expiry, so links are made per request and never
stored. The checksum is SHA-256 by default (`BBB_CHECKSUM_ALGORITHM` for servers that allow only
another). — A meeting lives in the server's memory and ends 5 minutes after `create` when nobody
joins (`meetingExpireIfNoUserJoinedInMinutes`, docs.bigbluebutton.org/development/api, "create").
— Call `create` at planning time with a long `meetingExpireIfNoUserJoinedInMinutes`.

### D-107
DECISION (overnight) — BigBlueButton status: `isMeetingRunning` true → live, false → created
(false also means "over"; the schedule knows which). The recording-ready callback is verified as
documented: form field `signed_parameters`, a JWT HS256 with the shared secret, claims
`meeting_id` and `record_id`; no expiry is documented, so none is required (a replay only marks
the same recording again). Anything that does not verify is 401; an unknown meeting or a server
without BigBlueButton is 404 (the contract; an unknown meeting became 410 in D-110); when `getRecordings` does not list a published
playback yet the answer is 503, which the docs call transient (the 4.0 sender does not retry,
D-110: the worker poll below catches it). A notice for
a lesson that is not `ended` is accepted (204) and leaves the lesson as it is. The worker also
polls every 5 minutes (`live-recording-poll`): at most 50 lessons with recording on that ended in
the last two days, newest first, through the provider's `recording`; YouTube has no callback, so
this is its only path, at 1 quota unit per waiting lesson and round. — The recording ready
callback section of the API page; the contract's responses; the quota table. — Answer 410 for
unknown meetings (the documented "deleted in the application" code) after a contract change;
change the poll's window, limit or interval in `RecordingPoll::run` and the worker job.

### D-108
DECISION (overnight) — BigBlueButton's XML answers are read with `roxmltree` (0.21), now a direct
dependency of `live`; it was already compiled into core-api through typst (certificates), so the
build and the licence set do not change. — Hand-written XML scanning breaks on entities and
nesting; the getRecordings answer is nested. — Replace it with `quick-xml`, also in the tree.

### D-109
DECISION (overnight) — `LiveProviders::from_env(config, pool, redis)`: YouTube is enabled when
`YOUTUBE_CLIENT_ID` and `YOUTUBE_CLIENT_SECRET` are set and then requires `KUBESEC_SEALER_KEY`;
BigBlueButton when `BBB_URL` and `BBB_SECRET` are set (it stores no secret, so it does not need
the sealer); one value of a pair alone stops the server at start-up; empty settings leave the
provider out, so `GET /live/providers` does not list it. `KUBESEC_LIVE_FAKE=true` still puts the
fake provider in the place of both and overrides real settings (with a warning). The BigBlueButton
callback verifier and the YouTube channel administration travel inside `LiveProviders` (helpers
`bbb_callbacks`, `youtube_account`), so the callback route and the admin state reach them without
new wiring. — One place decides what a server can use. — Let real settings win over the fake.

### D-110
DECISION (overnight, lead, at the merge) — The BigBlueButton recording-ready callback answers 410
(new `ApiError::Gone`, problem type `gone`) when no lesson has the meeting; 404 stays for a server
without BigBlueButton. The contract changed with it (`bbb_recording_ready` lists 410). — The
callback section of the BigBlueButton API page documents 410 as "the meeting was deleted in the
application" and every other code as transient, so a 404 would be retried without end
(docs/providers-notes.md, D-107). — Return `ApiError::not_found("meeting")` again and drop the 410
response from the contract.
Corrected 2026-12-20: the sender in BigBlueButton 4.0 (`post_publish_recording_ready_callback.rb`)
posts once and never retries; it only logs 410 and 404. 410 stays because the docs' table defines it
for exactly this case; the "retried without end" reason was wrong. The worker's recording poll
catches what the callback misses.

### D-111
DECISION (2026-12-20, answer to the step 12 report) — Tests clean up after themselves. `TestDb` holds
a drop guard: when its last clone goes away (also after a failure) the database is dropped `WITH
(FORCE)`, from a thread with its own runtime because `Drop` cannot wait inside the test's runtime.
The first test of each binary drops leftovers: test databases older than two minutes that nobody is
connected to (a run going on now holds its pools' connections), and any older than an hour.
PostgreSQL's data directory, a volume declared by the image, is a tmpfs mount, so the containers
make no volumes. `scripts/test.sh` (`make test`, `make test-integration`, CI) fails the run when a
test database is left and removes both containers with `--volumes`; `make test-clean` does the same
after a plain `cargo test`. `KUBESEC_TEST_KEEP_DB=1` keeps a failed test's database and the
containers. — One full run used to leave 226 databases; the test server's shared memory filled up
twice in step 12. — Remove the guard from `platform::testing::TestDb` and call `cargo test` directly.

### D-112
DECISION (2026-12-20, answer to the step 12 report) — Activity heatmap levels are 0–4 (`ActivityDay.level`):
0 actions, 1–2, 3–5, 6–9, 10 or more; the web draws them in five colours (#161B22, #0E4429,
#006D32, #26A641, #39D353). The first three bands are the old ones; the old top band (6+) is split
at 10. — The product owner's answer gives five colours; the v2.3 boards in the design package show
four blue shades, so the colours follow the answer. — Restore the `_ => 3` arm in
`learning::domain::activity_level` and the 0–3 doc.

### D-113
DECISION (2026-12-20, answer to the step 12 report) — Teachers for the live-lesson form:
`GET /api/v1/admin/teachers?q=&cursor=&limit=` lists accounts with the realm role `teacher` that are
not blocked (`active` and `invited`), newest first, with the search and paging of the user list. The
role holders come from Keycloak on every call (`IdentityAdmin::users_with_role`:
`GET /admin/realms/kubesec/roles/teacher/users`, 500 a page, at most 20 000), and our profiles are
filtered by those ids. Only direct holders count; the realm gives `teacher` through no group or
composite. The service account of `kubesec-core-api` gets the realm-management role `view-realm` for
this, in its roles and in the client's scope. — Roles live only in Keycloak (D-50), so a copy in our
database could go stale; Keycloak's endpoint has no search, so the search runs on our profiles.
Keycloak 26.8.2 checks `auth.roles().requireView(realm)` before it lists a role's users
(`RoleContainerResource.getUsersInRole`); for a realm that means `manage-realm` or `view-realm`
(`RolePermissions.canView`, `RealmPermissions.canViewRealmDefault`). Measured with `make
test-keycloak` against the compose Keycloak: 403 without `view-realm`, the call works with it.
`view-realm` is the read-only one of the two; identity providers still need roles of their own.
Keycloak imports the realm only when it does not exist: a kubesec-deploy stack started before this
change needs `make keycloak-roles` there once (role and scope, measured: the role alone still gives
403), or a fresh import; this repository's compose imports again when the container is recreated. — Remove the route and
`users_with_role`, and `view-realm` from `realm-kubesec.json`; the admin form would need another
source of teachers.
*Replaced by D-114 (2026-12-20):* the list comes from our profiles, `view-realm` and `make
keycloak-roles` are gone.

### D-114
DECISION (2026-12-20, answer to the D-113 report) — Least privilege for core-api: its service account
has only `manage-users` and `view-users` again (realm file: roles and the client's scope), and
kubesec-deploy's `make keycloak-roles` is removed. `GET /api/v1/admin/teachers` reads our database:
`accounts.profiles.roles` holds the roles an administrator can give (`accounts::identity::Role`;
`student` and Keycloak's own roles are left out), `roles_at` the time Keycloak had them. Two writers:
- the per-request gate (`AccountGate`) stores the token's roles when they differ from the stored ones
  and the token was issued (`iat`) after `roles_at`. An older token (another tab, or one issued before
  an administrator's change) never takes roles back; the comparison is also in the upsert, so a
  change that commits in between wins;
- the admin API stores the roles it gives (`PUT /admin/users/{id}/roles`, `POST /admin/users`) in the
  follow-up transaction of its audit entry, as of `clock_timestamp()`, after Keycloak accepted them.
Roles given through a group or a composite count too, as the token carries them (D-113 counted only
direct holders). The route needs no Keycloak at all now (no 503).
— The product owner's answer of 2026-12-20: no extra Keycloak rights for core-api; roles stay
Keycloak's (D-50), this is a copy kept as fresh as the person's tokens.
*Limits:* a role given or taken in the Keycloak console reaches the list with the person's next API
call on a token issued after the change (access tokens live 5 minutes); a teacher who never called
the API and was not created through the admin API is not listed (as in D-113); profiles from before
this change get their roles at the person's next call or the next change in the admin app. Clock
skew between Keycloak and core-api moves the comparison by the skew; the next token corrects it.
Tests: the realm-file guard (CI); `make test-keycloak` asserts that Keycloak refuses the service
account a role's members (403), then runs every Admin API call (accounts) and core-api's admin routes
with the real Keycloak: create with a role, teacher list, detail, roles off and on, invitation,
password link, end sessions, the person's first call (`e2e::admin_routes_work_without_view_realm`).
— Reverse with D-113: `view-realm` back in the realm file (role and scope), `users_with_role`, the
list from Keycloak; then migration `accounts/0004_roles.sql` and the two writers can go.

### D-115
*Corrected by D-117 (2026-12-20): teachers no longer moderate the whole forum.*
DECISION (2026-12-20, follow-up "Community") — Teachers moderate the forum with the
administrators. They use the existing routes: `POST /api/v1/admin/threads/{id}/hide` and
`POST /api/v1/admin/comments/{id}/hide` admit the realm role `teacher` as well as `kubesec-admin`,
through the extractor `Moderator` in `admin/src/adapters/http.rs`. Every other admin route stays
administrator-only (D-44). Hiding is audited as before, under the teacher's id. It still hides
and never deletes, and there is still no route to show again (SQL only, D-43). The `thread.replied`
notification now links to the web app's new thread page, `/community/threads/{id}`
(`Message::ForumReply` carries the thread id). Notifications stored before have no link.
— The owner's brief: "using the existing moderation endpoints for teachers and admins". Teachers
already moderate their lesson chats (D-73). A second pair of routes in the community module would
duplicate the audit path.
— Limits: the role is global. Any teacher can hide any thread or comment, including on articles and
docs pages, not only in their own classes. `support` is not a moderator.
Tests: `teachers_hide_threads_and_comments_too`:
- a teacher hides a reply and a thread (204);
- the audit rows name the teacher;
- `support` gets 403;
- the teacher gets 403 on the audit log.

`forum_replies_follow_the_community_switch` asserts the link. Mutations without the teacher branch
or without the link fail them.
— To reverse: `AdminUser` back in the two handlers. The web app (kubesec-frontend `lib/moderation.ts`)
then shows the controls to administrators only.

### D-116
DECISION (2026-12-20, follow-up "Bootstrap admin, no default password") — A new installation gets
its first administrator from core-api, not from a default password. When
`KUBESEC_BOOTSTRAP_ADMIN_EMAIL` is set (and optionally `KUBESEC_BOOTSTRAP_ADMIN_NAME`), core-api
starts `admin::Bootstrap` in the background. It creates one account in Keycloak:
- the realm role `kubesec-admin`, so also `staff`, and the sign-in flow makes it set up a one-time
  code at the first sign-in (D-62);
- no password;
- the invitation e-mail (`VERIFY_EMAIL` + `UPDATE_PASSWORD`, valid 3 days, as `POST /admin/users`);
- the invited profile with the role, so the admin app lists it at once.

It does nothing when the variable is empty, or when an account that is not blocked has
`kubesec-admin` in `accounts.profiles` (D-114; an invited administrator counts). It never changes
an existing account: if Keycloak has the address already, it logs a warning and stops. Taking such
an account over would give the role to whoever registered the address first.
- **Race safety.** A transaction-scoped PostgreSQL advisory lock (key "ks-boot") is held for the
  whole attempt. A second instance waits, then finds the administrator.
- **Crash safety.** The `admin.bootstrap` audit entry is committed `pending` before the Keycloak
  call (D-50) and names the account as soon as Keycloak answers. A later start finds a `pending`
  entry whose account exists and finishes it: role, profile, invitation. An entry whose account is
  gone is settled `failed`. The one window left: Keycloak created the account but its answer was
  lost. That start's entry stays `user:new`, and the next start finds the address taken and stops
  with the warning.
- **Retries.** An attempt that fails (Keycloak or the database unreachable) is retried 14 times,
  2 s apart and doubling up to a minute (about 10 minutes), because Keycloak may start after
  core-api. A wrong address in the variable stops core-api's start.
- **Audit.** The audit actor is the nil UUID: core-api itself (`admin::bootstrap::SYSTEM_ACTOR`).
  Each outcome writes one log line with the account id; no address, password or token is logged.
- **A failed invitation** is logged as an error and audited `failed`. It is not repeated, because
  the administrator exists now. After Keycloak's SMTP is fixed, "forgot password" on the sign-in page
  sends a link.
— The owner's brief: "no default password … idempotent and race-safe … never changes existing
accounts". The admin module already has the Keycloak port, the accounts admin trait and the audit
intents, so the bootstrap lives there and core-api only wires it.
— Limits:
- An administrator made in the Keycloak console who has never called the API has no profile, so
  it does not count.
- A blocked administrator does not count either: with the variable set, the next start makes a new
  one. That is the way back in when every administrator is blocked.
- The development realm keeps its seeded logins; the variable stays empty there.

Tests (`crates/admin/tests/it/bootstrap.rs`, 11):
- the first start creates one account and one mail;
- a second start, and four parallel starts each with their own pool, create nothing more;
- five instances that start together create one;
- an existing administrator, or an empty variable, means no action;
- a blocked administrator does not count;
- an existing account with the address is left alone;
- Keycloak down, then up;
- a stopped start is finished;
- a failed mail is not repeated;
- without Keycloak nothing is created.

Live (`make test-keycloak`, `e2e::bootstrap_admin_against_keycloak`): the real account has
`kubesec-admin` and `staff`, no credentials, and one mail in Mailpit, and a second start does
nothing. Mutations caught:
- no lock: the together-start test fails 3 of 3;
- no resume: the stopped-start test fails;
- blocked administrators counted: the blocked test fails;
- no existence check: four tests fail.

— To reverse: remove the `BootstrapAdmin::from_env` block in `bins/core-api/src/main.rs`; the
variables then do nothing.

### D-117
DECISION (2026-12-20, correction to D-115) — Forum moderation needs a role of its own, and a
teacher moderates only inside their classes.
- **`moderator`:** a new realm role. Its composite includes `staff`, so its holders sign in with a
  one-time code, as all staff do. In the admin app it is one more role in the user's role editor
  (`accounts::identity::Role::Moderator`). Moderators and administrators hide any thread, reply or
  comment.
- **Teachers** hide only comments on a lesson that is assigned to one of their classes, either the
  lesson itself or its whole course. To count, the teacher must have the `teacher` realm role and
  be a teacher of that class (owner or co-teacher), and the class must not be archived. Teachers
  hide no threads and no replies, and no comments on articles or docs pages.
- **Lesson comments are new:** the comment target `lesson:{id}`, on lessons of published courses
  (community migration `0002`). Lessons had no comments before, so the teacher rule would have had
  nothing to act on. The web app shows them under the lesson, after the previous/next links, as
  the Docs board places its comments.
- **Content inside classes** needed no change. Students do not post in the class feed (D-72), only
  teachers delete announcements, and the lesson's teacher moderates a live lesson's chat (D-73).
- **The rule lives in one place,** `admin/src/adapters/moderation.rs`. It serves the two hide routes
  and a new read, `GET /api/v1/admin/comments/rights?target=…` → `{ hide }`, which any signed-in
  user may call. The web app asks it only for teachers on lesson pages. For moderators and
  administrators it decides from the roles in the session.
- **Answers:** a caller without any of these roles gets 403 before anything is looked up. A
  moderating caller gets 404 for an unknown comment, and a teacher outside the rule gets 403.
- **Audit:** the entry keeps the right used, `details.as` = `administrator` | `moderator` |
  `class-teacher`. Comments also keep what they were on (`details.on`, e.g. `lesson:{id}`).
- **Authors see what was hidden:** `GET /comments` returns the caller's own hidden comments with
  `hidden: true`, and `GET /threads/{id}` returns a hidden thread to its author only, with
  `hidden: true`. Nobody can reply to a hidden thread. Everybody else gets nothing, as before.
  Counts stay the visible ones.

— Why: the owner's correction, "don't give every teacher forum-wide moderation". The classroom
module answers the class question (`ClassroomQueries::teaches_lesson`), and the catalog gives the
lesson's course, so the admin module adds no table.
— Limits:
- Lesson comments can be read by anyone with the API, as article comments can. Writing them needs
  sign-in and a published course, not an enrolment. The lesson page itself is only for enrolled
  learners, so a teacher sees the comments there after enrolling in the course.
- Realms imported before this change do not have the role: runbook, section 8.
- `moderator` does not moderate live chats.

Tests:
- `crates/admin/tests/it/moderation.rs`, the permission matrix: 13 kinds of caller × 7 kinds of
  content, through both hide routes and the rights read. It also checks the audit entries and the
  answers for unknown and invalid targets.
- `community::authors_still_see_what_a_moderator_hid` and the lesson cases of
  `comments_need_a_visible_target`.
- Live, in `make test-keycloak`: an account with only `moderator` has `staff`.

Mutations caught:
- archived classes counted;
- any class member counted;
- a lesson assignment covering its whole course;
- teachers forum-wide (D-115 as it was);
- no `teacher` realm role needed;
- a rights read that ignores classes;
- lists and threads that ignore the viewer.

— To reverse: put `moderator` back to `teacher` in `Caller::from_request_parts`, which gives
D-115's rule. Lesson comments stay until the target and migration `0002` are removed.

### D-118
DECISION (2026-12-20, step 13 bug 3) — Billing is a switch, off by default:
`KUBESEC_BILLING_ENABLED` (core-api and web, `false` unless set).
- **Off:** core-api does not route `POST /api/v1/checkout` or the provider webhooks
  (`/api/v1/webhooks/payme` with its other methods, `/api/v1/webhooks/click/prepare`,
  `/api/v1/webhooks/click/complete`). They answer the fallback 404, the same body as any unknown
  path, even when a provider is configured. Plans, `GET /me/orders` and `GET /me/subscription` stay:
  they only read, the pricing page shows prices, and orders paid earlier stay visible. Admin
  settings report Payme and Click as off. Entitlements are unchanged: with no new paid orders,
  learners keep the plan their paid orders give, which is `free` for everyone on a new install.
- **On:** every route, as before; a provider without settings still answers 503.
- **Web:** the same variable, read on the server at request time (the root layout is dynamic).
  Off: `/checkout` and `/checkout/{order}` are 404, the checkout action refuses without calling the
  API, and the Pro card on the pricing page links to contact instead of checkout.
- The API document keeps every route and lists 404 on checkout.

— Why: the brief, "with billing disabled that route must return 404 and no page may call it",
after core-api logged `POST /api/v1/checkout` → 503 on a stack without payment keys. An unrouted
path cannot be reached by a forgotten caller, and `every_documented_operation_is_routed` still runs
with billing on. The brief names the switch `BILLING_ENABLED`; it got the `KUBESEC_` prefix of the
other billing settings (`KUBESEC_BILLING_SANDBOX`).
— Reverse: set `KUBESEC_BILLING_ENABLED=true` (core-api and web) with a provider's settings; to
drop the switch, mount `billing::router()` unconditionally in `core-api/src/app.rs`.

Tests: `e2e::billing_off_hides_checkout_and_webhooks` (fails with the routes mounted: checkout
answered 503); the routing and Payme tests run with billing on.

### D-119
DECISION (2026-12-20, step 13 contract) — Where the labs live and how their parts talk.
- **Crate `labs`** holds the shared types (template, session, check, events, terminal protocol,
  driver trait, fake driver), the learner routes (mounted by core-api) and the `labs` schema.
  The admin routes live in the admin crate (`crates/admin/src/adapters/labs.rs`), which writes the
  audit rows, and call `labs::app::LabsAdmin`.
- **Three new binaries**, each with its own credentials on the lab cluster: `bins/lab-orchestrator`
  (W1: provisions, runs `setup`, reaper, warm pool, pool status), `bins/lab-checker` (W2: runs check
  runs) and `bins/terminal-gateway` (W3: the terminal socket). core-api and the worker hold no
  lab-cluster credentials; core-api only reads and writes rows and issues terminal tickets.
- **Handoff through the database.** core-api inserts a `queued` session or a `queued` check run and
  publishes a wake-up on Redis (`<prefix>:labs:wake:orchestrator`, `…:wake:checker`; names in
  `labs::keys`); the services claim rows with `SELECT … FOR UPDATE SKIP LOCKED` and also poll, so a
  lost wake-up only delays. Whoever changes a session publishes a `LabNudge` after the commit
  (D-123, D-128).
- **Completion.** When a check run of a `lesson` session reaches `pass_points`, lab-checker calls
  `learning::app::LessonVerification::verify(…, Verifier::Lab)` in the transaction that stores the
  run (D-47, as quizzes do); learning then emits `lesson.completed` and points and certificates
  follow. Playgrounds and test runs never verify anything. The admin override
  (`POST /admin/users/{id}/lessons/{lessonId}/complete`, D-47) is unchanged.

— Why: the brief names the orchestrator, the checker and the gateway as services with their own
credentials; separate processes give each the least privilege it needs (the checker reads and
execs, it cannot create namespaces) and a crash of one does not stop the others. The database is
already the source of truth, so a queue there needs no new infrastructure.
— Reverse: the binaries are thin; one binary with a role argument can run all three, at the cost of
one set of credentials for everything.

### D-120
DECISION (2026-12-20, step 13 contract) — The template format is the brief's YAML plus a few
fields, validated in two steps: `api/lab-template.schema.json` (JSON Schema draft-07, strict:
unknown fields are errors) for shape, then rules the schema cannot state (listed in
`docs/step13-contract.md`), each error with line and column.
- Added fields: `description`, `playground` (a `/play` environment: no tasks, checks or pass
  points), `category`, `access` (`plan`: `free` or `pro`; `warm_pool`: environments kept ready),
  `environment` (`kubernetes_version`, `image`), and per check `title` and `fail_message`.
- `setup` steps are one-key maps: `apply`, `wait` and the service steps as named in the schema;
  `write_file` works for both kinds (for `k8s` it writes into the learner's shell container).
- Placeholders `{name}` in `setup` and `checks` take the seeded values; the platform adds
  `{registry}` (the internal registry mirror, the only one a lab can pull from) and `{session}`
  (8 hex digits of the session id). A placeholder is a bare lower-case name in braces; `{{name}}`
  writes `{name}`; other braces are text (D-128). Seed generators: `{rand:N}`, `{hex:N}`,
  `{int:A-B}`.
- Versions: a row per `(id, version)`. The YAML's `version` must be the number the save gives it
  (1 when created, newest + 1 when saved again), so the stored text and the row agree; the editor
  bumps it. A published version is never edited. Sessions keep the version they started with.

— Why: the brief's example is kept verbatim (it parses, `the_example_of_the_brief_reads`); the
additions are what the designs show (playgrounds, plan badges, check names) or what the seed labs
need (`{registry}`, because egress allows only the mirror). A strict schema catches typos that a
lenient one would silently ignore, which in a check means a lab that cannot be passed.
— Reverse: loosen `additionalProperties` in the schema and drop `deny_unknown_fields` in
`labs::template`; a field removed from the format needs a migration of `labs.templates.spec`.

### D-121
DECISION (2026-12-20, step 13 contract) — Sessions follow the brief's state machine plus an
`error` state, and the limits are checked in the start transaction.
- States: `queued → provisioning → ready ⇄ checking → passed | failed`, `failed → checking`, every
  live state → `stopped`, usable states → `expired`, `queued | provisioning → error`
  (`labs::session::SessionState::can_become`). `error` is a failed provisioning, which is not the
  learner's fault and is not `failed` (checks did not pass). A `passed` session keeps its
  environment until stop or expiry, so the learner can look around; it takes no further check runs.
- Limits (`labs.settings`, NULL meaning the configured default): e-mail verified (403
  `email-unverified`); live sessions per user (409), checked under `pg_advisory_xact_lock` on the
  user, not by a unique index, because administrators may change the number; lab minutes per user
  and UTC day (429), counted from `ready` to the end in `labs.usage`, and `expiresAt` never runs
  past the minutes left; the queue length (503 when full); the kill switch `paused` (503 for new
  sessions; it ends the queued ones with reason `paused`; running sessions go on to their expiry).
- TTL: `ttl_minutes` from `ready`; each extension adds `extend_minutes`, at most `max_extends`
  times, only while usable and while minutes are left.

— Why: without `error`, a cluster failure would look like the learner's failure or be lost. The
advisory lock gives the same guarantee as a unique index while keeping the limit a setting.
— Reverse: drop `error` from the CHECK constraint and `SessionState` and map failed provisioning
to `stopped` with reason `error`.

### D-122
DECISION (2026-12-20, step 13 contract) — Checks grade outcomes only, with the brief's ten types
(`labs::check::CheckSpec`), and every result has the same shape (`CheckResult`: status `passed`,
`failed` or `error`, points, max points, an Uzbek message, duration).
- Points are all or nothing per check; partial credit comes from several checks. A run passes at
  `pass_points`. `error` means the checker could not decide (a timeout, the environment gone): it
  gives 0 points and says so, and does not count as the learner's mistake in the message.
- `answer` values travel with the run request (`CheckRequest.answers`, at most 500 characters);
  they are compared with the seeded value as the check declares (`exact`, `case_insensitive`,
  `regex`).
- `policy` checks pass when `data.lab.deny` is empty over the collected objects.
- `behaviour_probe` creates, connects or resolves from a probe pod (or the machine) as the checker.
- One run at a time per session (unique index); runs per session per minute are limited (429).
- Messages never reveal the expected value; `fail_message` replaces the generic one.

— Why: the brief's core principle; one result shape lets the page, the history and the admin view
share one renderer. All-or-nothing per check keeps a check's meaning simple; authors split a task
into several checks to give partial credit.
— Reverse: add a `score` field to `CheckResult` and let check types return part of their points.

### D-123
DECISION (2026-12-20, step 13 contract) — Session updates reach the browser as server-sent events
(`GET /api/v1/labs/sessions/{id}/events`), not a WebSocket. Every event carries the whole session
(`LabEvent`), so a client renders the newest one and never merges; a reconnect gets a `snapshot`.
Kinds: `snapshot`, `state`, `queue`, `provisioning`, `check_progress`, `check_done`, `extended`,
`expiring` (at 10, 5 and 1 minutes left), `ended` (the stream closes after it). Keep-alive comment
every 15 s. core-api instances learn of changes from a `LabNudge` on the session's Redis channel
and read the session from the database (D-128).

— Why: the updates flow one way; SSE goes through the web server's proxy as plain HTTP with the
bearer token, reconnects by itself, and needs no ticket. The terminal is the only two-way channel.
— Reverse: the same `LabEvent` bodies can be sent as WebSocket text frames.

### D-124
DECISION (2026-12-20, step 13 contract) — The terminal is a WebSocket on terminal-gateway,
opened with a ticket. `POST /api/v1/labs/sessions/{id}/terminal` (core-api, after the access
check) returns `{url, expiresAt}`; the ticket is single use and valid for 60 s, stored in Redis
under `<prefix>:labs:terminal-ticket:<sha256>` with the session, the user and `readOnly`, and taken
with `GETDEL`. Binary frames carry terminal bytes both ways; text frames carry JSON
(`TerminalClientMessage`: `resize`, `ping`; `TerminalServerMessage`: `ready`, `pong`, `closing`).
Close codes: 4401 bad ticket, 4403 not allowed, 4404 no session, 4408 idle timeout, 4409 replaced
(beyond the per-user limit the user's oldest terminal closes, so a reload or a new tab always
works), 4410 session ended, 1001 going away, 1011 error. How fast tickets are issued is limited by
the ticket route (429). Defaults: idle timeout 900 s, 2 terminals per user (admin settings).

— Why: the same ticket pattern as the live chat (D-73), which keeps the bearer token out of URLs;
storing only the hash means a Redis dump holds no usable ticket. Binary frames avoid UTF-8
splitting of terminal output.
— Reverse: tickets can become signed tokens checked without Redis, losing single use.

### D-125
DECISION (2026-12-20, step 13 contract) — One trait, `labs::driver::EnvironmentDriver`, is the
only code that touches a lab cluster or machine: `provision`, `status`, `exec_for_checker`,
`attach_terminal`, `destroy`, plus `list` (for the reaper) and `pools` (capacity). The handle
(`EnvironmentHandle`) is stored in `labs.sessions.environment` and is all another process needs.
`exec_for_checker` runs as the checker (or as the learner by impersonation, or in the sandbox for
`script_test`), never through the learner's shell. `FakeDriver` makes environments in memory:
tests script its answers, its terminal echoes. Sessions on it say `simulated: true`, and a `linux`
lab on a machine without `/dev/kvm` runs on it and says so; isolation is never weakened instead.

— Why: the brief's interface; the trait lets every service and test run without a cluster, and the
`simulated` flag keeps a fake pass from looking real to the learner.
— Reverse: a driver is chosen by `KUBESEC_LABS_DRIVER`; removing the fake removes CI coverage.

### D-126
DECISION (2026-12-20, step 13 contract) — Conservative defaults, not measurements: 1 live
session per user, 90 lab minutes per user per day, 6 check runs per session per minute, a queue of
20, terminal idle timeout 900 s, 2 terminals per user; new sessions not paused. Each is an
environment variable (`KUBESEC_LABS_*`, `KUBESEC_TERMINAL_*`) and an admin setting
(`labs.settings`, which overrides it). Capacity per pool is the orchestrator's (W1) and is
measured before it is raised: `docs/labs-notes.md` gets the method.

— Why: the brief, "don't invent numbers: ship conservative defaults". These keep one learner from
holding more than one environment or a day's worth of host time, and are easy to raise.
— Reverse: set the variables, or change the settings in the admin app.

### D-127
DECISION (2026-12-20, the owner's answers to the step 13 contract questions)
- **`linux` driver: KubeVirt preferred** (a full VM with systemd and journald and its own kernel).
  W2 reads the KubeVirt docs; only a real blocker found there changes the choice, recorded here
  with the pages. VM boot time is measured, and the warm pool (`access.warm_pool`) is sized for it.
- **A passed lab is kept, briefly:** on the pass, `expiresAt` becomes the earlier of itself and now
  plus `PASSED_GRACE_MINUTES` (10). A passed session cannot be extended (409). The page says "Lab
  bajarildi — 10 daqiqadan so'ng yopiladi" and offers the stop button.
- **Seed labs are imported as drafts:** at core-api start, each `labs/*.yaml` whose `(id, version)`
  is missing is inserted as `draft`; an administrator publishes it. An existing row is never
  changed. The dev stack sets `KUBESEC_DEV_AUTOPUBLISH_LABS=true` (default `false`), which imports
  them as `published` instead.
- The brief's "admin override from D-22" is D-47's single-lesson override (with a reason and an
  audit row); it stays as it is.

— Why: the owner's answers. KubeVirt isolates with a separate kernel, which a hardened systemd
container cannot; the short grace frees capacity without cutting the learner off at the moment
of success; publishing stays an administrator's decision outside development.
— Reverse: the grace is one constant (`labs::session::PASSED_GRACE_MINUTES`); the import status
is `LabsConfig::dev_autopublish_labs`; the driver choice is W2's decision entry.

### D-128
DECISION (2026-12-20, step 13, before the workers start) — Additions to the contract that remove
dependencies between workers running in parallel, and one change of owners.
- **`labs::seed`** (draw seeds, fill placeholders, list them): the orchestrator, the checker and
  the validator need the same rules. A placeholder is `{name}` with a bare lower-case name;
  `{{name}}` writes `{name}`; every other brace is text. Manifests (YAML flow maps), Rego and JSON
  are full of braces; a rule that escapes every brace (`{{`, `}}`) would silently turn `}}` in
  nested JSON into `}`.
- **`labs::keys::RedisKeys`**: every Redis name under `KUBESEC_REDIS_PREFIX`, as live does.
- **`labs::events::LabNudge`**: services publish what happened, not the session; core-api reads
  the session from the database and sends the whole `LabEvent`. Only core-api builds the
  browser's view, so the orchestrator and the checker need none of that code.
- **Setup steps**: the orchestrator turns each step into a command and runs it with
  `exec_for_checker` (`ExecTarget::Checker`, `ExecPrincipal::Checker`) under its own credentials:
  as root on the machine (`linux`, W2's driver), in a toolbox with kubectl against the session's
  virtual cluster (`k8s`, W1's driver).
- **Pinned crates**: `kube` 5.3 (`ws`, `runtime`) and `k8s-openapi` 0.29 (`v1_33`, its oldest
  API level, so the client works with any cluster from 1.33), used only by `crates/lab-drivers`
  (`lab_drivers::client(kubeconfig)`). Metrics are written in the Prometheus text format by hand
  (https://prometheus.io/docs/instrumenting/exposition_formats/), so no exporter crate is shared.
- **Owners**: the lab cluster (`make lab-cluster`: kind or k3s, gVisor, a CNI that enforces
  NetworkPolicy, the registry mirror) moves from W1 to W3. It is a prerequisite for W1 and W2, and
  the gateway is the smallest part, so W3 builds the cluster first. Each service's RBAC manifest
  is its owner's.

— Why: three workers start at once; without these, each would wait for another or write its own
copy. — Reverse: each is one module or one row of `docs/step13-contract.md`.

### D-129
DECISION (2026-12-20, step 13 Phase 2, lead) — The development stack (`kubesec-deploy`, `make up`)
runs the labs on the fake driver (`KUBESEC_LABS_DRIVER: fake` for every backend service); the
real drivers run from the host (the tests, `make test-labs`, `cargo run`) against
`make lab-cluster`, with one kubeconfig per service, which `make lab-cluster` now writes for all
three (`lab-orchestrator`, `lab-checker`, `terminal-gateway`.kubeconfig).
- On this machine the real k8s pool cannot run a learner pod (gVisor needs the `cpuset`
  controller, D-135) and KubeVirt does not start (D-147); a stack on the real driver would show
  only `LAB-RUNTIME`.
- The kubeconfigs name `https://127.0.0.1:16443`, which containers cannot reach; the API
  certificate already names `host.containers.internal` (W3), so pointing the stack at the
  cluster is a compose override, not a code change.

— Why: never weaken isolation to make a demo work; the stack still exercises every service, the
queue, the limits, the event stream, the checks' plumbing and the terminal socket end to end.
— Reverse: once the owner has delegated `cpuset` (README, Lab cluster), a compose override that
mounts the three kubeconfigs (server rewritten to `host.containers.internal:16443`), sets
`KUBESEC_LABS_DRIVER=real` and `KUBESEC_LABS_REGISTRY=10.96.100.100:5000`.

### D-130
DECISION (2026-12-20, step 13 W1) — core-api never decides capacity: `POST /labs/sessions` (and
an administrator's test run) inserts the session as `queued` under the limits of D-121 and wakes
lab-orchestrator, which owns the pools and moves it on within one claim (it is woken at once and
also polls). The 201 body is therefore `queued` with `queuePosition`. Limits, in the start
transaction under `pg_advisory_xact_lock(<"labs">, hashtext(user))`:
- **Queue full (503):** queued sessions ≥ `max_queue` + the free places of the kind's healthy pools
  (`labs.pools.capacity` − the kind's live sessions that are past the queue). A session that would
  leave the queue at once does not count against the queue; with no pool known, only `max_queue`
  sessions may wait.
- **Queue position:** 1-based among the queued sessions *of the same kind*, by `(queued_at, id)`.
- **Daily minutes (429):** `labs.usage` of today (UTC) plus today's part of the user's running
  sessions. On the end of a session its time from `ready` to the end is added, split by UTC day.
  Test runs are not counted (D-121: they skip the daily minutes).
- **Extend:** `expiresAt + extend_minutes`, cut to now + the minutes left today; 429 when that cut
  leaves nothing to add. A passed session answers 409 (D-127) and shows `extendsLeft: 0`.

— Why: only the orchestrator knows whether a pool really has room (D-119: core-api holds no
lab-cluster credentials); a capacity guess in core-api would need a way back from `provisioning`
to `queued`, which the state machine does not have. Counting the pools' free places keeps a
`max_queue` of 0 from refusing every start. Positions per kind, because a `linux` session does not
wait for a `k8s` place.
— Reverse: `labs::store::PgLabs::start` is the one place; returning `provisioning` would need the
orchestrator to accept `provisioning` rows without an environment.

### D-131
DECISION (2026-12-20, step 13 W1) — How sessions end, stream and are administered.
- **Ending is one function** (`labs::store::end`), used by core-api (stop, kill switch, admin stop)
  and lab-orchestrator (expiry, errors): it sets the state, reason and `ended_at`, and adds the
  usage. The orchestrator then removes the environment and stamps `destroyed_at` (spare migration
  `0004_orchestrator.sql`, which also stores `expiring_sent`, the last 10/5/1-minute notice, so a
  restart neither repeats nor loses one).
- **Event stream:** one `PSUBSCRIBE <prefix>:labs:session:*` per core-api instance, started with
  the first stream, fanned out through a broadcast channel (1024); each stream keeps its session's
  nudges, reads the session (and the named check run) and sends the whole `LabEvent`. A stream
  that falls behind sends one `state` event with the session as it is now. When the session read
  has ended, the event's kind is `ended` whatever the nudge said, and the stream closes after it.
- **Admin:** `LabsAdmin` is implemented on `LabsState` (the same storage and notifier as the
  learner routes). Its changes commit in the labs module's own transaction, so the admin routes
  write a `pending` audit entry first and settle it `done` or `failed` (as for live lessons). Action
  names follow `docs/step13-contract.md`: `lab.template_test_run`, `lab.session_stop`,
  `lab.settings`. Refusals travel as `ApiError` inside the `anyhow::Error` and keep their status
  (404, 409, 422, 503). User names in the session lists come from the accounts module in the admin
  route. The overview's template figures (median minutes, pass rate over 30 days) are computed in
  the labs module; `courseCode` stays `null` because the catalog has no query from a template id
  to its lessons (contract request).

— Why: a session ended by two services must count its minutes the same way; storing the cleanup
and the last notice in the row makes the orchestrator restartable without memory. One pattern
subscription per instance instead of one per browser keeps Redis connections flat.
— Reverse: drop `0004_orchestrator.sql`'s columns and keep the cleanup state in memory (lost on
restart); subscribe per stream to `RedisKeys::session(id)` instead of the pattern.

### D-132
DECISION (2026-12-20, step 13 W1) — lab-orchestrator works in rounds: woken on
`<prefix>:labs:wake:orchestrator`, else every `KUBESEC_LABS_POLL_SECONDS` (5). One round: store
each driver's pools in `labs.pools`; end usable sessions past `expiresAt` (reason `expired`);
announce 10, 5 and 1 minutes left (the smallest notice that applies, each once, kept in
`expiring_sent`); remove the environments of ended sessions (`destroyed_at`); resume
`provisioning` sessions that have no task (restart, or a pool that answered `NoCapacity`); take
queued sessions oldest first per kind with `FOR UPDATE SKIP LOCKED` while the kind has room (the
healthy pools' capacity less their environments and the sessions about to create one) or a warm
environment of the session's version is ready; keep the warm pools filled.
- **Provisioning** runs in a task per session: `provision` with the session id as the environment
  id (so a retry finds the same environment), `status` until ready (steps from the driver), seeds
  drawn once into `labs.session_seeds` (a resumed session reads them back), `setup`, then `ready`
  with `expiresAt` = now + `ttl_minutes`, cut to the minutes the user has left today (never under
  one minute; test runs get the whole TTL). A failure ends the session in `error` with a code
  (`LAB-PROVISION`, `LAB-SETUP`, `LAB-TIMEOUT`, …), marks the step `failed` and removes the
  environment; logs name the program of a failed setup command, never its arguments or output
  (they may hold seeds).
- **Warm pool:** for each published version with `access.warm_pool` > 0, environments without
  setup (seeds are per session) are made while the kind has room and nobody of that kind is
  queued (learners first). A session that takes one skips the environment and network steps and
  runs its setup on it. Versions no longer published lose theirs.
- **Reaper:** at start and every `KUBESEC_LABS_REAP_SECONDS` (60): every environment a driver
  lists whose id is neither a live session's id, a live session's handle nor a warm environment
  being made or ready is destroyed.
- **Metrics** (`/metrics`, text format 0.0.4 by hand): `kubesec_lab_sessions{state}`,
  `kubesec_lab_queue_length`, `kubesec_lab_provisioning_seconds{kind}` (histogram, 1 s to 600 s),
  `kubesec_lab_environments{pool}`, `kubesec_lab_capacity{pool}`.
- **Configuration:** `KUBESEC_LAB_ORCHESTRATOR_HEALTH_ADDR` (127.0.0.1:8091),
  `KUBESEC_LABS_REGISTRY` (required with `real`; `registry.invalid` on the fake),
  `KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG` (its own credentials, `real` only),
  `KUBESEC_LABS_POLL_SECONDS`, `KUBESEC_LABS_REAP_SECONDS`.

— Why: the brief's orchestrator (queue, warm pool, reaper also at start, capacity per host)
with the database as the only memory, so a crash or a second instance loses nothing: claims are
row locks, notices and cleanup are columns, the environment id is the session id. Learners waiting
in the queue come before warm environments, which only speed up the next start.
— Reverse: each part is one method of `lab_orchestrator::Orchestrator::tick`.

### D-133
DECISION (2026-12-20, step 13 W1) — Setup steps become these commands (D-128), each run with
`exec_for_checker(ExecTarget::Checker, ExecPrincipal::Checker)` after filling placeholders:
`apply` → `kubectl apply -f - [--namespace N]` (manifest on stdin); `wait` → `kubectl wait
<target> --for=<for> --timeout=<s>s [--namespace N]` (120 s by default, 15 s more for the command);
`write_file` → `sh -c 'mkdir -p …; cat > "$1"; chmod "$2" "$1"; chown "$3" "$1"' sh <path> <mode>
<owner>` with the content on stdin (on `k8s` inside `kubectl exec -i --namespace default shell --`,
the learner's shell pod of the vcluster driver); `write_log` → `systemd-cat -t <unit>` and/or an
append to the file, the line on stdin; the service steps → `systemctl <verb> -- <unit>`; `run` →
its argv (60 s by default). Other steps get 60 s.

— Why: seeded values reach the environment only on stdin or as positional arguments, never inside
a shell script's text, so a seed cannot change what a command does; `--` stops a unit name from
being read as an option. `systemd-cat -t` sets the journal's `SYSLOG_IDENTIFIER`, so the entry is
found with `journalctl -t <unit>` (and with `grep` in the file); `journalctl -u` matches the unit
that logged, which is the transient unit of the command — authors should hint at `-t` or the file.
— Reverse: `bins/lab-orchestrator/src/setup.rs` is the only mapping.

### D-134
DECISION (2026-12-20, step 13 W1) — The `vcluster` driver (`crates/lab-drivers/src/vcluster/`)
creates per environment a host namespace `lab-<id>` (label `kubesec.dev/lab-environment=<id>`)
and in it, by server-side apply: RoleBindings for the three services' ClusterRoles (its own for
the user a SelfSubjectReview names), a ResourceQuota (the template's CPU and memory plus a fixed
3 CPU / 2 GiB for the platform's pods; no NodePort or LoadBalancer), a LimitRange (container
defaults the quota needs), a default-deny NetworkPolicy and one for the toolbox (control plane
8443 and host DNS only), the vcluster 0.38.1 chart rendered once (`render.sh` → `chart.json`:
rootless, no PVC, OSS image, `sync.toHost.pods.runtimeClassName: gvisor`, no ClusterRole, the
chart's NetworkPolicies with public egress off and the registry mirror added, Pod Security
`baseline` inside), and a toolbox pod (Pod Security `restricted`, no token, the virtual cluster's
admin kubeconfig from `vc-vcluster`). `status` drives the rest: once the control plane and the
toolbox answer, the toolbox applies the learner's ServiceAccount (cluster-admin of the virtual
cluster only), its token Secret and the shell pod (non-root, no automounted token, exactly the
learner's token at the in-cluster path); `Ready` is the synced shell pod ready.
`exec_for_checker` runs in the toolbox over `pods/exec` (`timeout -s KILL`, output cut at 1 MiB;
`Learner` → `kubectl --as=system:serviceaccount:default:learner`; a probe →
`kubectl run --rm -i` with the labels and no token; `Sandbox` is refused); `attach_terminal` is a
TTY exec into `shell-x-default-x-vcluster`; `destroy` deletes the namespace; `list` reads the
label; `pools` is one pool (`KUBESEC_LABS_K8S_POOL`, capacity `KUBESEC_LABS_K8S_CAPACITY`, 4)
healthy when the API answers and the `gvisor` RuntimeClass exists. Why: one namespace per session
makes every limit, policy and RoleBinding go with one delete; applying a rendered chart keeps helm
out of the services. Docs: docs/labs-notes.md (vcluster, kube-rs, Network policies), read
2026-12-20. — Reverse: the driver module; `render.sh` for another chart version.

### D-135
DECISION (2026-12-20, step 13 W1) — Pod Security: environment namespaces enforce `baseline` and
warn and audit `restricted`, because the learner's own workloads are synced into them and lab
workloads (images running as root) must run, contained by gVisor; the platform's pods there (the
vcluster control plane and its init container, the toolbox) are written to `restricted` and a unit
test checks them; the learner's pods meet `baseline` inside the virtual cluster too. gVisor: no
learner pod ever runs without the `gvisor` RuntimeClass (vcluster sets it on every synced pod; a
shell without it is `LAB-RUNTIME`). Where runsc cannot start a sandbox (this machine: no cpuset
controller for rootless kind), the shell pod stays `PodReadyToStartContainers=False`; after 90 s
the environment fails with `LAB-RUNTIME` and the pool reports unhealthy for 10 minutes, so
sessions wait in the queue rather than fail one by one. Locally, `k8s` labs therefore use the fake
driver until the owner delegates cpuset. Docs: https://kubernetes.io/docs/concepts/security/pod-security-standards/,
https://gvisor.dev/docs/user_guide/compatibility/ (2026-12-20). — Reverse: `restricted`
enforcement would refuse most lab images; revisit with rootless-image templates only.

### D-136
DECISION (2026-12-20, step 13 W1) — Lab-cluster credentials: each service has its own kubeconfig,
`KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG`, `KUBESEC_LAB_CHECKER_KUBECONFIG`,
`KUBESEC_LAB_GATEWAY_KUBECONFIG` (the role's variable, read by `lab_drivers::build("real", role)`
with `KUBESEC_LABS_REGISTRY`; optional `KUBESEC_LABS_SHELL_IMAGE`, `KUBESEC_LABS_TOOLBOX_IMAGE`
(default `{registry}/alpine/k8s:1.36.8`), `KUBESEC_LABS_PROBE_IMAGE`
(`{registry}/library/busybox:1.37`)). The orchestrator's rights are kubesec-deploy
`lab-cluster/rbac/orchestrator.yaml`: cluster-wide only namespaces, RoleBinding create and `bind`
on the three per-namespace ClusterRoles, and `get` on the gvisor RuntimeClass; everything else in
`kubesec-lab-environment`, bound per namespace (it holds the chart's syncer Role, which RBAC
requires to create it); a ValidatingAdmissionPolicy refuses its writes outside labelled `lab-*`
namespaces. The driver retries an apply for 3 s on 403/404/422 while the API server's caches learn
a new namespace and RoleBinding. New crate: `rustls` (already in the tree, now direct) to install
aws-lc-rs as the process provider before the first kube connection, because the workspace enables
both ring and aws-lc-rs and rustls then refuses to choose (the first connection panicked).
Docs: https://kubernetes.io/docs/reference/access-authn-authz/rbac/,
https://kubernetes.io/docs/reference/access-authn-authz/validating-admission-policy/ (2026-12-20).
— Reverse: the driver's configuration and orchestrator.yaml.
### D-140
DECISION (2026-12-20, step 13 W2) — Crates for templates and checks: `saphyr` 0.4 (YAML 1.2 with
a position on every node), `jsonschema` 0.66 without default features (draft-07, every error with
its JSON Pointer, no remote `$ref`), `regex` 1, and for lab-checker only `serde_json_path` 0.7
(RFC 9535 JSONPath) and `regorus` 0.15 (Rego). Facts in `docs/labs-notes.md` ("Template parsing",
"Rego").
— Why: errors need line and column per node, which `serde_yaml` (deprecated) cannot give for
values; saphyr's `MarkedYaml` gives a span per node and rejects duplicate keys. The `jsonschema`
crate reports every error with an instance pointer, which maps back to the node's position. The
check crates stay out of core-api.
— Reverse: the validator is one module (`labs::validate`); another YAML or schema crate replaces
`parse` or `VALIDATOR` there.

### D-141
DECISION (2026-12-20, step 13 W2) — How a template is validated and saved.
- YAML → JSON with a position per JSON Pointer → the schema (embedded at build time,
  `labs::validate::SCHEMA_JSON`) → `LabTemplate` → the contract's rules. Schema errors stop there
  (the rules need a well-formed template); all rule errors come together, sorted by line.
- One YAML document per template; aliases expand within saphyr's 100 000-node budget.
- The version rule of D-120 is enforced on save, not ignored: the YAML's `version` must be the next
  number (1 when created), else 422 at `/version` ("version must be 2"), so the stored text and the
  row always agree. (`TemplateSource` says the version is "ignored and assigned"; D-120 is the
  stricter rule, and the editor bumps it.)
- Placeholders in regular expressions and manifests are filled with sample values before they are
  compiled or parsed, so `{registry}/busybox` in a manifest is checked as YAML once filled.
- Refusals come back from `LabTemplates` as `labs::TemplateRefusal` (not found → 404, id taken or a
  status change the contract forbids → 409); setting the status a version already has is a no-op.
— Why: the editor needs every error at once with its place; the version rule keeps a saved text
honest. — Reverse: drop the `/version` check in `PgLabTemplates::save` and rewrite the YAML's
version instead.

### D-142
DECISION (2026-12-20, step 13 W2) — Resource bounds of a template until pools state their own:
cpu 100m–4, memory 128Mi–8Gi per session (`labs::validate::{MAX_CPU_MILLIS, MIN_MEMORY_MIB,
MAX_MEMORY_MIB}`).
— Why: the contract says "within the pool's limits (W1 gives the limits)", which W1 had not
given when the validator was written; these bounds fit both kinds on the dev machine and the
Ryzen host and refuse obvious mistakes (`cpu: "16"`). — Reverse: change the constants, or read
the pool limits once W1's configuration has them.

### D-143
DECISION (2026-12-20, step 13 W2) — Audit of template changes: `lab.template_save` (target
`lab-template:<id>@<version>`, or `…:new` for a refused create) and `lab.template_status`
(`lab-template:<id>@<version>`), written as a `pending` entry before the change and settled `done`
or `failed` after it. The audit log requires actions of the form `<module>.<word>`, so the
stub's `lab.template.save` could not be stored.
— Why: `LabTemplates` writes in its own transaction (its methods take no connection), so the
entry cannot share the change's transaction; written first and settled after, a crash leaves a
`pending` entry rather than an unaudited change (the pattern of the Keycloak actions).
— Reverse: give `LabTemplates` methods a `&mut PgConnection` (contract request) and commit the
entry with the change through `AuditTx`.

### D-144
DECISION (2026-12-20, step 13 W2) — Wiring: the admin state gets the templates with
`AdminState::with_lab_templates` (absent → 503), not a new `AdminPorts` field, and the seed import
is `app::import_seed_labs(&deps)`, called once in `main.rs` before serving (its failure is logged;
core-api serves anyway). The dev seed lesson `lab-01` gets `logs-find-crash`, also for databases
seeded before (an `UPDATE` of the old placeholder).
— Why: a builder keeps W1's and W2's additions apart in `AdminPorts` and in every test harness;
the import runs before the router so that tests building the router never race with it.
— Reverse: move the field into `AdminPorts`; call the import from `app::router`.

### D-145
DECISION (2026-12-20, step 13 W2) — lab-checker and the check route.
- `POST /labs/sessions/{id}/checks` (core-api, `labs::CheckRuns`): the caller's session only (else
  404); playgrounds and states other than `ready`/`failed` 409; answers only for `answer` checks of
  the template and 1–500 characters (422); runs per session in the last minute against
  `labs.settings.check_runs_per_minute` (NULL: the configured default; 429); then the run is
  inserted `queued` and the session becomes `checking` in one transaction (the session row is
  locked), the checker is woken and a `state` nudge sent after the commit.
- `bins/lab-checker` claims runs with `FOR UPDATE SKIP LOCKED`, woken on Redis and polling every
  5 s; grades the checks in template order, each within 10 s (20 s hard stop), stores the results
  after each (`check_progress`), then points, `passed` (points ≥ `pass_points`; an `error` check
  gives no points but does not fail the run by itself) and the session's state with `check_done`.
  A pass of a lesson session verifies the lesson (`Verifier::Lab`, `Actor::User`, as quizzes do)
  and cuts `expiresAt` to now + 10 min in the same transaction. A gone environment ends the run
  `error` with no points and returns the session to `ready` (or `failed` after a failed run);
  runs left `running` for 30 minutes by a dead checker end the same way.
- Check code lives in the binary, not in `labs`: core-api never compiles regorus or JSONPath.
  Messages are Uzbek, name what is wrong (the unit, the URL, the field's path, the actual status
  code) and never an expected value; an author's `fail_message` replaces them.
- Commands per kind are listed in `docs/labs-notes.md` ("Commands the checker runs").
— Why: the contract's rules; the database stays the queue (D-119). Keeping the run's state
machine in one place (the checker) means core-api only ever moves `ready|failed → checking`.
— Reverse: the checks module can move into `labs` behind a feature if another service needs it.

### D-146
DECISION (2026-12-20, step 13 W2) — Rego through the regorus crate, not the OPA binary: Rego v1
syntax by default, an evaluation time limit of 2 s, minimal features. A module without a `deny`
rule, or one that does not compile, makes the check `error` (the author's fault, not the
learner's); the learner sees only how many violations were found, never the rule's messages.
— Why: no process to ship and start per check, no download to verify, and the evaluation is
bounded in time; the policies of the seed labs are a few lines of Rego v1. Rule messages can
name what the author expected, so they are not shown.
— Reverse: `bins/lab-checker/src/rego.rs` is the only caller; `opa eval` with `--format json`
can replace `deny()`.

### D-147
DECISION (2026-12-20, step 13 W2) — The `linux` driver is KubeVirt (D-127). It cannot run on the
development lab cluster, so linux labs stay on the fake driver here: their sessions are
`simulated`, and `crates/lab-drivers/src/linux/` is not written yet. KubeVirt v1.10.0 was
installed on the cluster (kubesec-deploy `lab-cluster/kubevirt/install.sh`, digests pinned), did
not come up, and was uninstalled in the documented order. Two causes, both measured on this
machine:
1. virt-controller and virt-exportproxy exit with "too many open files" (inotify). The host has
   `fs.inotify.max_user_instances=128`; kind's known-issues page advises 512.
2. virt-handler's init container cannot `chmod o+rw /dev/kvm` inside the rootless kind node: the
   device belongs to the host's root, outside the user namespace. Podman documents that a
   rootless container "cannot have more privileges than the user that launched" it.
   Checked again on the rebuilt cluster without KubeVirt: a privileged pod with `/dev/kvm` as a
   hostPath sees it owned by 65534 (unmapped), and `chmod o+rw /dev/kvm` gives "Operation not
   permitted".

install.sh now detects both and skips with exit 0, so `make lab-cluster` does not fail.
`LAB_KUBEVIRT_FORCE=1` tries anyway.

The design the docs allow, for when the cluster is rootful:
- Machine: a VMI per session from a containerDisk (`quay.io/containerdisks/fedora`, ephemeral)
  with cloud-init NoCloud, the masquerade binding, a NetworkPolicy that denies by default, and
  resources from the template.
- Commands: setup and the checker's commands run as SSH root sessions through the VMI
  `portforward` subresource, with a key only the platform holds (`accessCredentials`), because
  KubeVirt has no exec subresource.
- Terminal: the `console` subresource.
- Warm pool: a `VirtualMachinePool` whose VMs are taken out of it by removing their
  ownerReferences.

VM boot time could not be measured, and no KubeVirt page gives one. The warm pool proposal is
therefore provisional:
- `access.warm_pool: 2` for each published linux template, and 0 for drafts.
- Size it from the measured time to "SSH answers": `ceil(starts per minute at peak × boot
  minutes)`, at least 1.

The checker's rights on the lab cluster are kubesec-deploy `lab-cluster/rbac/checker.yaml`, bound
per session namespace:
- VMIs: `get`, `list`, `watch`; `virtualmachineinstances/portforward`: `get`.
- Pods: `get`, `list`; `pods/exec`: `get`, `create`.
- No writes.

Owner commands to enable it:
- `sudo sysctl -w fs.inotify.max_user_instances=512`, made permanent with a file in
  `/etc/sysctl.d/`.
- Then either a rootful lab cluster (kind with rootful Podman, `sudo` needed), or a host where
  the node runs as real root. After that run `make lab-cluster`, which installs KubeVirt.
- An untested alternative to a rootful node: the host's `/dev/kvm` is already mode 666, so a
  `spec.customizeComponents` JSON patch could drop the `chmod` from virt-handler's init
  container. DaemonSets are patchable
  (https://kubevirt.io/user-guide/cluster_admin/customize_components/). The page warns that the
  feature is "intended for special use cases". This cannot be tried before the inotify limit is
  raised.
— Why: the owner prefers KubeVirt, and the docs show no blocker in KubeVirt itself; the blockers
are the rootless development host. Emulation (`useEmulation`) is documented only for hosts
without hardware virtualization, which this one has, so it was not tried. A systemd container
instead of a VM would weaken the isolation D-127 chose. The rules forbid sudo here.
— Reverse: once KubeVirt is Available on a rootful cluster, write the driver in
`crates/lab-drivers/src/linux/` and its `build` arm, measure boot time, and set `warm_pool` from
it.

### D-148
DECISION (2026-12-20, step 13 W2) — Three changes after running the `k8s` seed labs' checks
against the real lab cluster (`bins/lab-checker/tests/real.rs`, `#[ignore]`):
- Network commands run under `timeout 6` (one second over their own 5 s): `nc`, `nslookup`,
  `wget` and `getent`. Without it, a correct policy that also blocks DNS scored the check
  `error`: the name lookup outlasted the check's 10 s.
- Seed lab images are `{registry}/library/<name>:<tag>`. The mirror does not serve
  `{registry}/busybox:stable` (ImagePullBackOff).
- A probe pod waits 3 s after Ready. kindnet began enforcing NetworkPolicy on a new pod about
  1.7 s after it was Ready; until then its traffic was open. The checker does the wait
  (`sh -c 'sleep 3; exec "$@"' sh <command>`, `PROBE_WAIT`), because the vcluster driver runs a
  probe's command at once (`kubectl run --rm -i`). So no driver needs to handle it.
- logs-find-crash runs its service as `User=nobody` instead of `DynamicUser=yes`. In a systemd
  container (ubi9-init under rootless Podman), `DynamicUser` failed with status 217/USER, and
  `nobody` exists on every distribution the containerdisks project publishes.
  `bins/lab-checker/tests/real_linux.rs` (`#[ignore]`) runs the lab's setup and checks on that
  container, since KubeVirt cannot run here (D-147). It covers the journal entry the learner
  reads, a wrong solution (40), and two right ones (100); each check takes about 0.1 s.
  It needs free inotify instances: once, with 121 of the host's 128 in use, systemd could not
  start and the container exited with status 255.

Until W1's driver is merged, the stand-in plays the session on the lab cluster: the lab's
namespace becomes `w2-<n>-team-a`, commands run with the host's `kubectl`, and probes are busybox
pods.
- Results: both labs pass, a right solution and a wrong one each.
- Timing: a `kubectl get` check takes about 60 ms; a probe check takes 3.7 s, and 9.7 s when the
  connection is blocked, under the 20 s stop.
— Why: each change fixes a result that was wrong on the real cluster: an `error`, a failed pull,
or a false pass.
— Reverse: `GUARD_SECONDS` in `bins/lab-checker/src/grade.rs`; the image paths and the unit's
user in `labs/*.yaml`.

### D-149
DECISION (2026-12-20, step 13 W2) — Ending a check run is guarded by its state, after a review of
`bins/lab-checker/src/run.rs`:
- `finish`, `fail` and storing a result change the run only while it is `running` (or, for
  `fail`, `queued`). When the run was already ended elsewhere, nothing else changes: not the
  session, the lesson, the metrics or the nudges.
- `recover` ends stale runs in one `UPDATE … RETURNING`, so two checkers never both end one.
- Stored answers are decoded inside the run, so a bad value ends the run (`LAB-CHK-FAILED`)
  instead of leaving it `running` for 30 minutes. A failed `fail` is tried once more.
- The route maps a breach of `check_runs_one_open_idx` to 409.
- A script test's hard stop includes its cases' own time limits.
- The per-minute limit stays per session (`LabsConfig::check_runs_per_minute`, "per session per
  minute").
— Why: with two checkers, a slow run could otherwise be ended by `recover`, and then finished
later onto a newer run's session. That would apply the old verdict, and verify a lesson on a pass.
— Reverse: the `state` conditions in `run.rs`.
### D-154
DECISION (2026-12-20, step 13 W3) — The terminal ticket route (`POST
/api/v1/labs/sessions/{id}/terminal`, D-124) issues a ticket only to the session's owner or an
administrator, only while the session is usable, and at most 10 per user per minute.
- Who: the owner gets a read-write ticket; an administrator gets a read-only one for anyone's
  session and a read-write one for their own (a test run). Anybody else gets 404, as for every
  session route; a session that is not usable (`queued`, `provisioning` or ended) gets 409.
- The ticket: 32 random bytes from the thread RNG (`rand::random`), hex in the URL
  (`{KUBESEC_TERMINAL_PUBLIC_URL}/terminal/v1/sessions/{id}?ticket=…`); Redis holds the
  `TicketClaims` JSON for 60 s under the SHA-256 of the ticket (`RedisKeys::terminal_ticket`), so
  a Redis dump holds no usable ticket.
- Rate: a fixed window per user and minute (`INCR` and `EXPIRE` 120 s on
  `<prefix>:labs:terminal-rate:<user>:<minute>`); only tickets about to be issued count, so a page
  that asks too early (409) does not use up the learner's minute. 10 per minute
  (`labs::TICKETS_PER_MINUTE`): opening the lab page, a reload, a second tab and a few reconnects
  after network loss fit; a script that hammers the route does not.

— Why: the brief's "short-lived single-use token issued by core-api after the access check" and
D-124; the number is a conservative start like D-126, not a measurement. A fixed window is two
Redis commands and is precise enough for a limit this coarse.
— Reverse: the constant; or a setting in `labs.settings` (a contract change) if administrators
need to change it.

### D-155
DECISION (2026-12-20, step 13 W3) — terminal-gateway is its own binary (`bins/terminal-gateway`)
serving the socket, `/healthz`, `/readyz` and `/metrics` on one address (`KUBESEC_TERMINAL_ADDR`,
default `127.0.0.1:8090`), with the checks in this order before anything is attached:
1. the `Origin` header is one of `KUBESEC_CORS_ALLOWED_ORIGINS` or the public web URL, else 403
   before the upgrade (a missing `Origin` is refused too; the ticket is not taken);
2. after the upgrade the ticket must be 64 hex digits and its claims are taken with `GETDEL`
   (unknown, used or past `expiresAt`: 4401); claims of another session: 4403;
3. the session in `labs.sessions`: missing 4404, ended 4410, not yet usable 4403; its
   `environment` handle and kind pick the driver from `lab_drivers::build(driver, Role::Gateway)`
   (a driver that says `Gone` on attach: 4410; any other failure: 1011);
4. the idle timeout and terminals per user come from `labs.settings` (NULL: the defaults), read at
   every open, so an administrator's change applies to the next terminal.
Then `ready`, and bytes: browser binary frames go to the shell (dropped when `readOnly`), shell
output goes out as binary frames of at most 16 KiB; `resize` outside 10–500 × 5–200 and unknown
text frames are ignored; `ping` gets `pong`. Shell output and keystrokes each run in their own
task with a bounded queue, so a slow shell never stops the other direction; a browser that sends
more than 256 frames ahead of the shell is closed (1011). Frames from the browser are at most
64 KiB (axum's default is 64 MB). A shell that exits closes the socket with 1000; the session goes
on (D-124). On SIGTERM every terminal gets `closing` (`shutdown`) and 1001.
`/metrics`: `kubesec_lab_terminals` (gauge, this instance), Prometheus text by hand (D-128).

— Why: the brief and D-124; the Origin check is the same as the live chat's (D-73), since a
WebSocket is not covered by CORS. The axum facts relied on (pings answered automatically, the
close handshake, the size limits) are in `docs/labs-notes.md` (Terminal).
— Reverse: the route can be mounted in core-api instead; the gateway then shares core-api's
credentials, which D-119 avoids.

### D-156
DECISION (2026-12-20, step 13 W3) — The per-user terminal limit holds across gateway instances
through Redis: each open terminal is a member of `<prefix>:labs:terminals:<user>` (a sorted set
scored by when it opened) and owns a liveness key `<prefix>:labs:terminal-live:<id>` that its
instance renews every 20 s (expires after three missed renewals). One Lua script adds the new
terminal, drops members whose liveness key is gone (an instance that died), and removes the
oldest beyond the limit; their ids are published on `<prefix>:labs:terminal-evict`, and the
instance holding each closes it with 4409. So a reload or a new tab always works and the oldest
terminal goes, as D-124 says.

— Why: a per-instance count would let a user open the limit on every instance; the liveness key
keeps a crashed instance's terminals from counting forever. The script touches the liveness keys
by name (not through `KEYS`), which a standalone Redis allows; a Redis Cluster would need the
names in one hash slot (`{user}` tags).
— Reverse: drop `admit` from `socket::serve`; the limit is then per instance.

### D-157
DECISION (2026-12-20, step 13 W3) — Idle and ended terminals:
- Idle: only browser binary frames (keystrokes, pastes, also an administrator's dropped ones) count
  as input; `ping` and `resize` do not. 30 s before the timeout (at most half of it) the gateway
  sends `closing` (`idle`, `inSeconds`); new input cancels it; at the timeout it closes with 4408.
- Ended: the gateway subscribes once per instance to every session's channel (`PSUBSCRIBE
  <prefix>:labs:session:*`) and closes a session's terminals with `closing` (`session_ended`, 0)
  and 4410 on an `ended` nudge, or on a `state` nudge after reading the session from the database.
  Every terminal also reads its session's state at each 20 s heartbeat, so a lost nudge delays the
  close by at most 20 s.

— Why: D-124's close codes, and D-123's rule that a nudge may be lost and the database decides. One
pattern subscription per instance instead of one per terminal keeps Redis connections constant.
— Reverse: the warning time and the heartbeat are `Settings::idle_warning` and
`Settings::heartbeat`.

### D-150
DECISION (2026-12-20, step 13 W3) — The development lab cluster is kind on rootless Podman, one
node, made by `make lab-cluster` in kubesec-deploy, with kind's own CNI (kindnet).
- kind v0.33.0 with `kindest/node:v1.36.4@sha256:099e0493…` (a node image its release lists, pinned
  by digest as the release requires). Kubernetes 1.36 rather than kind's default 1.37: KubeVirt
  1.9 supports 1.34–1.36 and 1.10 is built against 1.36, vcluster supports 1.36 from 0.35, and
  `k8s-openapi` is pinned at the 1.33 API level (D-128).
- kindnet enforces NetworkPolicy, ingress and egress, through kube-network-policies (kind v0.24.0
  and later); measured on this cluster, so no second CNI is installed.
- The scripts call `podman` from PATH and refuse the user's default storage; kind's node gets
  `pids_limit = 65536` through `CONTAINERS_CONF_OVERRIDE` (kind's rootless page), and nothing else
  of Podman's configuration changes. The API server listens on 127.0.0.1:16443 and its certificate
  also names `host.containers.internal`, for services in containers.
- Tools (kind, kubectl, gVisor) go to `.work/tools/<name>/<version>`, each checked against its
  release's published checksum and the one pinned in `lab-cluster/versions.env`.
- Idempotent: a second run creates nothing and re-applies the manifests (4 s here; the first run
  56 s). The admin kubeconfig `.work/lab-cluster/kubeconfig` (mode 600) is written last, by a
  rename, so others can wait for the file. `make lab-cluster-verify` checks it (below).

Pages: https://kind.sigs.k8s.io/docs/user/rootless/, https://kind.sigs.k8s.io/docs/user/configuration/,
https://github.com/kubernetes-sigs/kind/releases/tag/v0.33.0, https://kindnet.sigs.k8s.io/docs/user/network-policies/,
https://github.com/kubevirt/sig-release/blob/main/releases/k8s-support-matrix.md (docs/labs-notes.md).

— Why: kind has a documented rootless Podman provider and pinned node images; k3s's rootless mode
and k3d are Docker-first and experimental on Podman. One node is enough for development; the
production pool is a bare-metal host with its own setup. kindnet's policy support makes Calico
unnecessary here.
— Reverse: the versions are one file; a multi-node or Calico cluster is a change to the generated
`kind.yaml` (`networking.disableDefaultCNI`, more `nodes`).

### D-151
DECISION (2026-12-20, step 13 W3) — gVisor on the lab cluster: the release tarball's `runsc`, its
containerd shim and `gvisor-bin/` are mounted read-only into the node; containerd gets the runtime
`runsc` (`io.containerd.runsc.v1`, shim options in `/etc/containerd/runsc.toml`:
`systemd-cgroup = "true"`, `platform = "systrap"`); the RuntimeClass `gvisor` has `handler: runsc`.
- On this machine, pods with `runtimeClassName: gvisor` do not start: runsc requires the `cpuset`
  cgroup controller, and systemd delegates only `cpu io memory pids` to the user. `runsc do` in the
  node works, so only the delegation is missing. The owner's commands are in kubesec-deploy's
  README (Lab cluster): `Delegate=cpu cpuset io memory pids` in
  `/etc/systemd/system/user@.service.d/delegate.conf`, `systemctl daemon-reload`, log in again,
  `make lab-cluster-down lab-cluster lab-cluster-verify`.
- Not done instead: `runsc --ignore-cgroups` (the sandbox would run outside the pod's cgroup, with
  no memory, CPU or process limit) and learner pods under runc. Until the delegation, `k8s` learner
  pods cannot run on this machine's cluster; tests use the fake driver (D-125).
- systrap, not the KVM platform: it needs no device and leaves `/dev/kvm` to KubeVirt.

Pages: https://gvisor.dev/docs/user_guide/install/, https://gvisor.dev/docs/user_guide/containerd/quick_start/,
https://gvisor.dev/docs/user_guide/containerd/configuration/, https://gvisor.dev/docs/user_guide/systemd/,
https://rootlesscontaine.rs/getting-started/common/cgroup2/.

— Why: the brief's isolation (gVisor, ResourceQuota, LimitRange) is not weakened to make a
development cluster run; the fix is one system setting that the owner makes once.
— Reverse: none needed once `cpuset` is delegated; another platform is one line of `runsc.toml`.

### D-152
DECISION (2026-12-20, step 13 W3) — The registry mirror that labs reach as `{registry}` is a
pull-through cache of Docker Hub inside the lab cluster: CNCF distribution (`registry:3`, pinned by
digest) in namespace `kubesec-lab-registry` (Pod Security `restricted`: uid 65532, no privilege
escalation, all capabilities dropped, read-only root, no service-account token), a 20 Gi volume,
and a Service at the fixed ClusterIP `10.96.100.100`, port 5000.
- `KUBESEC_LABS_REGISTRY=10.96.100.100:5000`; labs name images `{registry}/library/<image>:<tag>`.
- The node's containerd reads `certs.d/10.96.100.100:5000/hosts.toml` (plain HTTP inside the
  cluster) and `certs.d/docker.io/hosts.toml` (the mirror first, Docker Hub as the fallback); the
  directory is mounted read-only and containerd needs no restart for changes.
- A lab's NetworkPolicy opens it by allowing egress to the pods
  `app.kubernetes.io/name=lab-registry` in namespace `kubesec-lab-registry`, TCP 5000 (verified:
  closed under default-deny, open with that rule).

— Why: an address, not a name: the node's containerd resolves no cluster names and pods in a
virtual cluster use the virtual cluster's DNS, but a ClusterIP works for both, and a policy can
select the registry's pods. In the cluster rather than a Podman container next to it: it is
created and deleted with the cluster, and its pod falls under the same policies. One upstream per
instance (distribution's limit): Docker Hub, where the seed labs' images are.
— Reverse: production sets its own mirror in `KUBESEC_LABS_REGISTRY`; another upstream is another
Deployment and `certs.d` entry.

### D-153
DECISION (2026-12-20, step 13 W3) — The lab services' identities on the lab cluster: each owner's
`lab-cluster/rbac/<service>.yaml` is applied by `make lab-cluster`; the services run outside the
cluster with a kubeconfig made from a TokenRequest for their ServiceAccount (168 h, renewed at every
`make lab-cluster`; for the gateway `.work/lab-cluster/terminal-gateway.kubeconfig`, mode 600, by
`sa_kubeconfig` in `lab-cluster/lib.sh`, which W1 and W2 can call for theirs). The ServiceAccounts
live in `kubesec-lab-system` (Pod Security `restricted`) with `automountServiceAccountToken: false`.
`make lab-cluster` calls `lab-cluster/kubevirt/install.sh` (W2) when it exists, with `KUBECONFIG`
and `LAB_KVM=1` when `/dev/kvm` exists; `/dev/kvm` is mounted into the node explicitly.

— Why: D-119's one identity per service; short-lived tokens instead of the legacy secret tokens;
no token inside the cluster that a pod could mount.
— Reverse: `LAB_TOKEN_HOURS`; services in the cluster would mount a projected token instead.

### D-158
DECISION (2026-12-20, step 13 W3) — terminal-gateway's rights on the lab cluster
(`lab-cluster/rbac/gateway.yaml`): a ClusterRole `kubesec-lab-gateway` that is bound nowhere
cluster-wide; lab-orchestrator binds it with a RoleBinding in each session namespace it creates
(and the binding goes with the namespace). Rules: `pods` get; `pods/exec` get and create (a
WebSocket exec is a GET, and from Kubernetes 1.35 `AuthorizePodWebsocketUpgradeCreatePermission`
also checks create); KubeVirt `virtualmachineinstances` get and
`subresources.kubevirt.io` `virtualmachineinstances/console` get (KubeVirt's sample role). No
attach, port-forward, VNC, logs, secrets, list or writes.
- Verified with SubjectAccessReviews (`make lab-cluster-verify`, rbac): yes for exec, pod get, VMI
  get and console in a bound namespace; no for exec in `kube-system` and the registry, attach,
  list, secrets, pod create and VNC.
- lab-orchestrator needs `bind` on `clusterroles` `kubesec-lab-gateway` (resourceNames) in its own
  role to create that binding (RBAC's escalation check); that is W1's `orchestrator.yaml`.
- If the `linux` driver attaches by SSH through port-forward rather than the serial console, the
  console rule becomes `virtualmachineinstances/portforward` update.

Pages: https://kubernetes.io/docs/reference/command-line-tools-reference/feature-gates/,
https://kubevirt.io/user-guide/user_workloads/accessing_virtual_machines/.

— Why: the brief's "no access to anything outside the session": a stolen gateway token reaches only
live sessions' shells, never the platform's namespaces.
— Reverse: a ClusterRoleBinding would remove the orchestrator's step at the price of exec into
every pod of the cluster.

### D-160
DECISION (2026-12-20, step 13 Phase 2, lead) — The proxy's `terminal.<domain>` host passes only
`/terminal/v1/sessions/*` to terminal-gateway; everything else there is a 404 from the proxy.
terminal-gateway serves its `/metrics` on the same port as the socket (W3), and core-api has no
public metrics.

— Why: metrics name sessions and counts; browsers need only the socket. `make check` asks for
`terminal.<domain>/metrics` and expects 404.
— Reverse: a separate metrics listener in terminal-gateway (as the orchestrator and the checker
have) would let the proxy pass the whole host.

### D-161
DECISION (2026-12-20, step 13 Phase 2, lead) — `make test-labs` runs the three ignored
real-cluster suites in order: the k8s seed labs' checks (`lab-checker --test real`), the linux
lab on a real systemd (`--test real_linux`), the vcluster driver (`lab-drivers --test
vcluster_real`). On a host where gVisor cannot start, the driver's learner-shell test fails (it
reports `LAB-RUNTIME` and the unhealthy pool); it is not skipped.

— Why: a green `make test-labs` must mean learner shells really start under gVisor; a skip would
hide the one thing that blocks real k8s labs here.
— Reverse: an environment switch that skips the gVisor test, if a CI host without gVisor ever
runs the target.

### D-162
DECISION (2026-12-20, step 13 Phase 2, lead) — The learner's network position is tested without
gVisor (`vcluster_real::a_learners_pod_reaches_its_own_cluster_and_nothing_else`): a busybox probe
under runc, created by the test with the admin kubeconfig in a real session namespace, carries a
copy of that namespace's `vc-work-vcluster` policy (read from the cluster) on its own label, next
to the driver's `kubesec-default-deny`. A second session is the "other session". Controls: its
own virtual cluster's API (8443) and the registry mirror (5000) must be open.
- NetworkPolicy selects pods by label, not by runtime, so the probe stands where a learner's
  synced pod stands. It does not carry vcluster's own label, because vcluster's syncer owns host
  pods that carry it.
- Credentials: the learner principal (admin of the virtual cluster only) must not see the
  toolbox or its secret `vc-vcluster`; the services' own tokens never enter the cluster (D-136,
  W3's kubeconfigs).

— Why: the brief's security tests, on this host, without waiting for gVisor.
— Reverse: once gVisor runs, the same targets from the learner's real shell through
`attach_terminal`.

### D-163
DECISION (2026-12-20, step 13 Phase 2, lead) — Not in this step: a machine-readable code in the
labs' problem responses. Today a refused start is 503 for both "paused" and "queue full" and 409
for both "a live session" and (extend) "passed / no extensions left"; the web app shows one text
per status, and already uses an API code when one comes (frontend D-W4.5). Proposed codes: `lab-paused`, `lab-queue-full`, `lab-live-session`,
`lab-passed`, `lab-no-extends`, as a `code` member of the problem body (RFC 9457 allows extension
members).

— Why: it changes `platform::error::ApiError`, which every module and both apps share; that is a
contract change of its own, not a merge fix.
— Reverse: n/a (a follow-up; the owner decides).

### D-164
DECISION (2026-12-20, step 13 Phase 2, lead) — Each orchestrator round deletes the rows of
`labs.pools` that no driver reported in that round, except the rows of a kind whose driver did not
answer (those stay, marked unhealthy, as before). All replicas of lab-orchestrator therefore run the
same drivers (one `KUBESEC_LABS_DRIVER` per deployment), which `expire` and `destroy_ended` already
assume: they reach the driver of every ended session's kind.

— Why: found on the real stack after `0526d10` renamed the fakes' pool `fake-pool` to `fake-k8s`
and `fake-linux`: the old row stayed "healthy" with capacity 10, so core-api's queue-full limit
(D-130), the admin overview and `kubesec_lab_capacity` counted a pool that no longer exists. The
same happens in production when a pool is renamed or a driver removed. Provisioning was not
affected (it asks the drivers). Test: `a_pool_no_driver_reports_is_forgotten` fails without the
change.
— Reverse: delete rows by age instead (`seen_at` older than a few minutes) if replicas ever run
different drivers; the queue limit then counts a removed pool for those minutes.

### D-165
DECISION (2026-12-20, step 13 follow-up, owner's answer to D-163) — A refused lab request carries a
lab-specific code in the problem's existing `code` member, and the problem's `type` ends in the same
code. `platform::error::ApiError::with_code` (variant `Coded`) gives any error a code of its own;
the status, title, detail and headers stay the inner error's, so clients that only read the status
work as before. The codes are kebab-case like every other problem code (`email-unverified`,
`plan-required`), so the owner's examples are spelled:

| Owner's example | Code | Status | Where |
| --- | --- | --- | --- |
| EMAIL_NOT_VERIFIED | `email-unverified` (existing) | 403 | start |
| LAB_ACTIVE_EXISTS | `lab-active-exists` | 409 | start, admin test run |
| LAB_DAILY_LIMIT | `lab-daily-limit` | 429 | start, extend |
| LAB_QUEUE_FULL | `lab-queue-full` | 503 | start, admin test run |
| LAB_PAUSED | `lab-paused` | 503 | start, admin test run |
| LAB_TEMPLATE_UNPUBLISHED | `lab-template-unpublished` | 404 | start: the id exists, no version is published |
| — | `lab-lesson-required`, `lab-lesson-mismatch` | 422 | start |
| — | `lab-passed`, `lab-no-extensions` | 409 | extend; `lab-passed` also checks |
| — | `lab-not-usable` | 409 | extend, checks, terminal ticket |
| — | `lab-no-checks`, `lab-check-running` | 409 | checks |
| — | `lab-check-rate-limit`, `lab-terminal-rate-limit` | 429 | checks, terminal ticket |
| — | `lab-template-exists`, `lab-template-transition` | 409 | admin templates |
| LAB_RUNTIME | `LAB-RUNTIME` (session `errorCode`) | — | not a refusal, see below |

`labs::codes::LabProblemCode` lists the refusal codes and `labs::codes::LabErrorCode` the session's
`errorCode` values (`LAB-RUNTIME`, `LAB-PROVISION`, …); both are schemas in the API document, so the
apps' generated types name every value and their message tables (`Record<code, text>`) stop
compiling when a code is added without a text. Drivers and the orchestrator now pass a
`LabErrorCode`, not a string (`DriverError::Failed`, `EnvironmentStatus::Failed`). A 404 for an
unknown template, lesson or enrollment keeps `not-found`; 402 keeps `plan-required`.

LAB_RUNTIME stays a session code: when the lab runtime is broken a start is still accepted and
queued (D-135: the pool is marked unhealthy and the session waits), and a session whose environment
cannot be made ends in `error` with `errorCode` `LAB-RUNTIME`. Refusing starts while the runtime is
down would turn a short outage into refusals the learner must retry by hand.

`lab-template-unpublished` tells a learner that a template id exists as a draft or archived
version. Template ids are not secret (lessons and the seed files name them), so nothing private is
given away; the alternative (`not-found` for both) hides why a lab that was on the page a minute ago
cannot start.

— Why: the owner's answer to D-163. One status meant two or three reasons (503: paused or queue
full; 409: live session, passed, no extensions, not usable), and the apps showed one text for all.
— Reverse: drop the `Coded` wrapping in the labs adapters; the status and generic code are
unchanged, and the apps fall back on the status when no code matches (frontend D-W4.5).

### D-166
DECISION (2026-12-20, step 13 follow-up 3) — The `linux` driver is written:
`crates/lab-drivers/src/linux/kubevirt/`. It is chosen with `KUBESEC_LABS_LINUX_DRIVER=kubevirt`; the
default stays `fake`, so nothing changes until a lab host exists (D-167). It uses each service's own
kubeconfig (D-136). It was built from KubeVirt v1.10.0's documentation and source (the facts are in
`docs/labs-notes.md`, "The KubeVirt driver") and is unit-tested here, but has not yet run against
KubeVirt.

**What each environment gets:**
- A namespace `lab-<id>`, labelled with the environment and with `kubesec.dev/lab-driver: kubevirt`,
  under Pod Security `restricted` ("KubeVirt VMs are designed to work with the restricted PSL",
  https://kubevirt.io/user-guide/architecture/general_technical_review/).
- vcluster's self and service bindings and its default-deny policy.
- A NetworkPolicy that lets only virt-api reach the machine's TCP 22: namespace `kubevirt` by
  `kubernetes.io/metadata.name`, which "the Kubernetes control plane sets ... on all namespaces"
  (https://kubernetes.io/docs/concepts/overview/working-with-objects/namespaces/#automatic-labelling),
  and pods labelled `kubevirt.io: virt-api`. virt-api dials the launcher pod's IP itself.
- A cloud-init Secret.
- One VMI `lab`:
  - its disk is a containerDisk from `quay.io/containerdisks`: 11 images on fixed release tags, never
    `latest` (ubuntu, centos-stream and almalinux have no such tag);
  - cloud-init NoCloud reads the Secret's key `userdata`;
  - the interface is masquerade, set explicitly because the default is bridge;
  - virtio disks, an rng device, and no graphics;
  - a tcpSocket readiness probe on port 22;
  - resources come from the template: cores = ceil(millicores / 1000), memory as both the guest
    amount and the request, and a CPU limit equal to the template's CPU. There is no memory limit: it
    "has to be more than memory requests + overhead", and KubeVirt publishes no formula for the
    overhead (https://kubevirt.io/user-guide/compute/resources_requests_and_limits/).

**Status** comes from the VMI's phase and its Ready condition:

| VMI | Status |
|---|---|
| Running and Ready | ready |
| Running, not Ready | the network step |
| Failed | `LAB-RUNTIME` |
| Succeeded, or the VMI is gone | gone |

**SSH for everything.** Commands and the terminal both use SSH through `portforward/22/tcp`.

How the tunnel behaves:
- It is a WebSocket with subprotocol `plain.kubevirt.io`; every write is one binary message.
- virt-api pings every second and drops the tunnel after a minute without pongs, so the reader
  answers pings.
- Refusals come as an HTTP Status before the upgrade.

Why not the alternatives:
- KubeVirt has no exec subresource.
- The serial console has no window size, and a second connection closes the first. So D-147's
  console terminal is dropped.

**Users in the machine**, made by cloud-init:
- `kubesec`, the platform: password-free sudo; its key is held by lab-orchestrator and lab-checker.
- `student`, the learner: also sudo; its key is held by terminal-gateway.
- `kubesec-sandbox`: no login and no home.

Password login and root login are off, and the image's old host keys are deleted.

How each principal runs a command:
- **Checker**: `sudo -n -- timeout -s KILL N argv`.
- **Learner**: the same, through `runuser -u student`.
- **Sandbox**: `systemd-run --pipe --wait --collect`, with `User=kubesec-sandbox`,
  `MemoryMax=256M`, `MemorySwapMax=0`, `RuntimeMaxSec`, `NoNewPrivileges`, `PrivateTmp`,
  `ProtectSystem=strict` and `ProtectHome=read-only` (the systemd-run and systemd.exec man pages).

Arguments are POSIX-quoted.

**The host key is pinned.** The orchestrator makes an ed25519 host key per environment. The private
half goes to the machine through the cloud-init Secret. The public half goes both into a Secret
annotation, so a retried provision reuses it, and into the handle (`data.hostKey`). The checker and
the gateway accept only that key, and they never read the Secret: their roles cannot.

**Keys and settings.** Keys come from one file per variable, each read only by the services that
need it:

| Variable | Read by |
|---|---|
| `KUBESEC_LABS_LINUX_CHECKER_KEY` | orchestrator, checker |
| `KUBESEC_LABS_LINUX_LEARNER_PUBLIC_KEY` | orchestrator |
| `KUBESEC_LABS_LINUX_LEARNER_KEY` | gateway |

Only unencrypted OpenSSH ed25519 keys are accepted. A missing or wrong key stops the service at
start.

Other settings:
- `KUBESEC_LABS_LINUX_CAPACITY` (4);
- `KUBESEC_LABS_LINUX_IMAGE_PREFIX` (`quay.io/containerdisks`);
- `KUBESEC_LABS_KUBEVIRT_NAMESPACE` (`kubevirt`).

**Pool health** is three things: the API server answers, the KubeVirt CR's `Available` condition
holds, and the environments are counted by the driver label.

vcluster's `list` now selects `kubesec.dev/lab-driver!=kubevirt`. A `!=` selector also matches
objects without the key
(https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/#label-selectors), so the
two drivers never reap each other's namespaces. The shared server-side apply code moved to
`crate::apply`.

**Rights** (kubesec-deploy `lab-cluster/rbac/`):
- **Orchestrator**: VMIs `get`, `create`, `patch`; `virtualmachineinstances/portforward` `get`;
  `kubevirts` `get` (resourceNames `kubevirt`).
- **Checker**: only portforward `get`. Its VMI `get`, `list` and `watch` from D-147 are removed,
  because it never reads VMIs.
- **Gateway**: portforward `get`, replacing D-158's VMI `get` and `console`.

The verb is `get`. virt-api's authorizer maps a GET on the subresource to `get`, and the shipped
admin and edit roles grant `get`. The user guide's custom-role example says `update`.

**Dependency.** russh 0.66 (Apache-2.0), with `default-features = false, features = ["aws-lc-rs"]`.
aws-lc-rs was already in the lockfile, so there is no second crypto backend. http, hyper and
hyper-util handle the upgrade. That adds 46 crates to Cargo.lock and no new duplicate versions.
`cargo deny check` and `cargo audit` pass with no new findings.

**Accepted risk.** The learner has root in their own machine, because the labs need `sudo`
(journalctl, systemctl). So they can change what the checker reads and pass a check without doing
the task. The checks run only in that machine, and only the lab score trusts them. D-168 takes the
points that pass a lab away from such checks.

**Warm pool.** The orchestrator's warm pool (D-132) works unchanged: a warm VM gets the learner key
and its own host key, and setup runs when a session claims it. `access.warm_pool` for linux
templates stays as D-147 proposed until `make test-labs-kubevirt` on the host gives the boot time.

**Tests.**
- 47 unit tests in lab-drivers:
  - objects;
  - tunnel framing, including the replies to pings;
  - SSH command lines and quoting;
  - an SSH server in the test process, reached over the tunnel: exit codes, stdin and stderr, a
    refused host key, a refused user key, and PTY resize.
- The KubeVirt tests, run 40 times in a row: 0 failures.
- `#[ignore]` tests for the host, run by `make test-labs-kubevirt`:
  - `crates/lab-drivers/tests/kubevirt_real.rs`: three drivers and one VM. It covers principals,
    the timeout, the sandbox's memory and write limits, no egress, the terminal's size, `list`,
    `pools` and `destroy`.
  - `bins/lab-checker/tests/real_kubevirt.rs`: the logs-find-crash seed lab from start to end.

— Why: the owner's item 3: KubeVirt is developed against a separate lab host, and the driver is
written from the docs with unit tests, ready to verify there. SSH serves both commands and the
terminal: one transport, documented by KubeVirt, and the one the containerdisks project uses to
verify every image it publishes.
— Reverse: `KUBESEC_LABS_LINUX_DRIVER=fake` (the default) puts linux labs back on the simulated
driver; nothing else depends on the KubeVirt module.

### D-167
DECISION (2026-12-20, step 13 follow-up 3) — The laptop never runs the lab cluster as root (the
owner). KubeVirt and gVisor are developed against a **lab host**: a bare-metal server with a
single-node kubeadm cluster, set up as kubesec-deploy `docs/lab-host.md` describes, and reached with
`LAB_KUBECONFIG`.

**`make lab-cluster LAB_KUBECONFIG=<admin kubeconfig>`** runs `lab-cluster/remote.sh`, which:
1. refuses the laptop's kind cluster and a server that does not answer;
2. checks that every node is Ready and that there is a default StorageClass;
3. applies the RuntimeClass, the registry mirror and `rbac/*.yaml`;
4. installs KubeVirt (`install.sh` with `LAB_KUBEVIRT_REMOTE=1`, which skips the laptop's checks);
5. writes `../.work/lab-remote/`: one kubeconfig per service (a TokenRequest token, 7 days), the two
   SSH key pairs (made once) and `lab.env`.

The scripts only read the admin kubeconfig. They copy it for the run and remove the copy afterwards
(D-136).

**File modes.** The files in `lab-remote/` are mode 644, inside a mode-700 directory. Measured: a
rootless Podman container running as 65532 (the backend images' user) cannot read a bind-mounted file
of mode 600 or 640 owned by the host user, and can read one of mode 644. The directory keeps other
users of the laptop out.

**`make up LAB_KUBECONFIG=...`** adds `compose.lab.yaml`. lab-orchestrator, lab-checker and
terminal-gateway get `KUBESEC_LABS_DRIVER=real`, `KUBESEC_LABS_LINUX_DRIVER=kubevirt`, and only their
own kubeconfig and keys, as read-only mounts. core-api does not change.

**`make lab-cluster-verify LAB_KUBECONFIG=...`** runs the same checks on the host. A `kubevirt` line
(the CR is Available, and a node is labelled `kubevirt.io/schedulable=true`) replaces the laptop's
`/dev/kvm` line. The rbac line now expects the gateway to have port-forward and no console.

**Choices in the guide**, each from the project's own docs:
- **Kubernetes 1.37**, not 1.38: KubeVirt 1.10 and Calico 3.33 stop at 1.37.
- **containerd** from the distribution, with one merged config. gVisor's quick start would overwrite
  `SystemdCgroup`. The merged file was validated with `containerd config dump` on containerd 2.3.4.
- **gVisor**: the pinned tarball and the repository's `runsc.toml` on both distributions. It runs on
  systrap; KVM, which gVisor recommends on bare metal, waits for a measurement.
- **Calico** with pod range 10.244.0.0/16, because Calico's default 192.168.0.0/16 often overlaps a
  home network.
- **firewalld off**, as Calico requires. The host must not be reachable from the internet.
  Replaced by D-169: the host keeps a firewall throughout, on a network segment of its own.
- **SELinux enforcing** on Fedora. KubeVirt needs container-selinux 2.170.0 or newer, and that
  policy already labels `/opt/local-path-provisioner` for containers.
- **No libvirt** on Ubuntu hosts, because of AppArmor.
- **local-path-provisioner** v0.0.39 as the default StorageClass, as kind has.

**Measured on the laptop the same day.** With `cpuset` delegated, gVisor still fails in the rootless
kind node: "configuring device cgroup: loading device filter: operation not permitted".
`lab-cluster/verify.sh` reports this as BLOCKED. Learner pods never run without gVisor or cgroups
instead (D-125), so k8s labs also wait for the lab host.

— Why: the owner's item 3.
— Reverse: leave `LAB_KUBECONFIG` unset; everything works as before, against kind and the fake
driver.

### D-168
DECISION (2026-12-20, follow-up 2 after 13b) — In `linux` labs, the points that pass a lab come from
checks the learner's root cannot fake (the owner). D-166 left this open: the learner is root in
their machine, so anything the checker runs there can lie.

**Which checks hold against root** (`CheckSpec::holds_against_root`):
- an `answer` whose `expect` uses a seed with a generator, drawn per session and kept outside the
  machine;
- `http` and `tcp` checks with the new `from: outside`, which run nothing in the machine.

`service`, `file`, `script_test`, and `http`/`tcp`/`dns`/`behaviour_probe` without `from` run in the
machine. They stay, as supporting checks with few points. State the platform reads from its own
side would also hold, but no check type reads it yet.

**Validator rules for `linux` templates** (`crates/labs/src/validate.rs`):
1. The points of the checks that hold against root reach `pass_points` (the owner's rule).
2. No set of those checks below `pass_points`, plus every in-machine check's points, reaches
   `pass_points`. So faking the in-machine checks never stands in for a failed outside check. Rule 1
   alone allows that: with outside checks of 40 and 50, an in-machine check of 30, and a pass at 70,
   the 50 and a faked 30 pass without the answer. The largest such set comes from a subset sum.
   It is bounded, because rule 1 holds first: 50 checks of at most 1 000 points.
3. `from: outside` only in `linux` labs, only on `http` and `tcp`. The URL is
   `http://machine[:port]/…` and the `tcp` host is `machine`. The port is literal, because the driver
   opens it at provisioning, before seeds exist; the path may use placeholders. The JSON Schema
   accepts `outside` in `from` on `http` and `tcp`.

**How outside checks run.**
- The driver trait gets `connect_outside(env, port, timeout)`: a byte stream to the machine's port,
  or `None` when the port is closed. The default refuses, so vcluster is unchanged.
- `ProvisionRequest` gets `outside_ports`, from `LabTemplate::outside_ports`.
- The checker runs no command for these checks. `tcp` asks whether the port opens. `http` sends one
  HTTP/1.1 request over the stream with hyper (already in the workspace): `Host: machine:<port>`,
  `Connection: close`, 5 s to connect and 5 s to answer.

**On KubeVirt**, the connection is the VMI's `portforward` subresource, as for SSH. virt-api connects
from its pod to the launcher pod's IP, and masquerade passes the connection to the guest. Masquerade
forwards every port when the interface lists none
(https://kubevirt.io/user-guide/network/interfaces_and_networks/), so the NetworkPolicy decides
which ports are reachable. It is renamed `kubesec-lab-ingress` and admits virt-api on 22 plus
`outside_ports`, and nothing else.

How the driver reads the tunnel:

| What virt-api does | The port is |
|---|---|
| upgrades the connection | open |
| answers 500 "dialing VM" | refused, so closed |
| answers 404 | gone |
| answers anything else | the check's error |
| answers nothing in time | closed only if port 22 then answers through the same path; otherwise the check's error |

The last row matters because a slow or broken path must never pass a check that expects a port to
be closed. The KubeVirt facts are in `docs/labs-notes.md`.

The learner gets no new reach: they have no Kubernetes identity. Only the platform's three services
may use `portforward`, and they already could on port 22.

**Seed lab** `logs-find-crash` becomes version 2:
- `found-cause` (seeded answer): 40;
- `responds`, an outside `http` check of `http://machine:8080/health` that wants 200 and a body
  starting `ok`: 50;
- `fixed` (`service`): 10;
- pass at 90.

payment-api now binds `0.0.0.0`, so the network can reach it. Rule 2 holds: the best outside subset
below 90 is 50, and 50 + 10 = 60. A learner with a fake `systemctl` and the right id gets 50 and
fails. A wrong id with a working service gets 60 (as before). The `k8s` seed labs are unchanged. The
version is bumped because published versions never change (D-120). An existing dev database keeps
its published version 1 until an administrator publishes version 2: the seed import still never
publishes over a published version (D-127).

**The template guide**, `docs/lab-templates.md` (new), documents the threat, the table of checks,
the rules and how to write an outside check. The contract's "Templates" and "Checks" sections link
to it.

**Tests:**
- unit tests for the URL rules, the classification and the subset sum;
- validator tests for each rule and message;
- fake-driver outside ports (`FakeDriver::listen`);
- checker tests for outside `http` (no answer, not HTTP, 503, a wrong body, HTTP/1.0 and chunked
  HTTP/1.1, the request's headers) and outside `tcp`;
- a run test, "a machine that lies": a faked `systemctl` and `curl` give 50 points and no pass;
- KubeVirt driver tests against a stand-in virt-api on localhost: open, refused, silent with SSH
  answering, silent with SSH silent, another 500, and gone;
- `real_linux.rs` (a systemd container, run here on 2026-12-20): the seed lab passes through a real
  `python3 -m http.server` reached from outside the container, and a fake `systemctl` in
  `/usr/local/bin` passes the in-machine check but not the lab (50 points);
- `kubevirt_real.rs` (for the lab host) checks the policy on a real machine: 8080 open; 8081 bound to
  127.0.0.1 closed; 6379 with no listener closed; 9090, listening but not in `outside_ports`,
  closed.

— Why: the owner's follow-up 2: base the points on what root cannot fake, keep in-machine checks as
supporting ones with few points, and make the validator require it.
— Reverse: drop rules 1 and 2 from `validate.rs` (and the guide), and set `logs-find-crash` back to
its in-machine `http` check. `from: outside` and `connect_outside` can stay unused.

### D-169
DECISION (2026-12-20, step 13c follow-up 1) — The lab host is never without a firewall. This replaces
D-167's "firewalld off". kubesec-deploy `docs/lab-host.md` sets up three layers.

1. **A network segment of its own** (step 0). The router's firewall lets in TCP 22 from the admin
   network and TCP 6443 from the platform, and nothing else. Going out, it allows DNS, NTP and HTTPS
   to public addresses (plain HTTP only for mirrors that need it), and never the rest of the LAN.
   This is the one layer that root on the host cannot change.
2. **The distribution's firewall while Kubernetes is installed** (step 2): firewalld on Fedora (on
   by default), or ufw on Ubuntu, turned on with SSH from the admin network.
   - `kubeadm init` works with it on, because until Calico runs the control plane talks only over
     loopback, which both accept (firewalld's `nftables.py`, ufw's `before.rules`).
   - kubeadm's firewalld check is a warning, not an error (`checks.go`, v1.37.4).
3. **Calico's host endpoint protection** from step 7 on (`lab-cluster/host-firewall.yaml`). Calico's
   requirements ask for firewalld and other iptables managers to be off, and name HostEndpoint and
   GlobalNetworkPolicy as the host firewall instead. The file holds three objects:
   - **A wildcard HostEndpoint, written by hand.** It has `interfaceName: "*"`, the node's
     InternalIP as `expectedIPs`, and `projectcalico-default-allow` as its profile, as automatic
     ones have. Automatic host endpoints need calico-kube-controllers, a pod, which cannot run
     before the network does; this one is enforced from calico-node's first rule. In exchange, the
     host needs a fixed address.
   - **The ingress policy `kubesec-lab-host`.** It allows TCP 22 from `ADMIN_NET`, TCP 6443 from
     `PLATFORM_NET`, destination 127.0.0.0/8, and the host endpoint itself as a source (the API
     server to the kubelet, Felix to Typha).
   - **Narrowed failsafe ports.** In FelixConfiguration `default`, `failsafeInboundHostPorts` keeps
     only 22 from `ADMIN_NET`, 6443 from `PLATFORM_NET`, and UDP 68. The file is applied with
     server-side apply and the field manager `kubesec-lab-host`. The operator skips fields that
     another writer owns (operator v1.44.1, `core_controller.go`), and it sets no failsafe
     variables.

   The order in step 7: Calico's CRDs and operator; then the file; then firewalld or ufw off and
   `custom-resources.yaml` straight after. Between the last two, until calico-node is ready (55 s
   measured), layer 1 is the only firewall.

**Enforced.** `host_firewall_problem` in `lab-cluster/lib.sh` names what is missing:
- a node without a wildcard host endpoint labelled `kubesec.dev/lab-host=true`;
- no `kubesec-lab-host` policy;
- a failsafe port other than UDP 68 open to every address. An unset list counts, since it means
  Felix's defaults.

`remote.sh` refuses a cluster that fails the check. `verify.sh` reports it as the line `hostfw`, for a
remote cluster only.

**Workloads to the host.** The host endpoint does not cover traffic from local workloads ("except
local workload interfaces", HostEndpoint reference). Calico's operator also sets
`FELIX_DEFAULTENDPOINTTOHOSTACTION=ACCEPT` (operator v1.44.1, `pkg/render/node.go`), and an
environment variable takes precedence over FelixConfiguration. So the lab namespaces' default-deny
NetworkPolicies are what keep learners off the host. `verify.sh`'s netpol line now checks that a pod
reaches its node's kubelet (10250) without a policy and not under default-deny.

**Measured on 2026-12-20**, in a throwaway kind cluster (Kubernetes 1.36.4) with Calico v3.33.1
installed in step 7's order. Two containers on its network stood in for the admin machine and the
platform. "Reached" means connected or refused; "dropped" means no answer within 3 s.

| From | 22 | 6443 | 10250 | 2379 | 2380 | 179 | 5473 |
|---|---|---|---|---|---|---|---|
| either, before the firewall | reached | reached | reached | reached | reached | reached | reached |
| admin | reached | dropped | dropped | dropped | dropped | dropped | dropped |
| platform | dropped | reached | dropped | dropped | dropped | dropped | dropped |
| either, Felix's default failsafe ports | reached | reached | dropped | reached | reached | reached | reached |
| either, no `kubesec-lab-host` policy | reached | reached | reached | reached | reached | reached | reached |

- calico-node was ready 55 s after `custom-resources.yaml`, and every tigerastatus row became
  Available.
- `kubectl exec`, `kubectl logs`, DNS and a pod's connection to the API server worked, also after
  calico-node restarted.
- A pod with no policy reached the node's 10250. Under default-deny it reached nothing on the node:
  not 10250, 6443, 22, or 10.96.0.1:443.
- `host_firewall_problem` named each failure in the cases above, plus TCP 179 open and 6443 from
  0.0.0.0/0. It passed `[]`, and UDP 68 together with an IPv6 net. On the local kind cluster (no
  Calico) it says so.
- Calico's iptables data plane could not program the filter table in rootless kind, with or without
  the host endpoint: iptables-nft-restore failed with "sendmsg() failed: Message too long". iptables-nft
  raises its buffer only with SO_SNDBUFFORCE, which a rootless user namespace does not have. The
  test therefore used the nftables data plane, with kube-proxy in nftables mode as Calico requires
  for it. The lab host keeps Calico's default.
- Local `make lab-cluster-verify` (kindnet): netpol PASS. The pod reached the node before
  default-deny and did not under it.

The guide also gains a ports appendix. It lists what Kubernetes, Calico and KubeVirt document, and
why only 22 and 6443 must be reachable. KubeVirt lists no host ports: its v1.10.0 components set no
host network, and migration ports are inside the launcher pod.

— Why: the owner's follow-up 1. The lab host runs untrusted code, so the guide must not turn the
firewall off. The ports come from each project's docs, with links, and the host goes on a segment of
its own.
— Reverse: drop the check from `remote.sh` and `verify.sh`, and delete the three objects. Re-apply
FelixConfiguration `default` without the failsafe list. Only do this with another host firewall in
place.

### D-170
DECISION (2026-12-20, step 13c follow-up 3) — The lab services' tokens are renewed in place, on a
timer, without restarting the services. This replaces the one-file kubeconfigs of D-153 and D-167
(`<service>.kubeconfig`, with the token inside).

**Layout.** kubesec-deploy's `sa_kubeconfig` (`lab-cluster/lib.sh`) gives each lab service a
directory of its own: `.work/lab-cluster/<service>/` on the laptop (mode 700, files 600), or
`.work/lab-remote/<service>/` for a lab host (755 and 644, read by the containers' user). The
directory holds two files:
- `token`, a TokenRequest token (`kubectl create token --duration=${LAB_TOKEN_HOURS:-168}h`). It is
  written without a newline, then renamed into place.
- `kubeconfig`, which names the token with `user: { tokenFile: token }`.

The parts this rests on:
- **A relative `tokenFile`.** "File and path references in a kubeconfig file are relative to the
  location of the kubeconfig file" (Kubernetes, *Organizing Cluster Access Using kubeconfig
  Files*). kube-client 5.3 does the same in `Kubeconfig::read_from`.
- **Re-reading the file.** kube-client's `TokenFile` keeps the token it read for 60 s and counts it
  as expired 10 s early, so it reads the file again once its copy is 50 s old.
- **No newline.** kube-client sends the file's content as it is, and a header value cannot hold a
  newline.
- **Directory mounts.** `compose.lab.yaml` mounts the directory at `/run/kubesec-lab/kube`. A
  bind-mounted file keeps showing the file it was mounted from; the renamed token is a new file.

**Renewal.** `make lab-tokens [LAB_KUBECONFIG=…]` (`lab-cluster/tokens.sh`) writes a new `token` for
each service that has a directory and leaves the kubeconfigs alone. `make lab-tokens-timer` installs
two units in the user's systemd manager (`~/.config/systemd/user/`):
- `kubesec-lab-tokens.service`: `Type=oneshot`, runs that make target with the same `LAB_KUBECONFIG`.
- `kubesec-lab-tokens.timer`: `OnCalendar=daily`, `Persistent=true`, so a day missed while the
  laptop was off runs when the user manager next starts (systemd.timer(5)).

The install renews once. `make lab-tokens-timer-remove` runs `systemctl --user clean --what=state`
before deleting the units, as systemd.timer(5) asks for `Persistent=` timers. A 7-day token renewed
daily leaves 6 days to spare.

**In production** (kubesec-deploy `docs/lab-host.md`, "The services' tokens"):
- **Pods on the lab cluster.** The services run as pods in `kubesec-lab-system` under the rbac
  ServiceAccounts. The kubelet mounts a projected token and refreshes it ("refresh the token as it
  approaches expiration"; older than 80% of its lifetime, or 24 h). The token is "automatically
  invalidated when the Pod they are mounted into is deleted" (*Configure Service Accounts for
  Pods*).
- **kube-client reloads it already.** `Config::incluster` reads
  `/var/run/secrets/kubernetes.io/serviceaccount/token` through the same `TokenFile`. The code change
  that remains is for `lab_drivers::client` to fall back to it when no kubeconfig is given.
- **SSH keys become Secrets,** each mounted only where it is used.
- **A node of their own.** The services hold the platform's database and Redis credentials, so their
  pods go on a node that runs no learners' workloads (a taint only they tolerate), and only that
  node may reach the database and Redis.

**Measured on 2026-12-20:**
- **kube-client** (`cargo test -p lab-drivers --lib -- token --include-ignored`, 6 passed). Against a
  stand-in API server it sent `Bearer token-one` from the file beside the kubeconfig. A file ending
  in a newline was refused with an invalid bearer token error. After `token-two` was renamed into
  place, the next request still sent `token-one`; one sent 51 s later sent `token-two`.
- **Rootless Podman** (user 65532, `:ro,z`). With the directory mounted, a running container read
  the renamed token, labelled `container_file_t`. With the file itself mounted, it kept reading the
  old token.
- **Local `make lab-cluster`** moved the three services to directories. kubectl with each
  kubeconfig, run from another directory, authenticated as
  `system:serviceaccount:kubesec-lab-system:<service>`.
- **`make lab-tokens`** changed all three tokens and no kubeconfig. The timer's command, run under
  `env -i` with systemd's PATH, did the same.
- **The units:** `systemd-analyze --user verify` on both found nothing to report. The timer was not
  installed here, because `~/.config` is outside the workspace.
- **Not tested:** the remote layout, which needs a lab host.

— Why: the owner's follow-up 3. The tokens last 7 days, and the services must not stop working on
the eighth. Renewing only the token file keeps the services running and their kubeconfigs unchanged.
`kubectl create token` still caps how long a token lives, so a leaked one still expires. A user
timer needs no root and fits the "nothing outside the workspace" rule: the owner installs it.
— Reverse: `make lab-tokens-timer-remove`. Put the token back inside each kubeconfig
(`user: { token: … }`), and mount the files instead of the directories. A service then needs a new
kubeconfig, and a restart, every 7 days.

### D-171
DECISION (2026-12-21, step 14) — The lab host can also be k3s on Rocky Linux 10 or RHEL 10, beside
the kubeadm path on Fedora or Ubuntu. The owner's test VM runs it: k3s v1.37.4+k3s1, Calico v3.33.1,
gVisor release-20261214.0, KubeVirt v1.10.0, SELinux enforcing (kubesec-deploy `docs/lab-host.md`,
"The k3s path"; every command run there is in `docs/lab-host-install-log.md`).

**Versions.** k3s v1.37.4+k3s1 was the `stable` channel's release on 2026-12-21
(`update.k3s.io/v1-release/channels`). Kubernetes 1.37 also fits KubeVirt 1.10 ("built for Kubernetes
v1.37 and additionally supported for the previous two versions") and Calico 3.33 (tested on 1.35 to
1.37). k3s brings containerd 2.3.8-k3s1, runc 1.6.0 and local-path-provisioner v0.0.38.

**SELinux.** k3s's install script picks its SELinux package by major version and gives EL10 the EL9
build (`install.sh` at v1.37.4+k3s1: anything not 7 or 8 gets `el9`). k3s-selinux has an EL10 policy
(`policy/centos10`), published so far only in k3s's testing channel: `k3s-selinux-1.7-5.el10`, signed
by "Rancher (CI)" (fingerprint 75E0 BA1C D351 351D FCEF CA96 BE7A D0BA C850 F11B). The host installs
it from its own repository file, with `INSTALL_K3S_SKIP_SELINUX_RPM=true`. That flag also skips the
script's `chcon`, so `restorecon /usr/local/bin/k3s` follows. Without it systemd could not execute
the binary (`user_tmp_t`). k3s's `selinux: true` turns on containerd's `enable_selinux`. RHEL 10
needs `kernel-modules-extra` (k3s requirements).

**Configuration.** `flannel-backend: none` and `disable-network-policy` (Calico's k3s install),
the kubeadm path's ranges (pods 10.244.0.0/16, Services 10.96.0.0/12, DNS 10.96.0.10, so the
registry mirror keeps 10.96.100.100). Disabled: `traefik`, `servicelb`, and `runtimes`, which
otherwise creates RuntimeClasses for runtimes the host lacks (crun, nvidia, wasm...). gVisor is
added through k3s's containerd template, `config-v3.toml.tmpl` with `{{ template "base" . }}`. The
registry mirror is `registries.yaml`, with `http://` endpoints. local-path-provisioner is k3s's own,
and the default StorageClass.

**Calico's MTU is set, not detected.** With SELinux labels the operator runs in `container_t` and
may not read `/var/lib/calico/mtu`, so `tigerastatus calico` stayed Degraded. A Calico maintainer's
workaround (calico#7851) is an explicit MTU: 1450, Calico's "physical network MTU size minus 50"
for VXLAN over a 1500-byte link. The kubeadm path gets the same setting, because it now labels
containers too (D-173).

**Measured on the test host** (8 vCPU / 19 GiB Rocky Linux 10.3 VM with nested VT-x, 2026-12-21):
- k3s started in 9 s; calico-node was ready 42 s after `custom-resources.yaml`, the node Ready at 46 s.
- `make lab-cluster LAB_KUBECONFIG=…`: exit 0 in 253 s, on the second run. The first ran out of the
  registry's 300 s rollout wait while the mirror's image came from Docker Hub (D-172); remote.sh now
  waits 900 s.
- `make lab-cluster-verify`: 7 of 7 PASS in 60 s (hostfw, kubevirt, kvm, mirror, gvisor, netpol,
  rbac). The kvm line is new: every VM node offers `devices.kubevirt.io/kvm`, and KubeVirt's
  `useEmulation` is off.
- `make test-labs LAB_KUBECONFIG=…`: 8 passed in 506 s. k8s seed labs 4/4, linux on the laptop's
  Podman 1/1, vcluster 3/3: control plane 19.7 s, toolbox 34.0 s, learner shell Ready 165.7 s on the
  first, cold run, destroyed in 11 s. A learner pod reached its own virtual cluster and the mirror,
  and nothing else of eight targets.

— Why: the owner's VM runs Rocky Linux 10, and the brief asked for k3s there. k3s saves the
kubeadm steps (packages, containerd, the pause image), and its config file holds what the kubeadm
path spreads over three files.
— Reverse: the kubeadm path (steps 2 to 9) on Fedora or Ubuntu. On EL10, switch the repository file
to `rpm.rancher.io/k3s/stable` once a stable EL10 k3s-selinux exists.

### D-172
DECISION (2026-12-21, step 14) — The lab host has no IPv6, and its distribution firewall now holds
the host at every boot until Calico's rules are back. Both gaps were found and closed on the k3s
host; the kubeadm path gets the same steps (kubesec-deploy `docs/lab-host.md`, steps 2 and 7).

**IPv6.** Calico filters IPv4 only here (an IPv4 pool, Felix's IPv6 support off), but every
interface with IPv6 on has a link-local address. Measured: from the laptop, the host's link-local
address answered on 22, 6443, 10250 and 5473; from a pod, the host's side of its veth
(`fe80::ecee:eeff:feee:eeee`: Calico gives every `cali*` interface the MAC ee:ee:ee:ee:ee:ee)
answered on the same four ports. Fix: NetworkManager's `ipv6.method disabled` on the host's
connection, plus `net.ipv6.conf.{all,default}.disable_ipv6 = 1` ("default" covers interfaces created
later, so every new `cali*` veth; kernel ip-sysctl). After it, every probe timed out. `make
lab-cluster-verify` now probes that address from a pod (line `netpol`). Pods still have a link-local
address of their own and a route for fe80::/64, so the probe really leaves the pod.

**The boot gap.** Netfilter rules do not survive a reboot. With firewalld off, as Calico asks, 27 s
of each boot had no filter, and 10250 answered from the LAN for 19 s (44.0 to 63.3 s after the
reboot). So firewalld stays enabled with only Calico's two openings (SSH from ADMIN_NET, 6443 from
PLATFORM_NET), and two units from `lab-cluster/host/` hand over:
- `kubesec-firewall-handover.service` waits until `cali-failsafe-in`, `cali-th-any-interface-at-all`
  and `cali-pi-gnp/kubesec-lab-host` are in `ip filter`, then stops firewalld or ufw.
- `kubesec-firewall-ready.service` holds `network-pre.target` until `firewall-cmd --state` succeeds.
  systemd counts firewalld started at its D-Bus name, 0.9 to 2.4 s before its rules load; in one boot
  10250 and 5473 answered for 0.8 s in between. ufw's unit is already a oneshot before
  `network-pre.target`.
Measured after both: 0 of 508 probes of 10250 and 5473 through a reboot got an answer.

**The first hand-over** uses the same unit: started before `custom-resources.yaml`, it stops firewalld
as soon as Calico's chains exist. Probes before and after found the same ports filtered.

**The FelixConfiguration wait was wrong.** The guide waited for the operator to create
FelixConfiguration `default` before applying the host firewall. The operator only logs "Waiting for an
Installation" until `custom-resources.yaml` exists, so the wait ran out after 300 s. The guide now
waits for Calico's CRDs to be Established and creates `default` itself with server-side apply. The
operator declares only its own fields (health and VXLAN ports, nftables mode, cluster routes, route
table range, BPF: operator v1.44.1 `felixconfig.go`), never the failsafe ports, and the narrowed
ports stayed through every reboot.

**A Service with no endpoints hangs from the host.** Calico's `cali-OUTPUT` runs before kube-proxy's
`KUBE-SERVICES` in `OUTPUT`, so a connection from the host to such an address is not refused: a probe
got nothing in 8 s. containerd tries the mirror first, so until the mirror runs, each Docker Hub pull
waits for that attempt to time out. The busybox helper took 2 min 38 s and the mirror's own image
about 2.5 min. Only fresh hosts see it.

— Why: the host runs learners' code and must never be without a firewall (D-169). Each gap was
measured from outside before it was closed, and measured again after.
— Reverse: drop the sysctl file and set `ipv6.method` back to `auto` only with Calico's IPv6 pool and
host endpoint rules for IPv6. Without the units, `systemctl disable --now firewalld` brings back the
27-second gap.

### D-173
DECISION (2026-12-21, step 14) — On a lab host whose containerd labels containers for SELinux,
gVisor's shim runs runsc through a wrapper, `lab-cluster/host/kubesec-runsc`. The wrapper empties
`process.selinuxLabel` in the bundle's `config.json`, then runs the real runsc with the same
arguments. The shim option is `binary_name` in `runsc.toml`. The kubeadm path now sets containerd's
`enable_selinux = true` too, because without it no container gets a label.

**The conflict.** With k3s's `selinux: true`, every gVisor pod failed: "OCI runtime create failed:
FetchSpec failed: reading spec: SELinux is not supported: system_u:system_r:container_t:s0:c252,c667".
- runsc rejects any spec with a process label (`runsc/specutils` `ValidateSpec`, release-20261214.0),
  with no flag to skip that.
- containerd v2.3.8 has `enable_selinux` once, for all runtimes. Its only per-runtime label change is
  a KVM label for Kata (`modifyProcessLabel`). A container is left unlabelled only when privileged.
- gVisor's FAQ: "Since gVisor does not support setting SELinux labels, you can disable SELinux
  specifically for the new container" (Docker's `label=disable`). Its CRI-O guide turns SELinux off
  for the whole runtime.

**Options weighed.**
- SELinux off in containerd (k3s `selinux: false`): every runc pod loses its label, KubeVirt's
  virt-launcher (the learners' VMs) among them.
- Confining gVisor's sandbox in `container_engine_t` (the FAQ, for gVisor inside a container): the
  policy denies `/usr/local/bin/runsc` as an entrypoint of that domain (`runcon` failed with
  Permission denied). It would need a policy module of our own; not done.
- The wrapper: `label=disable` for gVisor's containers and no others. Chosen.

**Measured.** gVisor's shim, gofer and sandbox run in `container_runtime_t`. runc pods keep
`container_t` with categories of their own: registry `c79,c325`, CoreDNS `c308,c904`, local-path
`c16,c514`. The registry's volume is labelled with its pod's pair. No AVC denials. `make
lab-cluster-verify` line `gvisor` PASS. The learner shell of the vcluster tests runs under gVisor.
The wrapper rewrote a sample spec into valid JSON, left the mount label alone, and passed every
argument through (also for `--bundle=`); `exec` has no bundle and is passed through untouched.

— Why: gVisor is the learners' boundary in `k8s` labs, and SELinux the extra layer around runc pods.
The wrapper keeps both where each works. gVisor's pods lose a label that runsc never applied anyway.
— Reverse: remove `binary_name` from `runsc.toml` and set k3s `selinux: false` (or drop
`enable_selinux`): gVisor works without the wrapper, and no container is labelled. Revisit when
runsc accepts labels, or with a policy module for its sandbox (open question).

### D-174
DECISION (2026-12-21, step 14) — A lab service given no kubeconfig uses its pod's ServiceAccount.
`lab_drivers::Credentials` is either `Kubeconfig(path)`, from the role's variable as before, or
`InCluster`, which is `kube::Config::incluster()`. Both drivers' configurations carry it.

**Which one.** The role's variable wins whenever it is set, also in a pod. With none, a process in a
pod is recognised by `KUBERNETES_SERVICE_HOST`. The kubelet sets it in every container "even if
enableServiceLinks is false" (Kubernetes v1.37.4 `pkg/kubelet/kubelet_pods.go`), and
`Config::incluster` reads it first. Anywhere else the service still refuses to start, with an error
that names the variable. So a laptop or compose stack that forgets the variable fails as before, and
never falls back to whatever cluster the process happens to sit in.

**The token.** kube-client 5.3's in-cluster configuration reads
`/var/run/secrets/kubernetes.io/serviceaccount/token` as a token file, re-read as D-170 describes. The
kubelet renews that projected token. The services' ServiceAccounts keep
`automountServiceAccountToken: false`; a service's own pod sets it to true, and then "the Pod spec
takes precedence" (Kubernetes, *Configure Service Accounts for Pods*). So only the pods that run a lab
service get a token.

**Measured on 2026-12-21:**
- Unit tests (`cargo test -p lab-drivers --lib`, 55 passed): the variable, the variable in a pod, the
  pod without it, an empty variable in a pod, neither (error naming the variable), and outside a pod
  kube-client's "failed to read an incluster environment variable".
- On the lab host: `tests/incluster_real.rs`, built on the laptop and run in three pods in
  `kubesec-lab-system` (Debian trixie through the mirror, Pod Security `restricted`, no kubeconfig
  variable). Each authenticated as its own ServiceAccount (`lab-orchestrator`, `lab-checker`,
  `terminal-gateway`), and the vcluster driver read its pool with those credentials. Only the
  orchestrator sees the pool healthy, because only it may read RuntimeClass `gvisor`.

— Why: the brief's item 7, and the production layout of kubesec-deploy `docs/lab-host.md` ("The
services' tokens"): no kubeconfig file and no 7-day token on the cluster.
— Reverse: drop `Credentials::InCluster`; a service then needs its kubeconfig variable everywhere.

### D-175
DECISION (2026-12-21, step 14) — KubeVirt gives its launcher pods KubeVirt's own seccomp profile,
`kubevirt/kubevirt.json`. kubesec-deploy `lab-cluster/kubevirt/install.sh` sets
`spec.configuration.seccompConfiguration.virtualMachineInstanceProfile.customProfile.localhostProfile`
on the KubeVirt CR, as a merge patch after applying the release's CR. `make lab-cluster-verify`
fails its `kubevirt` line when the profile is missing.

**What happened.** The first lab VM on the lab host never started. Each launcher pod was refused
with: `violates PodSecurity "restricted:latest": seccompProfile (pod or containers
"guest-console-log", "image-volume-binary", "volumeroot", "compute" must set
securityContext.seccompProfile.type to "RuntimeDefault" or "Localhost")`. The VM stayed `Pending`
until the test gave up after 600 s. Seccomp was the only violation listed. The driver's namespaces
enforce `restricted` (D-166), and KubeVirt sets no profile unless told: `virtualMachineInstanceProfile`
"Defaults to none" (https://kubevirt.io/api-reference/v1.10.0/definitions.html,
`v1.SeccompConfiguration`). With the profile set, the next launcher pod was admitted with
`seccompProfile: {type: Localhost, localhostProfile: kubevirt/kubevirt.json}` and runs as uid 107,
non-root.

**Why this profile and not RuntimeDefault.** Both satisfy `restricted`: kubevirt v1.10.0
`pkg/virt-controller/services/template.go` maps `localhostProfile` to `Localhost` and
`runtimeDefaultProfile: true` to `RuntimeDefault`. `kubevirt.json` is the profile the KubeVirt docs
configure (https://kubevirt.io/user-guide/compute/live_migration/#seccomp). virt-handler writes it
into the kubelet's `seccomp/kubevirt/` directory, mode 0600, and since v1.10.0 it is "always
installed" (https://kubevirt.io/user-guide/release_notes/, PR #18888). The lab host has it at
`/var/lib/kubelet/seccomp/kubevirt/kubevirt.json`. The profile is the containers/common default
profile with `userfaultfd` allowed for post-copy migration (`pkg/virt-handler/seccomp/seccomp.go`).
Its default action is `SCMP_ACT_ERRNO`, with 370 syscalls allowed by name.

— Why: without a profile, no linux lab can start on any lab host.
— Reverse: drop the patch, and the namespaces must drop `restricted` instead, which D-166 rules out.

### D-176
DECISION (2026-12-21, step 14) — A lab host that is a VirtualBox VM runs no lab VMs. On such a host,
`make lab-cluster-verify` fails its `kvm` line, and the stack's linux labs run on the fake driver
(`KUBESEC_LABS_LINUX_DRIVER=fake` in kubesec-deploy `.env`; `compose.lab.yaml` reads it, default
`kubevirt`). k8s labs (vcluster, gVisor) are unaffected.

**What happened.** The lab host for step 14 is a VirtualBox 7.2.22 VM with nested VT-x, on the
owner's laptop. `make test-labs-kubevirt` booted one lab VM, and VirtualBox stopped the whole lab
host: `VCPU3: Guru Meditation 1155 (VINF_EM_TRIPLE_FAULT)`. The VirtualBox log has
`fGuruOnTripleFault=true`, and the failing vCPU was "In nested-guest hwvirt mode = true". The lab
VM was still in SeaBIOS: CS base `f0000`, CR0 `0x31`, IDT limit 0, so any exception escalates. It was
executing `add byte [bx+si], al` (zero bytes) at `f000:d001`.

The VirtualBox 7.2 manual says "some features such as nested paging are not yet supported for
passthrough to the guest" (https://docs.oracle.com/en/virtualization/virtualbox/7.2/user/AdvancedTopics.html,
Nested Virtualization). Yet the host's KVM saw EPT and used it (`kvm_intel` `ept=Y`). So one
experiment, and only one: `kvm-intel.ept=0`, documented as "Control KVM's use of Extended Page
Tables" (Linux `Documentation/admin-guide/kernel-parameters.txt`, v6.12). That is still hardware
virtualization, not emulation. The host crashed again (VCPU0, the same Guru Meditation), again in
the lab VM's BIOS. This time the BIOS ran in vm86 mode, as KVM runs real mode without unrestricted
guest, and the faulting instruction was `mov ecx, cr0`. In both cases a fault inside the nested
guest was not handed to KVM, which handles it on real hardware; it became a triple fault, and
VirtualBox stops the whole VM on that. The setting was reverted, and the host was power-cycled both
times (`VBoxManage controlvm kuber poweroff`, `startvm --type headless`).

After two hard power-offs, k3s came back with the node Ready and every pod Running. The boot
hand-over of the host firewall worked (`kubesec-firewall-ready` waited for firewalld).
`make lab-cluster-verify` gave PASS for hostfw, kubevirt, mirror, gvisor, netpol (IPv6 still
closed) and rbac.

**UEFI instead of BIOS.** Two more experiments used one test VM outside the lab namespaces
(namespace `w14-efi`, Ubuntu 24.04 container disk, `firmware.bootloader.efi.secureBoot: false`).
First, with the default CPU (host-model, Broadwell-noTSX): VirtualBox survived, OVMF ran and the
guest kernel booted to 6.6 s. Then the guest panicked in interrupt context
(`vring_interrupt`): first "unchecked MSR access error: WRMSR to 0xc0000840", then "BUG: kernel
NULL pointer dereference" with RIP `0x26`. Second, with `cpu.model: Nehalem`: the guest ran for about
two minutes. Then the lab host's own kernel oopsed in KVM, in
`handle_external_interrupt_irqoff` → `vmx_do_interrupt_irqoff`. It had jumped to a data page
(`#PF: supervisor instruction fetch`, RIP `0xffff8e3301543780`, task `CPU 0/KVM`). kdump caught it,
and the host rebooted. That code calls the host's handler for an interrupt that arrived while the
guest ran, at the vector VirtualBox reported on the VM exit. Both crashes are interrupt delivery
across a nested exit going wrong, and KVM cannot do without that exit ("acknowledge interrupt on
exit" is a required VMX control). The experiments stopped there. The test VM and its namespace were
deleted, and so was the 200 MB vmcore; `vmcore-dmesg.txt` stays in `/var/crash` on the host.

**How verify knows.** A short busybox pod on each node that takes VMs reads
`/sys/class/dmi/id/product_name` (readable by everyone), which says `VirtualBox` there
(`sys_vendor` "innotek GmbH"; `systemd-detect-virt`: `oracle`). /dev/kvm alone proved nothing: the
`kvm` line passed on this host before the crash.

— Why: booting one lab VM stops the lab host, and every learner's session with it. A setting inside
the VM cannot fix VirtualBox's nested VT-x. VirtualBox VM settings were not changed: they belong to
the owner (open question).
— Reverse: when a VirtualBox release runs a KubeVirt VM under nested VT-x for an hour without the
lab VM, or the lab host, crashing (BIOS and UEFI), drop the `kvm` check's VirtualBox test and set the
driver back to `kubevirt`. The production lab host is bare metal (kubesec-deploy
`docs/lab-host.md`) and does not nest.

### D-177
DECISION (2026-12-21, step 14) — In a `k8s` lab, the learner's home in the shell container is
`/home/student`, as on a `linux` lab's machine. `write_file` writes there as the learner: mode, no
owner. Template validation refuses, in a `k8s` lab, a `write_file` path outside `/home/student/` and
any `owner`.

**What happened.** Seed lab `pss-fix-privileged` writes `/home/student/privileged-pod.yaml`. Its setup
runs `kubectl exec -i -n default shell -- sh -c 'mkdir -p … && cat > … && chmod … && chown root:root …'`
in the learner's shell container, which runs as uid 1000 with every capability dropped. The home
was `/home/learner`. Measured in a pod with the shell's image and security context on the lab host:
`mkdir: can't create directory '/home/student': Permission denied`, exit 1, because `/home` is
`root 755`. Even in the right directory, `chown root:root` needs CAP_CHOWN. So lab-02 could never
finish provisioning on the real vcluster driver. No test ran it: the checker's real tests apply
manifests with the host's kubectl (`bins/lab-checker/tests/real.rs`), and the vcluster driver's
tests write no files.

**Why `/home/student`.** Every template and test names files under `/home/student`
(`labs/*.yaml`, `bins/lab-checker/tests/grade.rs`, the KubeVirt driver). A template then means the
same in both kinds, and the learner finds the file where the lab's text says. The emptyDir mounted
there is the shell's only writable directory (`drwxrwsrwx root 1000`, fsGroup 1000).

— Why: lab-02 provisions on the real driver; a template that could not write its files fails at
import, with the line, instead of at a learner's first start.
— Reverse: the home back to `/home/learner`, and `write_file` paths rewritten per kind.

### D-178
DECISION (2026-12-21, step 14) — On a lab cluster with Calico, learners' NetworkPolicies are
enforced, behind a Calico tier that holds the session boundary. The local kind cluster keeps the
behaviour of before, where learners' policies stay inside the virtual cluster. The virtual
cluster's DNS is `k8s-app: kube-dns` on port 53, as on any cluster. The owner allowed fixing this
(step 14 follow-up: "fix every gap you find"). Every measurement below is from the k3s lab host.

**The gap.** On the vcluster driver, a learner's NetworkPolicy changed nothing, so
`netpol-default-deny` (lab-03) could not be passed on a real lab cluster. vcluster syncs policies
only with `sync.toHost.networkPolicies.enabled`, which defaults to false ("By default, this is
disabled": https://www.vcluster.com/docs/vcluster/configure/sync/to-host/networking/network-policies).
With sync on, enforcement still did not change: in a scratch namespace built like a session,
default-deny and allow-dns both gave `web:open dns:ok`. NetworkPolicies are allow lists that add up,
and the chart's own `vc-work-vcluster` allows all traffic between synced pods. vcluster also warns
that synced policies keep a tenant's `ipBlock` peers and rules with no peers unchanged: "enable this
only where the platform boundary uses a control tenants can't override, such as an
AdminNetworkPolicy or a CNI-specific tiered policy" (same page).

**What changed.**
1. A Calico tier, `kubesec-labs` (kubesec-deploy `lab-cluster/manifests/tenant-tier.yaml`, order
   2000, `defaultAction: Deny`), comes after `calico-system` (100) and `kube-admin` (1000) and
   before `default` (1000000). `make lab-cluster` applies it
   (https://docs.tigera.io/calico/latest/reference/resources/tier).
2. On such a cluster, the driver applies `kubesec-labs.tenant-boundary` in every session namespace
   before the chart (`objects::tenant_boundary`). It is a Calico NetworkPolicy in that tier for every
   pod vcluster syncs (`has(vcluster.loft.sh/managed-by)`). Its only action is `Pass`, for what the
   chart's `vc-work-vcluster` allows elsewhere: the namespace's synced pods, the control plane in
   (any port) and out (8443, 1053), and the registry mirror (5000). Anything else meets the tier's
   Deny before Calico reads a policy of the learner's. Tiers that select an endpoint run in order,
   and "if no policies within a tier apply to endpoints, the tier is skipped"
   (https://docs.tigera.io/calico/latest/network-policy/policy-tiers/tiered-policy), so the
   platform's own pods are not affected. The control plane is matched with
   `!has(vcluster.loft.sh/managed-by)`, so a learner's pod cannot pass for it. Separately, vcluster
   rewrites a synced pod's `release` label (`release: vcluster` on a learner's pod arrived as
   `vcluster.loft.sh/label-vcluster-x-…`; measured).
3. That cluster gets `chart-tenant-policies.json` (`render.sh`): the same chart with
   `sync.toHost.networkPolicies.enabled: true`, and without `vc-work-vcluster`. vcluster's syncer Role
   then holds NetworkPolicy rights in the namespace, which the orchestrator's
   `kubesec-lab-environment` role now holds too.
4. `kubesec-default-deny` selects only pods without `vcluster.loft.sh/managed-by`, the platform's
   own. Selecting synced pods too would deny their traffic in the default tier, whatever the
   learner's policies allow. On kind nothing changes: `vc-work-vcluster` already selects every
   synced pod.
5. The driver reads the tier once (`tiers.projectcalico.org/kubesec-labs`). A 404 means no tier or no
   Calico v3 API, so learners' policies stay inert, as before. A 403 (an orchestrator role older
   than this decision) counts the same and is logged.
6. vcluster 0.38.1 ships its CoreDNS as `k8s-app: vcluster-kube-dns`, listening on 1053 behind a
   port-53 Service. With sync on, the usual allow-DNS policy (to `k8s-app: kube-dns`, port 53, as
   lab-03's hint says) is translated to that label and that port, which match nothing on the host,
   since a policy's port is the pod's port after the Service. So DNS stayed blocked whatever the
   learner wrote. `values.yaml` now replaces vcluster's CoreDNS objects through
   `controlPlane.coredns.overwriteManifests`. They are vcluster's own objects, read from a running
   virtual cluster, with three changes: the label `k8s-app: kube-dns`, port 53 (the container
   already has `NET_BIND_SERVICE`), and no `forward`. Labs are offline, so a name outside the
   cluster fails at once instead of after a timeout. Both chart variants carry it.
7. RBAC (kubesec-deploy `lab-cluster/rbac/orchestrator.yaml`): `get` on that one tier, cluster-wide.
   In session namespaces: `projectcalico.org` networkpolicies, plus `tier.networkpolicies` named
   `kubesec-labs.*`, which Calico's admission webhook checks when `projectcalico.org` is served by
   CRDs, as on the lab host (https://docs.tigera.io/calico/latest/network-policy/policy-tiers/rbac-tiered-policies).
   The orchestrator still writes only in `lab-*` namespaces (its ValidatingAdmissionPolicy).

**Measured** (scratch namespace built like a session from `chart-tenant-policies.json`, probes from a
learner's pod in virtual namespace `team-a`):

| learner's policies | web | virtual API | DNS | host DNS | host API | kubelet | internet 443 | other session | toolbox | registry |
|---|---|---|---|---|---|---|---|---|---|---|
| none | open | open | ok | fails | filtered | filtered | filtered | filtered | filtered | open |
| default-deny | closed | filtered | fails | fails | filtered | filtered | filtered | filtered | filtered | filtered |
| default-deny + allow-dns (kube-dns, 53) | closed | filtered | ok | fails | filtered | filtered | filtered | filtered | filtered | filtered |
| default-deny + allow egress on port 53 only | closed | filtered | ok | fails | filtered | filtered | filtered | filtered | filtered | filtered |
| allow everything, ingress and egress, `0.0.0.0/0` | open | open | ok | fails | filtered | filtered | filtered | filtered | filtered | open |

Without learner policies, the table matches the layout before this change, measured the same way.
"Filtered" means the probe timed out (Calico drops the traffic), not that the connection was
refused. A lookup of `example.com` fails at once. `make lab-cluster-verify` has a new line, `tenants`,
and it passes. It checks the tier (exists, before default, Deny), then puts pods labelled as synced
under the boundary. With the learner's allow-all, the learner reaches its own pod and the registry,
but not a synced pod in another namespace, a platform pod, the kubelet, or the API server. With the
learner's default-deny, it no longer reaches its own pod either.

— Why: lab-03, and the NetworkPolicy labs of the Kubernetes security track, are about learners'
policies taking effect. Before, isolation came from an allow list that learners could not change.
Now it comes from a tier they cannot write to. No learner policy can open anything beyond the tier,
and the tier passes no more than the chart's policy allowed. The probes give the same reach outside
the session as before. Inside it, the learner's own policies now take effect.
— Reverse: delete the tier (`kubectl delete tier.projectcalico.org kubesec-labs`). Sessions created
after an orchestrator restart get `chart.json`, with learners' policies inert again. Keep the
CoreDNS objects: they behave the same without sync. Re-read vcluster's CoreDNS objects when
vcluster's version changes (`render.sh`).

### D-179
DECISION (2026-12-21, step 14) — Limits for the test lab host, the VirtualBox VM "kuber" (8 vCPU /
19 GiB, nested virtualization, one node): the k8s pool takes 6 sessions at once
(`KUBESEC_LABS_K8S_CAPACITY=6`, up from the default 4). Warm pools hold at most 2 environments in
all, 1 each for two k8s labs. The linux pool runs no VMs there (D-176). The production lab host will
differ: bare metal, no nesting, other sizes. It gets the same measurement before its limits are set.

**Measured** with `make test-labs-capacity LAB_KUBECONFIG=… KUBESEC_CAPACITY_STEPS=1,2,4,6,8,10
CAPACITY_TEST=k8s_environments_at_once`, on an idle host with the images cached, 2026-12-21 03:22.
Each round asks for N environments at once and times each until Ready. With all of them up, it reads
the kubelet's summary and the pods' requests, then removes them all:

| at once | Ready: first / median / last | node working set | CPU in use | requests (CPU, memory) | pods |
|---|---|---|---|---|---|
| 0 (idle host) | | 5.5 GiB | 0.37 cores | 0.34, 2.8 GiB | 23 |
| 1 | 37.6 s | 5.8 GiB | 0.56 | 0.63, 3.3 GiB | 27 |
| 2 | 36.0 / 38.0 / 38.0 s | 6.3 GiB | 0.79 | 0.92, 3.7 GiB | 31 |
| 4 | 36.6 / 38.6 / 38.6 s | 7.1 GiB | 1.27 | 1.50, 4.6 GiB | 39 |
| 6 | 37.7 / 37.8 / 39.7 s | 7.8 GiB | 2.90 | 2.08, 5.5 GiB | 47 |
| 8 | 41.3 / 43.2 / 71.1 s | 9.0 GiB | 2.09 | 2.66, 6.3 GiB | 55 |
| 10 | 44.6 / 46.6 / 73.5 s | 9.9 GiB | 1.81 | 3.24, 7.2 GiB | 63 |

Removal took 12.1–21.1 s per round.

**Why 6.**
- Provisioning: up to 6 at once, every session was Ready as fast as one alone (37.6–39.7 s). At 8,
  one session took 71.1 s, and at 10, four took 69.7–73.5 s. Provisioning slows down from 8 on.
- Memory: an idle session adds about 0.44 GiB of working set (5.5 to 9.9 GiB for 10) and requests
  0.29 CPU and 0.44 GiB. A learner may use the template's limit on top (1 GiB in the seed labs). Six
  sessions under full learner load come to 5.5 + 6 × 1.44 = 14.1 GiB, 73 % of the 19.3 GiB
  allocatable, which keeps the 20 % reserve of `docs/labs-notes.md` (Capacity). Eight would be
  17.0 GiB (88 %).
- CPU and pods are not the limit here: requests stay under half of the 8 cores at 10 sessions,
  and 4 platform pods per session leave room under the kubelet's 110.

**Warm pools.** A warm environment saves the learner about 38 s and holds a slot and 0.44 GiB while
it waits, because the orchestrator makes warm environments only "while the kind has room" (D-132).
Two warm environments are a third of the slots. Put them on the labs that most learners open first;
the first lab of each Kubernetes track is the obvious pair.

— Why: the numbers above. The default 4 (D-126) was a guess.
— Reverse: set `KUBESEC_LABS_K8S_CAPACITY` and the templates' `access.warm_pool` back. On another
host, run the same test and redo the sums: the slowdown point, then memory at the template's limit
with 20 % free.

### D-180
DECISION (2026-12-21, step 14) — The checker's probe pods fit in a session, in room and in time.
- **Room:** the platform's allowance in a session's ResourceQuota counts what the namespace runs:
  control plane and CoreDNS (1 CPU each), toolbox and the learner's shell (0.5 each), and two probe
  pods at the LimitRange default (500m, 256 MiB), 4 CPU / 2.5 GiB of limits and 6 pods. It was
  3 CPU / 2 GiB and 3 pods. The template's `resources` stay the learner's share on top.
- **Time:** a `k8s` probe command gets 8 s (`PROBE_START`) on top of its 10 s, for its pod to start
  and wait first. A check's hard stop grows by the same 8 s, to 28 s.

**What happened.** The first real-stack run of lab-03 after D-178 graded the learner's default-deny
as `error` ("Tekshiruvni bajarib bo'lmadi: muhit javob bermadi") for both network checks. The
checker's log said "`sh` timed out" after 10.5 and 10.6 s. A probe is `kubectl run --rm -i` in the
session's virtual cluster. vcluster syncs the pod and gVisor starts it. The pod sleeps 3 s
(`PROBE_WAIT`, D-148), then runs `timeout 6 nc …` or `timeout 6 nslookup …`. Two causes, measured
on the lab host:
- In a scratch session without a quota, the pod started and answered in 1.1 s with no policy.
  Under the learner's default-deny, where the name lookup goes unanswered, `nc` took 11.8 s and
  `nslookup` 11.1 s. Before D-178 learners' policies changed nothing on the host, so no probe's
  lookup was ever blocked there.
- With 8 s more, the rerun still timed out, after 18 s. In the real session the probe pods stayed
  Pending in the virtual cluster with no node: the quota's `limits.cpu` was 4/4. The control
  plane, CoreDNS, toolbox and shell held 3 CPU, and lab-03's two pods (`web`, `test`) took the
  learner's 1 CPU at the LimitRange default. The old allowance left out the shell (added in step
  13) and the probes. lab-03 was the first lab with probe pods to run on the vcluster driver; the
  earlier real tests used a namespace on the host without that quota
  (`bins/lab-checker/tests/real.rs`).
- `kubectl run --overrides` cannot give the probe container small resources alone: it replaced
  the whole containers array (the image and command were gone in a client dry run). So probes take
  the default, and the allowance counts them.

— Why: a blocked lookup is what a correct default-deny produces, and the checker must read it as
blocked. The probe pod's start and wait are the vantage point's cost, not the command's, so the
contract's "10 s unless the check says otherwise" still holds for the command. The quota keeps a
session's limits bounded; the allowance only counts the platform's own pods correctly.
— Reverse: drop `PROBE_START` and set the allowance back; then keep probe pods per `from` across a
run instead (one start per run), or give them explicit small resources in a full container
override.

### D-181
DECISION (2026-12-21, step 14 part 2) — The lab catalogue lives in `labs/`, one file per lab, and
each lab states its place and its readiness in a `catalogue` block.
- `catalogue`: `track` (ten tracks; the track fixes the environment kind: `k8s-basics`,
  `k8s-security` and `opentofu` run in `k8s`, the other seven in `linux`), `difficulty`
  (`easy`, `medium`, `hard`), `estimated_minutes`, `tags`, `prerequisites` (lab ids), and `status`:
  `ready` or `draft` with a `draft_reason`. The schema states the fields and that a draft has a
  reason and a ready lab none; the validator states that the track fits the kind, that a lab is not
  its own prerequisite, and that a playground is no catalogue lab. *Amended by D-186: each lab
  chooses its kind; the track no longer fixes it.*
- Every `labs/*.yaml` is a seed lab: a build script embeds them all (`SEED_LABS`), sorted by file
  name, and `crates/labs/tests/catalogue.rs` checks that each has a `catalogue` block, that its
  prerequisites exist, and that a `ready` lab has an end-to-end spec
  (`bins/lab-checker/tests/catalogue/<id>.yaml`: two solutions and one wrong, with the check the
  wrong one fails).
- `ready` means that spec passed on the real lab host (`make test-labs-catalogue`): each run a fresh
  session, set up by the orchestrator's own code, the learner's script in the learner's shell as
  the learner, graded by the checker's own code; both solutions pass, the wrong one stays below
  `pass_points` and its check fails with the template's own message. Solutions live only in the
  specs.
- Publishing is unchanged (D-127) *(amended by D-188: the dev stack publishes `ready` labs only)*:
  production imports every seed lab as `draft` and an administrator publishes; only the dev stack's `KUBESEC_DEV_AUTOPUBLISH_LABS` publishes, and it
  still publishes every seed lab, ready or not, because the fake-driver tests and the dev stack use
  the linux seed lab, which is a draft on this host (D-176). The catalogue's `status` is the
  author's record of the end-to-end test, kept honest by the test above.
- The three step-13 seed labs got their block and a new version each (a changed template is a new
  version), and their images are now pinned by digest. So is the checker's default probe image
  in vcluster sessions (`busybox:1.38` through the registry mirror, `PROBE_IMAGE` in
  `crates/lab-drivers/src/vcluster/mod.rs`): a tag the mirror re-pulls could change what grades.

— Why: authors add a lab by adding a file, and nobody can mark a lab ready without a spec that
proves it; the kind of a track never varies, so a mismatch is an authoring error. Publishing stays
a human decision in production.
— Reverse: drop the `catalogue` block (optional in the schema, so templates without it stay
valid), and list the seed labs by hand again in `adapters/templates.rs`.

### D-182
DECISION (2026-12-21, step 14 part 2) — An `access` behaviour probe grades RBAC by asking the API
server: `kubectl auth can-i <verb> <resource> [-n <namespace>] --as=<subject> --quiet` with the
checker's credentials (cluster-admin of the session's virtual cluster, which may impersonate).
Exit 0 is allowed, 1 denied, anything else the checker's own problem (`error`).
- Fields: `target` (a verb and a resource, as `can-i` takes them: `list pods`,
  `get secrets/db-password`, `create deployments.apps`), `subject`
  (`system:serviceaccount:<ns>:<name>` or a user), `namespace` (cluster scope without it). `k8s`
  labs only.
- RBAC labs grade the authorizer's answer, never the Role and binding objects: a Role, a
  ClusterRole bound by a RoleBinding, or an aggregated role all pass when the access is right.
  ([kubectl auth can-i](https://kubernetes.io/docs/reference/kubectl/generated/kubectl_auth/kubectl_auth_can-i/):
  "Check whether an action is allowed", with `--as` and `--quiet`, "just return the exit code".)

— Why: "grade the result, never the commands". The authorizer's decision is the result an RBAC
task asks for, and it cannot be faked from the learner's shell.
— Reverse: grade RBAC objects with `policy` checks (Rego over Roles and bindings), which must then
know every way to grant the same access.

### D-183
DECISION (2026-12-21, step 14 part 2) — OpenTofu labs (track 9) grade what OpenTofu changed through
the API server: the objects, their values, and the field manager that set them.
- The checker's `kubectl get` (checks `k8s_resource` and `policy`) asks for `--show-managed-fields`,
  since kubectl leaves them out of JSON by default ("If true, keep the managedFields when printing
  objects in JSON or YAML format", `kubectl get --help`, kubectl 1.36). A policy reads
  `metadata.managedFields`.
- Measured on the lab host (OpenTofu 1.13.12, hashicorp/kubernetes 3.6.0, 2026-12-21):
  - the typed resources (`kubernetes_config_map_v1`, …) write as manager `HashiCorp` (Update);
  - `kubernetes_manifest` writes as `Terraform` (Apply);
  - the kubernetes backend keeps the state of workspace `default` in Secret
    `tfstate-default-<secret_suffix>`, written as manager `OpenTofu`, with a lock Lease beside it.
    The state inside is gzip, so a policy checks the Secret's name and its writer, not the state;
  - kubectl writes under its own `kubectl-…` names;
  - under server-side apply a manager that owns no field keeps no entry: a Namespace applied
    with `kubernetes_manifest` and only a name shows no `Terraform` (measured in a session). So
    a `by-tofu` check names a field OpenTofu sets, such as a label or a data key;
  - in a session, vcluster's syncer rewrites a virtual Service's managedFields and only its own
    entry (`vcluster`) stays (measured), so `by-tofu` checks Deployments, ConfigMaps, Secrets
    and Namespaces, and an `http` check grades a Service by what it does.
- A track 9 lab's points need fields OpenTofu set (a `by-tofu` policy), so the same objects made or
  fixed with kubectl do not pass. A learner can claim a manager name only on purpose (`kubectl
  --field-manager`). The values carry the per-session seeds.
- regorus is built with its `base64` feature (`data-encoding`, already in the lockfile), so a policy
  can read a Secret's value with `base64.decode`.
- Offline providers:
  - the k8s track image carries hashicorp/kubernetes 3.6.0, random 3.9.1, local 2.9.1 and null
    3.3.2 in a filesystem mirror, and its tofurc allows nothing else (kubesec-deploy
    `lab-images/k8s`);
  - `tofu init` works with no internet, and asks for a version the mirror lacks fail
    (tofu-fix-broken uses that);
  - `provider "kubernetes" {}` connects in-cluster with the learner's token, measured in a session;
  - the kubernetes provider unpacks to 66 MB, so each lab uses one working directory, well inside
    the learner's 256 MiB home.

— Why: "grade the result, never the commands". What OpenTofu changed in the cluster is the result of
an OpenTofu task. The field manager tells it apart from kubectl's, without reading the learner's
files or state, which the learner controls.
— Reverse: drop the flag and the `by-tofu` checks, and grade OpenTofu labs by the objects' values
only; kubectl solutions then pass too.

### D-184
DECISION (2026-12-21, step 14 part 2) — The learner's shell has a kubeconfig. The k8s track image's
login profile writes `~/.kube/config` from the in-cluster values when `KUBECONFIG` is unset and the
file does not exist:
- the server from `KUBERNETES_SERVICE_HOST` and `KUBERNETES_SERVICE_PORT`;
- the mounted CA (`certificate-authority`);
- the mounted token by path (`tokenFile`);
- the mounted `namespace` file.

The catalogue's end-to-end test runs the learner's scripts as a login shell (`bash -l -s`), as the
terminal is (`bash -l`).
- **What happened.** In catalogue run 4 (sec-rbac-audit), `kubectl auth can-i list secrets -n
  kube-system --as=system:serviceaccount:tools:<name>` in the shell went to `localhost:8080` and
  failed, while `kubectl get` worked.
  - Without a kubeconfig, kubectl uses the in-cluster configuration only while the merged
    configuration equals the default one, and `--as` changes it. In client-go
    `tools/clientcmd/merged_client_builder.go`, `DeferredLoadingClientConfig.ClientConfig` returns
    `if !config.loader.IsDefaultConfig(mergedConfig) { return mergedConfig, nil }` before it checks
    `config.icc.Possible()`; `IsDefaultConfig` in `loader.go` compares with `reflect.DeepEqual`.
  - With the file, the same command reached the virtual API server: it answered `no` for a missing
    account (measured in a session).
- **What the file holds.** The fields come from the kubeconfig reference
  (https://kubernetes.io/docs/reference/config-api/kubeconfig.v1/). The token is the shell's
  learner token, as before, so nothing new is granted. The file belongs to the learner (mode 600, in
  the home emptyDir), so `kubectl config set-context --current --namespace=…` works too.
- **Where it is written.** The toolbox (the checker's kubectl) sets `KUBECONFIG=/kube/config`, so
  the profile writes nothing there. A non-login `kubectl exec … -- kubectl` keeps the in-cluster
  configuration.
- **The image.** kubesec-deploy `lab-images/k8s/profile.sh`; image `lab-k8s@sha256:1cf69ee9…`
  (tag `2026.12.21.2`), Trivy unchanged (C0 H16 M11). Every catalogue lab ran again on it (run 5).

— Why: an RBAC audit is checked with `kubectl auth can-i --as`, and the terminal must behave like
any kubectl with a kubeconfig. The test runs scripts the way the terminal does; otherwise it would
not see the file.
— Reverse: drop the profile's block and rebuild the image. Learners then pass `--server`,
`--certificate-authority` and `--token` themselves to impersonate.

### D-185
DECISION (2026-12-21, step 14 part 2) — In a `k8s` session every namespace is Pod Security
`baseline`, and labs do not rely on any other level's namespace labels. vcluster's
`policies.podSecurityStandard: baseline` (`crates/lab-drivers/src/vcluster/values.yaml`) stays.
- **What vcluster does (measured in a session; the docs don't say).** vcluster labels every
  namespace of the virtual cluster `pod-security.kubernetes.io/enforce=baseline` and
  `warn=baseline` (both versions `latest`), and puts the labels back when they change:
  - a namespace applied with `enforce: restricted` had `enforce: baseline` when the checker read it;
  - a learner's `kubectl label --overwrite ns secure pod-security.kubernetes.io/enforce=restricted`
    was answered `namespace/secure labeled`, and the label read `baseline` 5 s later;
  - `default`, `kube-system`, `kube-public`, `kube-node-lease` and `secure` all read `baseline`;
  - vcluster's page for the setting
    (https://www.vcluster.com/docs/vcluster/configure/policies/pod-security-standard) says only
    that "Pod security standards prevent Pods from starting if they request permissions beyond
    what's allowed".
- **Why the setting stays.** It is one layer of isolation, besides the host namespace's own
  `baseline` and gVisor, and isolation is never weakened.
- **sec-pss-restricted (version 2)** grades the result another way:
  - **The pod template.** The Deployment's pod template is checked against the restricted
    profile's controls with Rego. The controls are those in the "Restricted" table of
    https://kubernetes.io/docs/concepts/security/pod-security-standards/: privilege escalation,
    non-root, non-root user, seccomp, capabilities and volume types.
  - **The rollout and the page.** The rollout must be finished, and the page must answer through
    the Service.
  - **The learner's check.** Learners check their work with the API server's dry run: `kubectl
    label --dry-run=server --overwrite ns secure pod-security.kubernetes.io/enforce=restricted`
    lists the pods that would violate the level, and why. Measured: `existing pods in namespace
    "secure" violate the new PodSecurity enforce level "restricted:latest"` and `allowPrivilegeEscalation
    != false, unrestricted capabilities, runAsNonRoot != true, seccompProfile`. The dry run stores
    nothing, so vcluster has nothing to rewrite. Its warnings also name pods that are still
    terminating, so the lab's pods stop within 2 s.
  - Version 1 graded the namespace's label and refused a non-compliant probe pod. Both failed for
    every solution in catalogue run 4.
- **pss-fix-privileged is unaffected.** Its namespace is `baseline`, as the platform keeps it.
- **Kept (the user's answer 3, 2026-12-21).** vcluster's `baseline` enforcement stays. Version 3 of
  sec-pss-restricted tells the learner plainly, in the description and in the first task, that
  the check reads the pod spec against the restricted rules and not the namespace's label.

— Why: grade the result. What a restricted task asks for is a pod spec that the restricted level
admits, and running pods that keep working. In these sessions the namespace label cannot hold
`restricted`, so it is not part of the result.
— Reverse: a lab that enforces `restricted` for real needs sessions without vcluster's
`podSecurityStandard`. Isolation would then rest on the host namespace's `baseline` and gVisor.
That is a decision about isolation, not about one lab.

### D-186
DECISION (2026-12-21, step 14 part 2, the user's answers 1 and 2; amends D-181) — Each lab chooses
its environment kind; the track no longer fixes it. Bash scripting (track 2) and Git (track 3) are
written now as `k8s` labs: the learner works in the session's shell pod, on the current lab host.
- The validator no longer ties a track to a kind (`Track::kind` is gone). Everything else in
  D-181 stands: the `catalogue` block, the specs, and "ready only after the real-host e2e".
- Labs that need a machine of their own (systemd units, users, firewalls, disks) stay `linux` and
  are not written yet. They will run on the user's bare-metal Ryzen server later; this host is a
  VirtualBox VM and runs no lab VMs (D-176).
- The shell image gains what these tracks use (kubesec-deploy `lab-images/k8s`, tag
  2026.12.21.3): `git` and `git-daemon` 2.56.1, and the GNU `coreutils`, `grep`, `sed`, `gawk`,
  `findutils` and `diffutils` in place of busybox's, so that a learner's script behaves as on
  any Linux machine. `/etc/gitconfig` gives every commit an author (`Talaba
  <talaba@lab.local>`) and `main` as the default branch; a learner's `--global` settings win
  (git-config(1), "FILES"). Trivy: C0 H16 M11, unchanged; every HIGH is in the kubectl and tofu
  binaries.

— Why: Bash and Git need a shell, files and processes, not a machine. A pod gives them that, starts
in about 40 s instead of a VM's minutes, and runs on the host we have. The kind of a lab follows
what it teaches, not the name of its track.
— Reverse: the validator rule comes back in `catalogue()` if tracks must again be one kind. A Bash or
Git lab can move to `linux` by changing `kind` and its checks (`script_test` works in both kinds).

### D-187
DECISION (2026-12-21, step 14 part 2) — In a `k8s` session, the `Sandbox` principal is a
throw-away pod of the shell image. `script_test` works in `k8s` sessions through it. A new check,
`probe_script`, runs the lab's own script there. A new built-in, `{shell_image}`, names the image
for a lab's own workloads.
- **The sandbox pod.** It is created by `kubectl run --rm -i` in the virtual cluster's `default`
  namespace, from the toolbox. `crates/lab-drivers/src/vcluster/remote.rs` holds
  `checker_argv`, `sandbox_request` and `sandbox_output`; `objects::sandbox_overrides` holds the
  pod spec. The pod:
  - runs the shell image, as the learner's Unix user (uid/gid 1000, `HOME` and working directory
    `/home/student`, a 64 MiB `emptyDir`), with no ServiceAccount token, no service links,
    `allowPrivilegeEscalation: false`, all capabilities dropped and seccomp `RuntimeDefault`;
  - has the request's memory as its limit and 500m CPU;
  - is under gVisor, like every synced pod.
  The overrides are a strategic merge (`--override-type=strategic`), so the container keeps
  `kubectl run`'s image and command (`kubectl run --help`, v1.36.8: "The method used to override
  the generated object: json, merge, or strategic").
- **Timing.** The command runs as `timeout -k 1 <seconds>` inside the pod, so its seconds do not
  include the pod's start. The toolbox gives the whole command `SANDBOX_START` (15 s) more. In
  `timeout`'s own words (coreutils 9.11 `--help`): "124 if COMMAND times out". Exit 124 is
  reported as `timed_out`; the GNU manual page was unreachable from here, and the code was
  measured in the image instead (124 on timeout, the command's own code otherwise). `grade.rs`
  `hard_stop` adds `SANDBOX_START` once per script case.
- **Standard input.** The pod first reads all of its standard input into a file, then prints a
  start mark, then runs the command with that file as its input. With `-i`, `kubectl run` sets
  `stdinOnce`. The API reference for `stdinOnce` says: "stdin is opened on container start, is
  empty until the first client attaches to stdin, and then remains open and accepts data until
  the client disconnects, at which time stdin is closed"
  (https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/). So the command
  starts only after `kubectl` has attached, and its output reaches the attached streams. A pod
  that ends before the attach never happens; in that case `kubectl run` would print the logs,
  with standard error mixed in. The driver always sends a standard input that ends (empty when the
  check has none).
- **The start mark.** Standard output without the mark means that the command never ran: the pod
  was refused (quota), did not start, or `kubectl` failed. The driver reports that as an
  environment error (`LabExec`, so the check ends `error`, "not your fault"), never as the
  learner's failing result.
- **`script_test` in `k8s`.** The `path` is the learner's script in their shell's home
  (`/home/student/…`; the validator refuses other paths in a `k8s` lab). The checker reads the
  script with `kubectl exec` into `default/shell`, as base64:
  - 126 when it is not an executable file: "topilmadi yoki ishga tushirib bo'lmadi", as on
    `linux`;
  - 125 when it is larger than 32 KiB: "juda katta";
  - another code is an `error`.
  Each case then writes the script at the same path in a new sandbox pod and runs it there with
  the case's arguments and standard input. Nothing of the learner's shell takes part: no
  background job, alias or file there can change what a case sees. A script reads only its
  arguments and standard input, and the lab text says so. Hidden cases are seeded, so the only
  way to print the right output for them is to compute it.
- **`probe_script`** (`k8s` only; fields `script`, `expect` as a script case's (default: exit 0),
  `limits`). It runs `bash -c <script>` in a sandbox pod, with placeholders filled. It looks at
  what the learner built from outside their shell. A Git lab clones the session's Git server and
  checks the history the learner pushed. It is graded like a script case; its default message is
  "Natija kutilganidek emas.", and labs give their own `fail_message`. The learner sees only its
  title (default "Natija tashqaridan tekshiriladi"), never the script.
- **`{shell_image}`** is the image of the learner's shell (`KUBESEC_LABS_SHELL_IMAGE`; default the
  mirror's `alpine/k8s`, `labs::seed::shell_image`). The orchestrator fills it in `setup` and the
  checker in checks, as `{registry}`. A Git lab's server pod runs it, so the server's `git` is
  the learner's.
- **Limits of the guarantee.** The learner is cluster-admin of their own virtual cluster, and the
  sandbox pod runs there. A learner who writes an admission webhook could change the pod, as with
  probe pods (D-148). A changed pod still has to print the right output for seeded inputs it has
  never seen, so it still has to solve the task.

— Why: the learner's script runs where nothing of theirs can reach the run, with the image their
shell has, and under the same limits and isolation as every session pod. The checker's own
scripts (clone, inspect) need the same: a fresh place that holds only what the learner published.
`kubectl run` from the toolbox is what probes already do (D-148, D-180), so no new rights or
components are needed.
— Reverse: remove the `Sandbox` arm of `checker_argv` (vcluster sessions then refuse it again, as
before) and the `probe_script` check; `{shell_image}` is harmless on its own.

### D-188
DECISION (2026-12-21, step 14 part 2, the user's answer 6; amends D-181's publishing bullet) — The
dev stack's autopublish (`KUBESEC_DEV_AUTOPUBLISH_LABS=true`) publishes only seed labs whose
catalogue status is `ready`. A draft is imported as a draft there too, for an administrator to
test and publish. Production is unchanged: every seed lab arrives as a draft (D-127).
- `import_seed_labs` reads the lab's `catalogue.status`; the other conditions stay (the
  `(id, version)` is new and the template has no published version yet).
- The admin import test now expects the ready labs published and the drafts left as drafts
  (`logs-find-crash` is a draft on this host, D-176). The checker's run tests start sessions on
  the template's latest version directly and need no publishing.
- The frontend stack test of lab-01 (`logs-find-crash`, the linux seed lab on the fake driver)
  first publishes it in the admin app as `admin@kubesec.example`, through the template page's
  "Nashr qilish" (e2e/stack/lab-page.ts `publishSeedLab`). That is what an administrator does
  with a draft.

— Why: a lab is `ready` only after its end-to-end test passed on the real host (D-181). The dev
stack should show learners those labs and no others, so a draft never reaches a learner by
default, not even in development.
— Reverse: drop the `ready` condition in `import_seed_labs`; the stack test's publish step is then
a no-op (it publishes only a draft).

### D-189
DECISION (2026-12-21, step 14 part 2, the user's answer 5) — A weekly scheduled job in
kubesec-deploy rebuilds the k8s track image, scans it and the workload images with Trivy, and
reports new releases and fixes for kubectl, OpenTofu and nginx (and busybox, the other workload
image). The workflow is `.github/workflows/lab-images.yml` (Mondays 05:17 UTC, and
`workflow_dispatch`); the same check runs locally as `make lab-images-check`.
- **Sources**, all official and none needing a token:
  - kubectl: Kubernetes' per-minor release channel `https://dl.k8s.io/release/stable-1.36.txt`
    (it answered `v1.36.8`, our pin, on 2026-12-21);
  - OpenTofu: the release tags of `github.com/opentofu/opentofu` through `git ls-remote`. The
    GitHub REST API refused unauthenticated requests from here (403), and tags need no token;
    get.opentofu.org's `api.json` agreed (1.13.12, our pin);
  - the workload images: Docker Hub's token and a `HEAD` on the tag's manifest, whose
    `Docker-Content-Digest` is the index digest
    (https://distribution.github.io/distribution/spec/api/). It matched `skopeo inspect` for
    `nginx:1.30-alpine` and our pinned digests for both images.
- **The pins** are read from where they live: `ARG KUBECTL_VERSION` and `ARG TOFU_VERSION` in
  `lab-images/k8s/Containerfile`, and a new `lab-images/workloads.lock` for the workload images.
  The templates keep their own digests; the docs say to change both together.
- **When it fails.** The job fails when something can be updated: a newer kubectl or OpenTofu
  patch, a new image behind a workload tag, or an Alpine package of the track image with a fixed
  version. Findings inside the kubectl and tofu binaries are reported without failing: only their
  next release fixes them, and that release is what the check reports. Measured on 2026-12-21:
  everything current; the report lists 28 findings with a fix in the binaries and 19 in the pinned
  nginx (busybox and zlib in its Alpine 3.24.4), none of them fixed yet in the tag's current image.
  A copy with kubectl pinned at 1.36.7 reported the update and exited 1.
- **Security.** The workflow is read-only (`contents: read`), pushes nothing and reaches no lab
  host. Actions are pinned by commit SHA, and Trivy 0.77.0 by its tarball's SHA-256 from the
  release's checksums file. actionlint passes.
- kubesec-deploy has no remote yet, so the schedule starts once it is pushed to GitHub.

— Why: the image pins only change when someone looks. A red scheduled run is the cheapest
reminder, and it fails only on what we can act on now.
— Reverse: delete the workflow and the make target; the pins and `build.sh` do not depend on them.

### D-190
DECISION (2026-12-21, step 14 part 3, the owner's answer 2) — A Git lab (track 3) runs its own
Git server inside the session: `git daemon` from the track image, with pushes allowed and no
authentication. The checker grades what the server holds, never the learner's clone.
- **The server.** The lab's `setup` applies, in the virtual cluster:
  - a namespace `git`;
  - a ConfigMap `repos` with an `init.sh` that builds the bare repositories under `/srv/git` (fixed
    `GIT_AUTHOR_DATE`/`GIT_COMMITTER_DATE`, seeds where the learner must find or produce something);
  - a Deployment `server` of `{shell_image}` (uid 1000, no token, all capabilities dropped, an
    `emptyDir` of 64 MiB) running `git daemon --reuseaddr --base-path=/srv/git --export-all
    --enable=receive-pack --listen=0.0.0.0 --port=9418 /srv/git` (labs the learner only reads leave
    out `--enable=receive-pack`);
  - a Service `git` on 9418.
  The learner clones `git://git.git.svc.cluster.local/<repo>.git` (a `run` of setup does it into
  their home). The track image has `git-daemon` 2.56.1 (kubesec-deploy `lab-images/k8s/`).
- **No authentication.** git-daemon's receive-pack is "disabled by default, as there is no
  authentication" and "solely meant for a closed LAN" (https://git-scm.com/docs/git-daemon). A
  session is that closed network: the tenant boundary (D-178) lets a session's pods reach only the
  same session's pods, the control plane and the mirror, so nobody outside the session can reach
  port 9418. Only the learner, who may change the repository anyway, can push.
- **Grading.** `probe_script` (D-187) clones the server in a sandbox pod and tests the outcome:
  file contents with seeded values, `git merge-base --is-ancestor`, commit subjects in order,
  `git check-ignore`, a mirror clone for "in no branch or tag". A merge and a rebase that give the
  same history both pass. Answers found in the history are `answer` checks with seeded `expect`.
- **Limits.** The repositories live in the pod's `emptyDir`. If the pod is recreated, `init.sh`
  builds them again from the seeds, and what the learner pushed is gone (a container restart keeps
  them). The learner is cluster-admin of their virtual cluster and can edit the server's bare
  repository by hand; the result is graded the same way, so that is still doing the task.

— Why: a real remote is what Git tasks are about (push, force-push, tags, branches), and it must
work offline. `git daemon` is in the image the session already pulls, needs no second image, no
credentials and no new platform component, and the session's network boundary already gives the
isolation an unauthenticated push needs.
— Reverse: an SSH or HTTP smart server with per-session credentials (another image, keys in the
session); the labs' checks stay the same, only the URL and setup change.

### D-191
DECISION (2026-12-21, step 15, the learners' lab catalogue) — `/play` gets a "Topshiriqli lablar"
tab, fed by one learner endpoint, `GET /api/v1/labs/catalogue`. A catalogue lab now starts on its
own, without a lesson.
- **The design.** The brief asks for the page "exactly as the new Labs design board". That board
  was not found: not in `~/code/Kubesec/design`, not in `kubesec-ui-design-v2.3.zip` (it has
  Playgrounds, Lab and LabStates only), not in the user's claude.ai artifacts, and not in the
  step 13 boards. The Figma connector needs the user's authorisation. The page is therefore built
  from the brief's text in the v2.3 design system (the Playgrounds and Dashboard boards' hero,
  tab strip, cards, badges and segmented controls). It should be checked against the board once
  the board is available.
- **One answer for the tab** (`LabCatalogue`):
  - `stats`:
    - passed and total catalogue labs;
    - labs in progress;
    - `monthPoints`, the KUBE points catalogue labs earned this UTC month (D-192);
    - `dailyMinutes`, the daily limit (`daily_minutes_per_user`);
    - `minutesLeftToday`, from the same `seconds_left_today` the start check uses.
  - `active`: the caller's newest live session (any purpose but `test_run`) as a `LabSession`, for
    the banner.
  - `tracks`: the tracks with published labs, in D-181's order. Each has its labs (easy first,
    then shorter first), passed/total, and `course`.
  - `upcoming`: the tracks with no published lab yet ("Tez orada").
- **Which labs.** A catalogue lab is a published template that has a `catalogue` part and is not a
  playground. Its catalogue status (`ready`/`draft`) decides only what the dev stack publishes
  (D-188). A draft that an administrator publishes by hand is offered like any other lab.
- **Status per learner**, over their `lesson` and `catalogue` sessions of the template:
  - `passed` ("Bajarildi"): a session passed;
  - `in_progress` ("Jarayonda"): a session exists and none passed;
  - `new` ("Yangi"): no session.

  `sessionId` is the newest live session of that lab, so "Davom etish" opens it. Without one, the
  button starts a new session.
- **Environment on the card.**
  - A `linux` session is "Linux".
  - A `k8s` session of the k8s-basics, k8s-security, OpenTofu or observability track is
    "Kubernetes".
  - Any other `k8s` session (Bash, Git) is "Konteyner": the learner works in the shell
    container.

  `template::environment` holds the rule.
- **"Kurs sifatida o'tish".** A track links the published course whose lab lessons run the most
  of the track's labs. A tie goes to the first course in catalog order. Without such a course
  there is no link. `CatalogQueries::published_course_labs` gives the lessons.
- **Starting.** `POST /labs/sessions` without `lessonId` starts a playground as before, and now
  also a catalogue lab, with the new purpose `catalogue` (migration 0005 widens the check). The
  plan check, the daily minutes, the one-live-session limit and the e-mail check apply as for any
  session. A template that is neither a playground nor a catalogue lab still answers 422
  `lab-lesson-required`. Catalogue sessions run checks like lesson sessions. The admin template
  figures (median minutes, pass rate) now count catalogue sessions as well as lesson sessions,
  in both `GET /admin/labs` and `GET /admin/labs/templates`.

— Why: one request gives the page its numbers without a waterfall. Deriving status, environment
and course from data that already exists needs no new fields in the 51 lab files and no admin
screen. Letting catalogue labs start on their own is what a catalogue is for. A learner must not
need a course to practise.
— Reverse: drop the route and the `catalogue` arm of the start handler (sessions already started
keep their purpose; the check constraint can stay). The course link or the environment can become
explicit fields of `catalogue` if the derived rules turn out wrong.

### D-192
DECISION (2026-12-21, step 15) — The first pass of a catalogue lab earns KUBE points by
difficulty: easy 20, medium 30 (a lesson's lab is 30), hard 50 (`Difficulty::kube_points`).
- **Once per learner and lab.** The checker records the first pass of a `catalogue` session in
  `labs.awards` (primary key user and template), in the pass's own transaction. Only when that
  insert adds a row does it write `lab.passed` to `labs.outbox` (`api/events/lab.passed.v1`). So
  a second pass, a pass of a newer version, or two sessions racing earn nothing more.
- **Gamification** consumes `lab.passed` like `lesson.completed`:
  - it credits `points` with reason `lab.passed`;
  - it grants `first-lab` and counts the day towards the streak;
  - it updates the leaderboards.

  The worker now relays the `labs` outbox.
- **No double counting with lessons.** A lesson's lab keeps earning its lesson's 30 points through
  `lesson.completed`, and its pass does not award the catalogue points. A pass in a lesson still
  shows the lab as "Bajarildi" in the catalogue.
- **"Kube ball from labs this month"** is the sum of `labs.awards` since the start of the UTC
  month (the month gamification's leaderboard uses). The labs module answers it from its own table
  and never reads gamification's schema. The ledger gets the same amounts once the relay delivers
  the event.
- `/me/stats` `labs` still counts verified lab lessons (learning). Counting catalogue passes there
  too is left for later (done in D-193).

— Why: the stats row shows KUBE from labs, so passing a lab has to earn KUBE that the leaderboard
also counts; a number only the catalogue shows would mislead. The difficulty scale keeps a medium
lab equal to a lesson's lab. A table of awards makes the "once" rule hold under retries and races.
— Reverse: stop emitting `lab.passed` (the checker's `award_first_pass` call). The ledger keeps
what it credited; delete the `lab.passed` rows to take them back, then rebuild the leaderboards.

### D-193
DECISION (2026-12-21, step 16) — `/me/stats` `labs` counts the catalogue labs a learner passed
too. The catalogue adds two numbers that the v2.4 Labs board shows: all KUBE earned from labs, and
how many labs each coming track has in preparation.
- **`/me/stats` `labs`** is the sum of two counts:
  - the lab lessons verified (learning's `labs_completed`, as before);
  - the `lab.passed` credits in gamification's own `points_ledger`.

  D-192 emits `lab.passed` once per learner and lab, so a catalogue lab counts once, however
  often it is passed again. A lab passed both in a lesson and in the catalogue counts twice: the
  two are separate passes, and the lesson pass earns no catalogue points. Every difficulty earns
  points, so every catalogue pass has its ledger row. The count follows the relay: a pass counts
  once its event arrives.
- **`LabCatalogue.stats.points`** is the sum of the learner's `labs.awards`, of every month. This
  is the tile "LABLARDAN KUBE BALL". `monthPoints` stays the month's share ("shu oyda +N").
- **`LabCatalogue.upcoming`** is now a list of `{ track, preparing }`. `preparing` counts the
  templates of that catalogue track that have a `draft` or `testing` version, have no published
  version, and are not playgrounds. A lab that is only `disabled` is not coming, so it does not
  count. The board shows the number as "[N] ta lab tayyorlanmoqda". A track with no labs at all
  has 0.

— Why: the dashboard's lab count should include the labs a learner passed in the catalogue
(D-192 left this for later). Gamification reads only its own ledger, so no module reads another
one's schema. The two catalogue numbers are the board's.
— Reverse:
- drop `catalogue_lab_passes` from the `labs` sum;
- drop `points` from the stats;
- turn `upcoming` back into a list of tracks (the web reads `track` from each item).

### D-194
DECISION (2026-12-21, step 18) — Local image builds compile once, keep their caches and use a
fast Cargo profile. The owner's report: a local `make up` took about 30 minutes. The Dockerfile
cooked the dependencies with cargo-chef once per binary (`ARG BIN` came before the cook), in
release, and then compiled the workspace again for each of the five images.
- **One builder for five binaries.** The builder stage runs one `cargo build` with the five
  `--bin`s and copies them to `/out`. It does not declare `BIN`, so the other four images take the
  stage from the layer cache; the final stage copies `/out/${BIN}`. cargo-chef is gone.
- **Cache mounts.** `RUN --mount=type=cache` for Cargo's home (crate registry and git checkouts;
  one `CARGO_HOME`, so concurrent builds share Cargo's lock) and for `target/`, as in Docker's
  Rust example ([Optimize cache usage](https://docs.docker.com/build/cache/optimize/), "Rust").
  In kubesec-frontend: the pnpm store (already) and each app's `.next/cache`, where Next.js 16.3+
  keeps Turbopack's build cache by default
  ([turbopackFileSystemCache](https://nextjs.org/docs/app/api-reference/config/next-config-js/turbopackFileSystemCache):
  "Containerized builds … do not carry `.next/cache` over unless you cache or mount it
  explicitly"). Podman runs these mounts: Containerfile(5) of containers-common documents
  `RUN --mount=type=cache` with `id`, `mode`, `ro`/`rw`, `uid`, `gid` and `from`, and
  podman-image-prune(1) `--build-cache` removes them. Where Podman keeps them is not documented;
  measured here: `$TMPDIR/buildah-cache-<uid>` of the Podman service (`/var/tmp` by default).
  Docker keeps them "in the builder's local storage"; they persist "between builder invocations
  without invalidating the instruction cache" (same page).
- **The toolchain in a layer of its own.** `rust-toolchain.toml` (rustfmt and clippy) is copied
  and installed before `COPY . .` (`rustup toolchain install`, which installs "by default the
  active toolchain": its `--help`, rustup 1.29.4). Before, rustup downloaded the two components in
  every build step that ran cargo (six times in a `make build`), so a rebuild needed the network.
- **`[profile.fast]`** (Cargo.toml) inherits `release` and sets `opt-level = 1`,
  `debug = "line-tables-only"`, `lto = "off"`, `codegen-units = 256`, `incremental = true`
  ([Cargo profiles](https://doc.rust-lang.org/cargo/reference/profiles.html): `lto = false` is
  still "thin local LTO", `"off"` disables it; release defaults are opt-level 3, 16 codegen units,
  not incremental). Release semantics stay: no debug assertions or overflow checks. kubesec-deploy
  builds with `CARGO_PROFILE=fast` (`KUBESEC_CARGO_PROFILE` in its `.env`); the Dockerfile's
  default, and so CI and production images, stays `release`.
- **mold** links in the builder (Alpine's `mold` package, `-C link-arg=-fuse-ld=mold`, which GCC
  12.1 and later accept: [mold](https://github.com/rui314/mold#how-to-use)). Linking core-api
  from the same objects takes 1.0 s with mold and 8.4 to 9.2 s with GNU ld (three runs each);
  every Rust change relinks the five binaries.
- **Measured** (kubesec-deploy, Podman 6.2.1 with Buildah 1.46.0, Intel Core Ultra 7 165H with 22
  threads, 62 GB; base images present, caches empty for the cold build):

  | | Before | After |
  | --- | --- | --- |
  | Cold `make build` (eight images) | 78 min 24 s | 16 min 33 s |
  | Then `make up` (empty volumes) | 115 s | 64 s |
  | `make up`, nothing changed | 46 s | 4.2 s |
  | One line changed in `crates/platform`, `make up` | 26 min 37 s | 98 s |
  | One line changed in a web page, `make up` | 135 s | 35 s |

  Before, the five Rust images took 20.5 (with compiling cargo-chef), 19.6, 11.7, 12.2 and
  11.6 minutes. After, the one compile takes 11 min 39 s and the other four images 7 to 11 s
  each; after the one-line change, cargo recompiles `platform` and the crates that use it in
  29.5 s. The release images (CI's and production's way, `CARGO_PROFILE=release`) build in
  19 min 50 s for the five (cargo 19 min 13 s, Cargo's home already filled), against 75 min 36 s
  for the five before.

— Why: the five images need one compile, not five; a changed line needs its crate and the crates
that use it, not the whole workspace.
— Cost:
- The local images are larger: with line tables core-api is 320 MB and worker 364 MB (79 and
  104 MB in release), the lab services 168 to 180 MB (35 to 40 MB).
- The cache mounts take disk outside the image store: 7.2 GB after a build (the `fast` target
  directory 5.6 GB, the pnpm store 0.75 GB, Cargo's home 0.7 GB, the two Next.js caches 0.13 GB).
- CI's image job compiles everything on each run: a fresh runner has empty cache mounts, and the
  GitHub Actions cache does not keep them ([Docker: cache management with GitHub
  Actions](https://docs.docker.com/build/ci/github-actions/cache/): "BuildKit doesn't preserve
  cache mounts in the GitHub Actions cache by default"; the workaround it names,
  `reproducible-containers/buildkit-cache-dance`, is not used). It now builds the five images
  with one compile instead of two images separately with cooked dependencies; not measured
  (nothing is pushed).
— Reverse: restore the cargo-chef stages with `ARG BIN` before the cook; drop `[profile.fast]`,
the `CARGO_PROFILE` argument, mold and the toolchain layer.

### D-195
DECISION (2026-12-21, step 18) — `make up` builds only the images whose sources changed
(kubesec-deploy `scripts/images.sh`). An image's fingerprint hashes its build settings from
`compose config` and the path and content of each file of its context that can change it: what
`git ls-files -co --exclude-standard` lists, without `docs/`, CI files and top-level Markdown, and
without what belongs to another image. For a backend image that is the crates its binary does not
depend on (`cargo metadata --no-deps`, normal and build dependencies, transitively); for web, admin
and the theme, the other apps and `e2e/` (every `package.json` stays). The image is tagged
`:src-<fingerprint>`; when that tag exists, the image is used again and only `:dev` moves. The
three newest `src-` tags per image are kept, so switching branches back costs nothing.
`scripts/test-images.sh` (`make test`) covers it with two small repositories and a fake engine.
Checking the eight images takes 1.7 s.

— Why: with eight images, a change in one app or one crate rebuilt all of them (`make up` ran
`compose build` for each: 46 s with nothing changed, D-194). Comparing files is exact and needs no
build to find out.
— Limits: files git ignores are not part of the fingerprint (a `.env.local` in an app would be
built in but not noticed); a file mode change is not seen.
— Reverse: `make up` depends on `build` again (`make build` still builds all eight).

### D-196
DECISION (2026-12-21, step 18) — CI pushes all eight images to GHCR tagged with the full commit
SHA, and `make up` pulls them for unchanged commits.
- **Push.** kubesec-backend's image job builds the five images (one compile, release),
  smoke-tests each (`scripts/smoke-test.sh` now covers the lab services, migrated by the core-api
  image of the same commit), and on `main` and `v*` tags pushes the tested images with the tags
  `<full SHA>`, `sha-<short>` and `main` or the tag. kubesec-frontend adds `auth-theme` and the full
  SHA tag. A newly published package is private
  ([Working with the Container registry](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry):
  "When you first publish a package, the default visibility is private"); with the
  `org.opencontainers.image.source` label it inherits the repository's access.
- **Pull.** When `KUBESEC_IMAGE_REGISTRY` is set and the image's files equal its repository's HEAD
  commit (same filter as D-195), `make up` pulls `<registry>/kubesec-<service>:<commit>`. A failed
  pull (not logged in, not pushed yet) builds. Web and admin record their build arguments as
  `uz.kubesec.build-arg.*` labels; a pulled image whose labels differ from the stack's arguments is
  not used. For that, admin reads the public site's address at run time (`KUBESEC_WEB_URL`,
  frontend D-18.1) instead of building it in.
- **Login.** A personal access token (classic) with only `read:packages`: GitHub Packages "only
  supports authentication using a personal access token (classic)" and "Select the
  `read:packages` scope to download container images" (same page). Podman's default login file is
  under `$XDG_RUNTIME_DIR` and does not survive a reboot
  ([podman-login](https://docs.podman.io/en/latest/markdown/podman-login.1.html)), so the README
  logs in with `--authfile ~/.config/containers/auth.json`, a file Podman also reads
  ([containers-auth.json(5)](https://github.com/containers/image/blob/main/docs/containers-auth.json.5.md)).

— Why: a commit CI already built does not need to be built again on the laptop.
— Not tried: a real pull from GHCR (nothing is pushed; this run made no request to ghcr.io). The
logic is covered by `scripts/test-images.sh`. `.gitlab-ci.yml` (kept for self-hosting, not run)
builds, smoke-tests and scans the five images in the same way; it pushes nothing yet.
— Reverse: drop the full-SHA tags and the frontend's auth-theme image; set
`KUBESEC_IMAGE_REGISTRY=` (or remove the pull step from `scripts/images.sh`).

### D-197
DECISION (2026-12-21, step 18) — `make dev`: the dependencies in containers, the product on this
machine, the same addresses as `make up` (kubesec-deploy `compose.dev.yaml`, `scripts/dev.sh`).
- PostgreSQL, Redis, Keycloak, MinIO and Mailpit publish ports on 127.0.0.1 (`KUBESEC_DEV_*`).
- core-api and worker are compiled by one `cargo build` (dev profile) and run from Cargo's target
  directory; LABS=1 adds the lab services. Not `cargo run`, as the brief said: `cargo run --bin X`
  selects X's package alone, so shared crates were built again with that package's features
  (measured: two builds of `platform`, three of `tokio` in the target directory, and about 50 s
  more at each start). Web and admin run with `next dev --hostname 127.0.0.1` (its default is
  0.0.0.0: [next CLI](https://nextjs.org/docs/app/api-reference/cli/next)).
- Their environment is compose's: `compose.dev.yaml` overrides only the addresses, and
  `scripts/dev.sh` reads each service's environment with `compose config` (one source, the same
  `.env`).
- The proxy runs in the host's network (`network_mode: host`, `networks: !reset null`,
  `ports: !reset []`, `depends_on: !override`: [Compose merge](https://docs.docker.com/reference/compose-file/merge/))
  and binds only `127.0.0.1 [::1]` (Caddy `default_bind`, [global options](https://caddyserver.com/docs/caddyfile/options)).
  The Caddyfile's upstreams are `{$KUBESEC_UPSTREAM_*:<default>}`
  ([Caddyfile concepts](https://caddyserver.com/docs/caddyfile/concepts#environment-variables));
  the defaults are `make up`'s. So every address, the realm's redirect URIs and the cookies stay
  as they are. `next dev` accepts the requests: it "already allows `localhost`, its subdomains"
  ([allowedDevOrigins](https://nextjs.org/docs/app/api-reference/config/next-config-js/allowedDevOrigins)).
- Not chosen: the proxy in the compose network, reaching the host through
  `host.containers.internal`. With rootless Podman that name works through pasta's
  `--map-guest-addr` ([podman-run](https://docs.podman.io/en/latest/markdown/podman-run.1.html));
  whether a service bound to the host's loopback answers there is not documented, and binding the
  processes to every interface would put them on the network. In the host's network the proxy
  reaches 127.0.0.1 directly.
- Measured (same machine as D-194): the first `make dev` serves after 3 min 57 s (compiling 3 min
  43 s; `pnpm install` takes every package from the store); again with nothing changed 8 s; after
  one line changed in `crates/platform` 28 s (compiling 21 s); a line changed in a web page is
  served 0.8 s after it is saved. The browser checks against the stack (kubesec-frontend
  `pnpm stack`) pass against `make dev` as against `make up`; the lab tests need LABS=1.
- `next dev` (Next.js 16.5) writes `AGENTS.md` into `apps/web` and `apps/admin` of
  kubesec-frontend; not committed or turned off here (`agentRules: false` would).

— Why: a change in web or admin shows at once; a backend change needs one incremental build, not
an image.
— Reverse: delete `compose.dev.yaml`, `scripts/dev.sh` and the `dev` target; the Caddyfile's
defaults are the old upstreams.

### D-198
DECISION (2026-12-22, step 19, brief "Three languages, phase 1") — One locale type for every
module, and the request's language from `Accept-Language` (`platform::i18n`).
- `Locale` (`uz`, `ru`, `en`; Uzbek in Latin script is the default and the fallback) moves from
  `accounts::domain` to `platform::i18n`, and `accounts` re-exports it. Notifications, e-mails,
  exports, certificates and problems all need it, and they must not depend on `accounts`.
- `Locale::negotiate` reads an `Accept-Language` value as RFC 9110 §12.5.4 describes it. The
  entry with the highest `q` that names one of our languages wins, by its primary subtag
  (`ru-RU` → `ru`, `uz-Cyrl` → `uz`; there are no Cyrillic Uzbek texts). On a tie, the earlier
  entry wins. `q=0`, `*` and malformed entries count for nothing. The `RequestLocale` extractor
  never rejects: no match means Uzbek.
- `plural_category` gives the CLDR category of a whole count
  ([plural rules](https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html)):
  Russian has `one`, `few` and `many` (1, 21 → one; 2–4, 22 → few; 0, 5–20, 111 → many),
  English has `one` and `other`, Uzbek has `other` only. CLDR's Uzbek `one` has the same text,
  because nouns do not change after a number ("1 dars", "5 dars"). Texts with a count pick
  their form by category, never by joining strings.
- The web and admin apps send `Accept-Language` with the page's language (frontend D-19.1). A
  problem's `title`, `detail` and field messages come back in that language. A new profile starts
  in it.
- The contract the step's workers share: [step19-contract.md](step19-contract.md).
— Why: the brief asks for human texts in the request's or the recipient's language, with
Uzbek as the fallback. One type and one negotiation keep the modules consistent.
— Reverse: nothing is stored differently. Removing the module means moving `Locale` back to
`accounts`.

### D-199
DECISION (2026-12-22, step 19, found on the real stack) — A new account gets one language, in
the profile and at the identity provider:
- A new profile takes the language chosen on the sign-in page when there is one. Keycloak puts
  the account's `locale` attribute into the access token: the default `profile` client scope maps
  it to the `locale` claim. `AuthUser::locale` reads the claim, and `ensure_profile` prefers it
  to the request's `Accept-Language`, which is the site page's language (D-202).
- Before the first "confirm your e-mail" message, `VerifyEmailConsumer` gives the identity
  provider the profile's language (`sync_locale`, best effort as in D-202).

— Why: the real stack showed both gaps:
  - A learner who signed up from `/ru` or `/en` got Keycloak's confirmation in Uzbek. The admin
    API's `send-verify-email` takes no language, so Keycloak used the account's attribute. The
    account had none: `ui_locales` is not stored. So the realm default applied.
  - A learner who picked English on the sign-in page got core-api's welcome e-mail in Uzbek,
    because the profile came from the Uzbek page they returned to.

  The brief asks for e-mails in the chosen language.
— Reverse: drop the `locale` claim from `AuthUser` and the `sync_locale` call in the consumer.
Profiles and the identity provider can then disagree again until the person changes their
language.

### D-200
DECISION (2026-12-22, step 19, worker W3a) — One mechanism for every text the backend writes for
a person: `platform::text` and the `platform::texts!` macro.
- Each module declares its texts in `crates/<module>/src/texts.rs`. A text has a key
  (`<module>.<kebab-case>`), a doc comment saying where a person sees it, and three templates:
  Uzbek (the source), Russian and English. A missing language does not compile.
- Each text becomes a function whose parameters are its arguments, so a call cannot leave one out
  or add one. It returns a `Msg` (the text and its arguments). A `Msg` becomes a sentence only
  when the reader's language is known (`Msg::render(locale)`). `Display` renders English, for
  logs.
- Templates use the ICU MessageFormat subset of the frontend's catalogues: `{name}`, `plural`
  (`=N`, `one`, `few`, `many`, `other`, `#`) and `select`. Plural forms come from
  `platform::i18n::plural_category` (D-198). A sentence is never joined from pieces.
- Numbers, sums, dates and times are arguments and are written the way the frontend's formatters
  write them. Groups are separated by a no-break space in uz and ru and by a comma in en. Sums are
  `149 000 soʻm`, `149 000 сум` or `UZS 149,000`. Dates are `21.12.2026`, or `21/12/2026` in en.
  Times are in Tashkent (UTC+5). Names, titles, codes and commands are passed as they are and are
  never translated.
- `platform::text::check` runs in every module's unit tests and, for all modules together, in
  core-api's `i18n::` tests. It fails when:
  - a key is duplicated or badly formed, or its prefix is not the declaring module;
  - a template is empty or does not parse;
  - a language uses other arguments than the declared ones;
  - a plural lacks a form the language needs (uz `other`; en `one`, `other`; ru `one`, `few`,
    `many`, `other`), or a `select` lacks `other`;
  - an Uzbek text has an ASCII or curly apostrophe between letters (it needs ʻ or ʼ), a Russian
    or English text has ʻ or ʼ, or any text names the identity server's product.
- `make i18n-review` writes `docs/i18n-review-ru.md` and `docs/i18n-review-en.md`, one row per
  text: `| Key | Uzbek | Russian (English) | Where |`. A core-api test fails when they are stale.
  Russian and English are machine drafts that follow kubesec-frontend's `docs/i18n-glossary.md`.
  The step has 324 texts in 13 modules.
- A text can be stored for later as its key and arguments (`StoredMsg`, JSON) and rendered when
  it is read (D-203, D-206). A key that is no longer known gives `None`, and the reader shows what
  was stored.
- Not chosen:
  - Fluent (`fluent-rs`): new crates, and its syntax is not the ICU syntax the frontend's
    catalogues and translators already use.
  - `rust-i18n`: a new crate, and its texts are looked up by a string key at run time, so a
    missing key or argument shows up only when the text is shown.
  - JSON catalogues per language, as in the frontend: no compiler check of keys or arguments.
    The test would have to find every call site.
- No crate was added.

— Why: the brief asks for one mechanism, Uzbek as the source, named placeholders, CLDR plurals,
and a test for missing texts. With texts as Rust functions, the compiler finds missing languages,
keys and arguments, and `check` finds the rest.
— Reverse: the texts are plain data (`Text`). Another format can be generated from `ALL`.

### D-201
DECISION (2026-12-22, step 19, worker W3a) — Problems in the request's language.
- `ApiError` carries `Msg`s, not strings. The same is true of a field error's message
  (`InvalidField`); the wire `FieldError` keeps `message: String`.
- `IntoResponse` renders Uzbek. It sets `Content-Language: uz` and `Vary: Accept-Language`, and
  puts the problem's texts into the response's extensions.
- The middleware `localize_problems` is installed by `with_common_layers` around the panic layer.
  It renders the body again in the `Accept-Language` language (D-198) and sets
  `Content-Language`.
- The middleware also covers what is not a handler's error: extractor rejections (bad JSON, bad
  query), the 404 of unknown paths, a panic's 500, and the authentication layer's 401 and 403.
- `code`, `status` and `type` do not change. Field paths and validator codes stay as they were.
  Validator messages are platform texts (`platform.length-between`, `platform.at-most-chars`…).
- Not chosen:
  - Passing the locale into every function that can fail: it would add a parameter almost
    everywhere, and rejections are made before any handler runs.
  - A task-local locale: hidden state, and not set for responses made outside the handler.

— Why: errors come from deep inside modules, where the request is not at hand. The response
layer knows the request's language.
— Reverse: remove the middleware; problems are then Uzbek, as before step 19.

### D-202
DECISION (2026-12-22, step 19, worker W3a) — The profile's language, and the identity server's
user attribute `locale`.
- The first authenticated request inserts the profile with the request's language
  (`Accept-Language`; no match means `uz`). Later requests never change it. A profile made by
  an invitation keeps the invitation's language.
- When `PATCH /api/v1/me/settings` changes `locale`, the API also sets the identity server's user
  attribute `locale`: it reads the user, sets `attributes.locale`, and writes the whole user back.
  This is best effort: when the identity server is down, the API logs a warning and the settings
  are saved anyway. The next change sets the attribute again.
- `POST /api/v1/admin/users` takes an optional `locale`. Without one, the request's language is
  used. It is set as the new user's attribute and stored on the invited profile. When an existing
  account is invited again, only the attribute is updated.
- Keycloak, checked for 26.8.2:
  - The [server administration guide](https://www.keycloak.org/docs/latest/server_admin/index.html#_user_locale_selection)
    chooses a user's locale in this order: the locale the user picked, then the user profile's
    locale, then the client's `ui_locales`, the cookie, `Accept-Language`, the realm default, and
    English. Its e-mails (`FreeMarkerEmailTemplateProvider`) use the same order.
  - The [user profile](https://www.keycloak.org/docs/latest/server_admin/index.html#_understanding-managed-and-unmanaged-attributes)
    has the unmanaged-attribute policy "Disabled" by default, and "the server ignores any other
    attribute not explicitly defined there". The realm's profile lists `username`, `email`,
    `firstName` and `lastName` only.
  - `locale` is still kept. `org.keycloak.userprofile.DeclarativeUserProfileProviderFactory`
    adds `locale` (`UserModel.LOCALE`) to every profile while the realm has internationalization
    on (`internationalizationEnabled: true` in the realm file).
  - Measured against Keycloak 26.8.2 containers with the realm file imported, once with uz only
    in `supportedLocales` and once with uz, ru and en: a user created with `locale: ["ru"]`
    keeps it. After the API's read-change-write it holds `["en"]`, and nothing else is lost. An
    attribute that the profile does not list (`favouriteColour`) is dropped. The user's profile
    metadata lists `locale`.
  - The realm file needs no change for this. The check is
    `accounts::identity::tests::real_keycloak_keeps_the_language`, run by `make test-keycloak`.

— Why: the identity server's own e-mails and pages (password reset, invitations) should use the
language the person chose in the product.
— Reverse: stop calling `set_locale`. The identity server then falls back to its own order.

### D-203
DECISION (2026-12-22, step 19, worker W3a) — Notifications are rendered when they are read;
e-mails are written when they are queued.
- A notification stores its title and text as key and arguments (`title_text`, `body_text`
  jsonb; migration `notifications/0004_languages.sql`). It also stores them as Uzbek sentences
  (`title`, `body`), as before.
- `GET /api/v1/me/notifications` renders them in the request's language. That is the language
  of the page that shows the list (the web app sends its page language, frontend D-19.1), and
  in the web the profile's language comes first (D-19.1). A row from before step 19, or with a
  text that no longer exists, shows its stored Uzbek.
- Course, class, thread and lesson titles and people's names are arguments: they stay as their
  authors wrote them. Plan names, billing periods, sums, deadlines (Tashkent time) and counts are
  rendered in the reader's language. The deadline reminder says "less than 24 hours" with the
  Russian plural forms.
- An e-mail is written in the recipient's profile language when it is queued. It is stored with
  that language (`notifications.emails.locale`). The mailer labels it with `Content-Language`
  ([RFC 3282](https://www.rfc-editor.org/rfc/rfc3282)). `Mailer::send` takes the language.
- Not chosen for the list:
  - Writing the text once in the profile's language: a language change would leave earlier
    notifications in the old one.
  - Storing all three languages: three times the text, and it would keep the machine drafts after
    the proofreaders fix them.

— Why: with read-time rendering, a language switch changes the whole list at once, and a
proofread text also fixes old notifications. An e-mail is sent once, so its language is the
recipient's at that time.
— Reverse: render with `Locale::Uz` in `page`; the columns can stay.

### D-204
DECISION (2026-12-22, step 19, worker W3a) — Admin exports and the overview's recent events.
- CSV headers are in the profile language of the admin who asked for the export. The worker reads
  that profile when it writes the file: the export job now returns `requested_by`.
- Values do not change between languages: they stay codes and numbers (`pro`, `paid`, a sum in
  soʻm, RFC 3339 times), so a sheet filters the same way in every language.
- The overview's "recent events" (`GET /api/v1/admin/overview`) are rendered in the request's
  language, as notifications are. The person's name is printed as stored, and the plan's name is
  translated: "Xaridor «Pro» tarifiga obuna boʻldi", "Xaridor: оформлена подписка «Pro»",
  "Xaridor subscribed to the Pro plan".

— Why: the brief asks for headers in the language of the admin who exports. Translated values
would break filters and imports.
— Reverse: render the headers in Uzbek.

### D-205
DECISION (2026-12-22, step 19, worker W3a) — The certificate PDF is worded in the language the
learner had chosen when it was issued.
- `certificates.certificates.locale` (migration `certificates/0002_locale.sql`; older rows are
  `uz`) is copied from the profile at issue time, like the holder's name and the course title.
  A later change of language does not change the certificate.
- The template (`templates/certificate.typ`) gets its whole wording through `sys.inputs`, as
  strings it prints as text and never reads as markup. The texts are `certificates.pdf.*`, the
  date is the shared formatter's (Tashkent), and `text(lang: …)` is set.
- The holder's name sits between two lines in large type. So the sentence is two texts
  (`before-holder`, `after-holder`), each written for its own language around the name.
- The font, Libertinus Serif from `typst-assets`, has a glyph for every character of the wording
  in all three languages, in the regular and the bold face. A test checks this against the font's
  coverage. Renders in uz, ru and en (with a Cyrillic name) give no typst warnings.
- The course title is also copied in that language: the course's reviewed translation
  (`CatalogQueries::course_by_id_in`, D-211), else its Uzbek title.

— Why: the brief asks for the learner's language at issue time, stored with the certificate. A
document that was handed out should not change.
— Reverse: drop the column; the template's wording comes back as Uzbek literals.

### D-206
DECISION (2026-12-22, step 19, worker W3a, from a lead request) — Lab check names and the
checker's messages are rendered in the request's language.
- A check without a `title` is named after its type (`labs.check.*`). `{kind}` and `{unit}` stay
  as written. A reviewed translation names every check itself (D-213), so these names show
  only while a template has none, and then in the request's language, like the checker's
  messages.
- The lab-checker's verdicts are texts (`labs.result.*`, 37 of them).
  - Hosts, ports, URLs, paths, units and kinds are arguments.
  - Each result keeps `message` as the Uzbek sentence and adds `text`, the stored key and
    arguments. `text` is never sent: `#[serde(skip_serializing_if)]`, and `#[schema(ignore)]` in
    OpenAPI.
  - core-api renders `text` in the request's language in the session view, the check history and
    the event stream.
- A template's own words stay as the author wrote them: `title`, an answer check's `prompt`,
  and `fail_message`.
- Reasons that a check could not run go to the logs only, in English.
- The admin module's calls into labs (`LabsAdmin::test_run`, `LabsAdmin::stop`) carry no
  language yet, so their views use Uzbek.

— Why: these are the platform's words. A template's words are content, and W3b's content model
handles them.
— Reverse: drop `text` and render with Uzbek; old results keep their `message`.
### D-210
DECISION (2026-12-22, step 19, brief "Three languages, phase 1", W3b) — Russian and English
texts of courses, modules and lessons live in one table per entity:
`catalog.course_translations`, `catalog.module_translations`, `catalog.lesson_translations`
(catalog migration 0002), keyed by (entity id, `locale`).
- The Uzbek texts stay in the entity's own row: they are the source and the fallback. `locale`
  is `ru` or `en` (a CHECK); there are no Uzbek rows.
- `status` is `draft` or `reviewed`; `missing` is the absence of a row. Learners get `reviewed`
  rows only.
- A row has the same text columns as the source, with the same types and nullability (course:
  title, blurb, summary, description, topics, outcomes, authors; module: title; lesson: title,
  short title, body). The title must not be blank. Rows go with their entity (`ON DELETE
  CASCADE`).
- Nothing writes these tables yet. Phase 2 adds the editor, and nothing in this step is
  translated.
- Not chosen: one generic table (kind, entity id, locale, field, text) has no foreign keys, so
  deleting an entity leaves orphans. It has no types, and a list would need a pivot. A JSON
  column on each entity (`{"ru": {…}}`) has no constraints, needs JSON operators to count, and
  every edit rewrites the entity's row. Columns per language (`title_ru`, `title_en`, …) double
  every text column, and a fourth language would change every table.
— Why: typed columns with checks and cascades. A list joins on the primary key (one index
lookup per row), counting is a plain `count`, and a new language is one CHECK.
— Reverse: drop the three tables and the `…_in` reads (D-211).

### D-211
DECISION (2026-12-22, step 19, W3b) — A reader gets each entity's texts as a whole, either in
the requested language or in Uzbek, and each content object says which.
- The requested language is `RequestLocale` (`Accept-Language`, else `uz`; D-198). An entity
  with a `reviewed` translation into it is sent in that language. Otherwise it is sent in Uzbek.
- Nothing falls back field by field. An empty field in a reviewed translation is sent empty.
  The phase-2 editor will start a translation as a copy of the Uzbek texts (commands, files and
  names stay as they are). It will refuse `reviewed` while a field that the Uzbek text has is
  empty, the same rule that `LessonContent::missing` applies to publishing.
- Every object that shows an entity's texts has `locale` (the language of the texts sent) and
  `localeFallback` (true when that is not the requested language). Nested entities carry their
  own fields: each module and lesson in a course, `module` in a lesson page, a track's
  `course`. `NextLesson` describes the lesson's title and also has `moduleLocale` for
  `moduleTitle`.
- A lesson's body (text blocks, a lab's task) comes from the same row as its title, so the
  lesson's `locale` covers it.
- The course search (`q`) matches the Uzbek title, the code, and the title of the translation
  the reader gets.
- Changed responses: `GET /courses`, `/courses/{slug}`, `/me/learning`,
  `/me/learning/courses/{slug}`, `…/lessons/{lesson_slug}`, `/me/recommendations`,
  `/courses/{slug}/labs/{lab_slug}`, `/labs/catalogue`, `/labs/playgrounds`,
  `/lessons/{id}/labs`, and every `LabSession` (`POST /labs/sessions`, `/me/labs/sessions`,
  `/labs/sessions/{id}`, its events, extend and stop). Administrators' views and the test runs
  keep the Uzbek source.
- Other modules read through `CatalogQueries::…_in(…, locale)`. The reads without `_in` are
  default methods that give Uzbek, so admin, certificates, assessment and community are
  unchanged.
- A list adds one `LEFT JOIN` on the translation's primary key with `status = 'reviewed'`. An
  Uzbek reader's join finds nothing.
- Not chosen: a fallback per field (`coalesce` on each field) is easier for translators. But a
  reviewed Russian title over an Uzbek description would claim one language for two texts, and
  the web sets `lang` from `locale` (WCAG 3.1.2). A gate per course, where a course and all its
  modules and lessons are served in a language only when every part is reviewed, gives a
  consistent page. But then one missing lesson would hide every reviewed title of the course.
— Why: the brief's "the API returns the requested locale with a fallback flag", stated for
each entity, so that every text is labelled with its real language.
— Reverse: remove the fields and the `…_in` reads, and the handlers read the Uzbek source
again.

### D-212
DECISION (2026-12-22, step 19, W3b) — Courses, modules, lessons and lab templates (D-213) get
translations now. Visual lessons, articles, docs, paths, quizzes and exams do not.
- There is no visual-lesson model in the backend. A grep finds "visual lesson" only in
  PROGRESS.md, which leaves the v2.4 VisualLesson board out of scope. There is nothing to
  translate.
- Articles, docs pages and groups, learning paths, and quiz and exam questions (assessment)
  join in phase 2, with the same table shape. They are not on the brief's list, and adding
  them now would mean more tables and counters with nothing to fill them. Their responses
  have no `locale` field, which the web reads as `uz` (step19-contract.md, "Text rules").
- Codes, slugs, tags, covers, lesson kinds and durations are not text. Course authors are part
  of the course's translation: the names stay as in the source, and the roles are translated.
— Why: the brief's list, and a model only where content exists.
— Reverse: a migration per kind, shaped like D-210.

### D-213
DECISION (2026-12-22, step 19, W3b) — A lab template's translation (`labs.template_translations`,
labs migration 0006) is keyed by (template id, `locale`) and names the `version` it translates.
Learners get it only for that version, and only when it fits.
- The texts are the title, description and category; the tasks (task id → text); the checks
  (check id → title, prompt, fail message); and the hints. `labs::texts::TemplateTexts::apply`
  uses the translation only when the version is the one shown and the translation covers every
  text the template shows: every task, every check's name, every answer check's prompt, a fail
  message wherever the source has one, the same number of hints, and a category exactly when
  the source has one. Otherwise the reader gets Uzbek. The version shown is the published one
  for cards and the catalogue, and the session's own version for a session.
- The table is keyed by template, not by version. Versions are immutable and every save makes
  a new one (D-120), and a change to a text should not need a new version that goes through
  testing again. The `version` column keeps the translation from showing a task that was
  removed, or from leaving out a task that was added. A version that changes no text still
  needs a reviewer to confirm the translation again.
- The messages in check results (written by lab-checker) and the default check names
  (`view::check_title`) stay Uzbek in this step. The fail messages are stored so that the
  checker can pick them by the session's language in phase 2.
- Not chosen: translations inside the YAML would be versioned and reviewed together with the
  template, but every translation edit would become a new version (draft, testing, published).
  A hash of the source texts instead of `version` would also cover versions that change no
  text; phase 2 can add one.
— Why: lab texts name task and check ids that change between versions. Matching the version
keeps learners from getting a lab in two languages or with stale tasks.
— Reverse: drop the table and `texts`; the views read `spec` as before.

### D-214
DECISION (2026-12-22, step 19, W3b) — `GET /api/v1/admin/translations/summary` returns the
counters of courses, modules, lessons and lab templates (`labTemplate`), in that order.
- It is an admin route (`crates/admin/src/adapters/translations.rs`) and needs `AdminUser`
  (`kubesec-admin`), like the course and lab template editors. The `content-editor` role opens
  no route yet.
- `total` counts every entity in every status, because authors may translate before they
  publish. For each of `ru` and `en`: `draft` and `reviewed` count the rows with that status,
  and `missing` is `total` minus both.
- Lab templates count once per id. A reviewed translation counts as `reviewed` only when it
  names the version that learners start now (the published one, else the newest). A reviewed
  translation of another version counts as `draft`, since learners do not get it. The counts
  do not check whether a translation fits (D-213): SQL cannot see which tasks it covers. The
  phase-2 editor will make a fitting translation a condition of `reviewed`.
- `CatalogAdmin::translation_counts` and `LabTemplates::translation_counts` give the numbers:
  one aggregate per kind, with two joins on the primary key. When the lab templates are not
  wired, the item is left out.
— Why: the contract's shape, and counters that agree with what learners are served.
— Reverse: remove the route, the two trait methods and their queries.

### D-215
DECISION (2026-12-22, step 19, brief "Three languages, phase 1") — The realm offers Uzbek,
Russian and English; Uzbek stays the default. Realms that exist already change once, by hand.
- `infra/keycloak/realm-kubesec.json`: `internationalizationEnabled` true (as before),
  `supportedLocales` `["uz", "ru", "en"]`, `defaultLocale` `uz`. The sign-in theme (frontend
  D-19.30 to D-19.32) has texts for exactly these three, in its pages and in its e-mails.
- Keycloak imports the file only when the realm is missing, so a running realm needs runbook
  section 9: `kcadm.sh update realms/kubesec -s 'supportedLocales=["uz","ru","en"]' …` or the
  console's Localization tab, after the new theme is deployed. The command follows the Admin CLI
  chapter of the 26.8.2 Server Administration Guide (`update` merges the `-s` values into the
  realm it reads; a `-s` value is read as JSON).
- Which language a page or an identity e-mail uses is Keycloak's order ("User locale selection"
  in the same guide): the choice on the sign-in page, the user's `locale` attribute, the app's
  `ui_locales`, the cookie, `Accept-Language`, the realm's default. A choice on the page also
  becomes the user's `locale` when they sign in. The web app sends `ui_locales` (frontend
  contract), and the profile's language reaches the user's `locale` attribute through core-api
  (step 19 contract, "Profile"), so the e-mails follow the profile.
— Why: the brief enables the three languages in the realm; the order is Keycloak's and needs no
code of ours.
— Reverse: `supportedLocales` `["uz"]` in the file and, on a running realm, the same `kcadm.sh
update` with `["uz"]`. Users whose `locale` is `ru` or `en` then get Uzbek, the default.

### D-216
DECISION (2026-12-22, step 19 follow-ups) — The texts left in one language follow their reader.
- The gradebook CSV (`GET /api/v1/classes/{id}/gradebook.csv`) writes its headers and its cells
  in the teacher's profile language, as the admin exports do (D-204): `classroom.csv-*` texts.
  The cells are words (`Bajarildi`, `Выполнено`, `Done` …), not the status ids: the file is for
  people in a spreadsheet; programs read `GET …/gradebook`, whose ids do not change. Course and
  lesson titles stay as the course directory gives them.
- The quiz's refusals (`assessment.quiz-*`) name a question by its number in the quiz, from 1,
  as the learner sees it, not by its id; an answer to a question of another quiz has no number,
  so that text names none.
- The lab admin's test run and stop (`LabsAdmin::test_run`, `LabsAdmin::stop`) take the
  request's language, as every other admin answer does; they were Uzbek because the port
  carried no language.
— Why: the step 19 report left these in one language or with raw ids; the owner asked for them
in all three.
— Reverse: the gradebook back to `Ism`, `Progress (%)` and the status ids; `InvalidAnswers` back to
ids; `Locale::Uz` in the two `LabsAdmin` methods.

### D-217
DECISION (2026-12-22, step 19 follow-ups) — A provider's refusal of a refund is one of our keys,
not the provider's words.
- `billing::domain::RefundRefusal`: `insufficient-funds`, `too-late`, `not-refundable`,
  `other`. `RefundError::Refused` carries one; a gateway maps the provider's answer onto it and
  logs the provider's own text. `billing.refunds.failure` stores the key, the admin API returns it
  (`PaymentRefund.failure`), the 409 renders it in the reader's language
  (`admin.refusal-*` inside `admin.refund-refused`). Older rows with free text read as `other`.
- No gateway maps a real provider yet: the only gateway is the sandbox's, which never refuses
  (D-53: neither provider documents a merchant refund call that could be checked). The keys are
  ours; a real gateway's mapping is written when its provider's documentation is.
— Why: the provider's words came in its language (or English) whatever the administrator's; the
owner asked for our keys. Billing is off (D-118), so this was the last of the follow-ups.
— Reverse: `RefundError::Refused(String)` and the free text in `failure`; drop the enum and the
four texts.

### D-218
DECISION (2026-12-22, step 19 follow-ups) — A language picked on the sign-in page for an existing
account is offered, not applied; declining it brings Keycloak back to the profile's language.
- Picking a language on Keycloak's sign-in page sets the account's `locale` attribute, and the
  token's `locale` claim then says it (D-199, D-215). For a new profile that claim decides its
  language; an existing profile keeps its own, and the web app asks once whether to switch
  (frontend D-19.50).
- `PATCH /api/v1/me/settings` with a `locale` sends it to Keycloak when the profile's language
  changes (as before) and also when the token's `locale` is another. "Yes" saves the picked
  language (a change); "keep" saves the profile's language again, which now resets the
  attribute, so the next sign-in's token agrees and the web app does not ask again. Keycloak's
  e-mails follow the attribute, so they follow the answer too.
— Why: the owner asked that a sign-in page choice never change the profile silently, and for a
one-time question; without the reset, a declined choice stays in Keycloak and the question
comes back at every sign-in.
— Reverse: the condition back to `before.locale != locale`; the web app then asks again at each
sign-in until the user says yes.

### D-219
DECISION (2026-12-22, YouTube redirect) — Google returns from YouTube OAuth to core-api's own
`GET /api/v1/youtube/oauth/callback`, at the address `KUBESEC_YOUTUBE_REDIRECT_URI` (default
`http://localhost:8000/api/v1/youtube/oauth/callback`), not to a page of the admin app. Replaces
D-79 and the redirect address of D-105.
- The address is checked at start: https, or plain http only for `localhost`, `127.0.0.1` or
  `[::1]`; no user info, query or fragment; the path is the callback's. core-api logs it ("register
  this redirect address"). The local proxy serves only that path on `localhost:8000` and sends
  every other request there to `kubesec.localhost:8000` (kubesec-deploy).
- The callback has no session. The flow is bound by its `state`: JSON `{admin, verifier, nonce,
  expires}` sealed with the platform's sealer (AES-256-GCM, context `live.youtube.oauth_state`), so
  it cannot be read or changed. `nonce` is kept in Redis for 10 minutes with the administrator's
  id and taken with `GETDEL`, so a state works once; `expires` is 10 minutes too. A changed,
  foreign, late, repeated or over-long (2 KiB) state is refused without calling Google. Google's
  `error=access_denied` spends the state as well.
- PKCE (RFC 7636, S256): `code_challenge` in the authorization address, `code_verifier` from the
  state in the code exchange. Google's web-server page does not mention it; its installed-app page
  documents the parameters on the same endpoints. To verify with real credentials
  (providers-notes).
- Only administrators connect the platform's one channel (D-79 stands for this): `connect` needs
  the admin token; the callback checks that the state's administrator still has an active
  profile, and audits as them (`live.youtube_connect`, outcome as before).
- The callback answers 303 to `<KUBESEC_ADMIN_URL>/live?youtube=connected`, `denied`, `expired`,
  `refused&reason=code|scope|no-refresh-token|no-channel|api`, `unavailable` or `failed`
  (`Cache-Control: no-store`, `Referrer-Policy: no-referrer`); 404 when YouTube is not configured.
  Google's extra parameters (`scope`, `authuser`, `prompt`…) are ignored. The refusal reasons are
  `live::providers::youtube::Refusal`, so the admin app explains them in its own language;
  Google's words go to the log only. The admin app's callback page, `POST
  /api/v1/admin/live/youtube/callback` and its two problem texts are removed.
— Why: Google refuses `http://kubesec.localhost:8000/…` as a redirect URI (`.localhost` is not a
public suffix, and plain http is allowed only for localhost); on `localhost` the admin app's
cookies and token do not exist, so the callback cannot rely on them. Google's rules:
developers.google.com/identity/protocols/oauth2/web-server ("Redirect URI validation rules"; the
redirect URI must match an authorized one exactly, `redirect_uri_mismatch` otherwise; `state`
comes back unchanged); PKCE: developers.google.com/identity/protocols/oauth2/native-app
(`code_challenge`, `code_challenge_method`, `code_verifier`).
— Residual risk: whoever holds a fresh authorization address can finish it in another browser,
once, within 10 minutes; the channel is then the one that consented there, audited as the
administrator who started. The address is shown only to that administrator.
— Reverse: the admin app's callback page and the bearer-authenticated `POST` callback back (D-79);
that needs an https admin origin registered at Google, since `*.localhost` is refused.

### D-220
DECISION (2026-12-22, lab host address) — The VirtualBox lab host (D-176) reaches the laptop over a
host-only network: the laptop's `vboxnet0` is 192.168.56.1/24, the VM's first adapter is host-only
with a fixed 192.168.56.10 (no gateway, `ipv4.never-default`), and its NAT adapter keeps the
default route for downloads. k3s `node-ip`/`tls-san`, the host firewall (`__NODE_IP__`, and
`__ADMIN_NET__` = `__PLATFORM_NET__` = 192.168.56.1/32, D-169), firewalld's boot-window rules for
6443 and SSH and every laptop kubeconfig name these addresses. Calico takes the node address from
the node's InternalIP (`nodeAddressAutodetectionV4: {kubernetes: NodeInternalIP}`), not
first-found. Order on a move: k3s restarted with the new `node-ip` before the host firewall is
re-applied, since Calico's webhooks cannot reach the API server until then (measured).
kubesec-deploy's `make` reads `LAB_KUBECONFIG` from `.env` when the command line and the environment
do not set it, and `KUBESEC_LABS_LINUX_DRIVER=fake` there also reaches `lab.env` (remote.sh).
— Why: the VM was bridged to the laptop's Wi-Fi. On another network (measured 2026-12-22) the VM
and the laptop both got new addresses; everything still named the old ones and the host firewall
dropped the laptop (`No route to host` on 6443 while ping answered), so labs stopped. NAT with a
port forward lands on the laptop's loopback, which the stack's rootless Podman containers cannot
reach (measured: `Connection refused` from host.containers.internal and from the laptop's own
address). A host-only network does not depend on the laptop's physical network
(docs.oracle.com/en/virtualization/virtualbox/7.2/user/networkingdetails.html, "Host-Only
Networking"; on Linux only 192.168.56.0/21 without /etc/vbox/networks.conf). First-found may pick
the NAT adapter's address on a two-adapter VM
(docs.tigera.io/calico/latest/networking/ipam/ip-autodetection). `make up` without the argument had
fallen back to the fake lab driver unnoticed.
— Reverse: a bridged adapter, and the addresses of the network the laptop is on, in all the places
above (kubesec-deploy docs/lab-host.md "Its address: a host-only network"); `LAB_KUBECONFIG=` empty
in `.env`.

### D-221
DECISION (2026-12-22, production) — KubeSec.uz runs on one server (Hetzner Cloud, Ubuntu 24.04,
Docker 29, Compose v5) from kubesec-deploy's `production/`: HAProxy 3.4 is the only process on ports
80 and 443 (TLS, one backend per hostname, only the paths browsers need: the local Caddyfile's
rules); everything else is on the compose network. The web app answers at the domain; admin, api,
auth (Keycloak), terminal and s3 (MinIO, GET on the certificates' bucket only) answer only at
`<label>.<domain>`, a label of 20 random characters a-z0-9 generated on the server (`random-label`
in `.env.example`, `scripts/sync-env.sh`); any other host gets 404. One Let's Encrypt certificate
for `<domain>` and `*.<domain>`, by DNS-01 through certbot's dns-cloudflare plugin and a Cloudflare
token limited to the zone's DNS (`certs.sh token`, mode 600 on the server); without the token only
`<domain>` and www, by HTTP-01. Watchtower (`nickfedor/watchtower` 1.25.1) follows the product's
`:main` images every 5 minutes and also restarts the stopped `migrate` container; third-party images
are pinned by digest. Keycloak runs `start --import-realm`; its console and mailpit are published on
the server's 127.0.0.1 only (8001, 8025), for SSH tunnels. Passwords, the sealer key and the labels
exist only in the server's `.env` (mode 600).
— Why: the owner asked for HAProxy on 80/443 and the rest in compose with Watchtower, and for
service hosts nobody can guess (their own format: 20 characters a-z0-9). Let's Encrypt "submits all
certificates we issue to CT logs" (letsencrypt.org/docs/ct-logs), so a certificate naming the labels
would publish them; a wildcard names none, and only DNS-01 issues one
(letsencrypt.org/docs/challenge-types). The plugin's token needs "Zone:DNS:Edit permissions for only
the zones you need certificates for" (certbot-dns-cloudflare.readthedocs.io); Cloudflare's "Edit
Zone DNS" template grants "DNS Write" on a zone, and a token can be limited to client IP addresses
(developers.cloudflare.com/fundamentals/api/get-started/create-token,
…/api/reference/template). containrrr/watchtower is archived; the fork negotiates the Docker API
version, which Docker 29 needs. core-api's `serve` does not migrate (D-196's `migrate` job), so the
job must run again after each new image. Measured 2026-12-22: every host passes TLS verification,
`/healthz` and `/metrics` answer 404 outside, the old admin./api./auth. names answer 404, Keycloak
accepts only the admin label's redirect URI, renewal is `authenticator = dns-cloudflare` and
`certbot renew --dry-run` succeeded. A label hides a host from people who do not know it, nothing
more: the web app names the api, auth, terminal and s3 hosts to every visitor; only admin's is
named nowhere public.
— Reverse: fixed names (api., admin., …) in compose.yaml and haproxy.cfg, `certs.sh issue` over
HTTP-01 for each, no token; or Kubernetes for the platform itself (docs/lab-host.md "In production").

### D-222
DECISION (2026-12-23, production) — Production's lab host is a VMware VM on the owner's network
(Ubuntu 26.04.1, 16 vCPU, 30 GB, behind NAT, no `/dev/kvm`), set up by kubesec-deploy
docs/lab-host.md: kubeadm 1.37.4, containerd 2.2.2, gVisor release-20261214.0, Calico v3.33.1,
KubeVirt v1.10.0, local-path v0.0.39. It reaches the server only by reverse SSH tunnels, each with
its own key that the server's `authorized_keys` limits (`restrict,port-forwarding,permitlisten=…`)
to one listening address: the owner's tunnel to its SSH (port 45789), and
`kubesec-lab-api-tunnel.service` to its API server on the server's docker0 address
`172.17.0.1:6443`, which ufw opens only to `172.16.0.0/12`. The lab services name it
`kubesec-lab-api` (`extra_hosts`; a kubeadm `certSANs` name), from `production/compose.lab.yaml`,
which `COMPOSE_FILE` in the server's `.env` adds. The host firewall's `PLATFORM_NET` is
`127.0.0.1/32`. The server renews the services' 7-day tokens (D-170) itself, daily
(`kubesec-lab-tokens.timer`, `scripts/lab-tokens.sh`), with a fourth account,
`kubesec-lab-token-renewer`, whose Role allows `create` on `serviceaccounts/token` for
lab-orchestrator, lab-checker, terminal-gateway and itself only (resourceNames); the admin
kubeconfig stays on the laptop, and `production/scripts/lab-connect.sh` hands the server everything
else. The k8s track image was copied from the old lab host's registry with
`skopeo copy --preserve-digests`, so `images.lock` is unchanged. Linux labs stay on the fake driver
(`KUBESEC_LABS_LINUX_DRIVER=fake`) until the VM has nested virtualization.
— Why: the host has no public address, and an open 6443 on the internet would be one more thing to
guard; the owner had already set up the first tunnel. `permitlisten` and `restrict` are sshd(8)'s
AUTHORIZED_KEYS options, and `GatewayPorts clientspecified` (sshd_config(5)) lets the key choose
172.17.0.1 instead of every address; measured 2026-12-23: another listen is refused, a shell is
refused, and the containers get `ok` from `/livez`. The tunnel arrives from
sshd on the host itself, so the platform's traffic to the API server comes from 127.0.0.1. A
renewer limited by resourceNames cannot mint a token for any other account (measured with a
token-only kubeconfig: allowed for the four, forbidden for every other account tried), and
the server never holds the cluster's admin credentials. `/dev/kvm` is absent on the VM
(`make lab-cluster-verify`: kvm FAIL; hostfw, kubevirt, mirror, gvisor, netpol, tenants, rbac
PASS). Ubuntu's own surprises (systemd-networkd re-enabling IPv6, needrestart restarting the tunnel
during apt, Calico's CRDs not all established) went into docs/lab-host.md, as measured.
— Reverse: a public API server with the firewall limited to the server's address (needs a public
address or a port forward on the owner's router), or WireGuard between the two hosts; renewing the
tokens from the laptop instead (`make lab-tokens`), which then must run at least weekly.

### D-223
DECISION (2026-12-23, production) — The platform's e-mail leaves through Gmail's submission port
(`smtp.gmail.com:587`, STARTTLS) as the owner's account kubesecuz@gmail.com, with an app password.
The owner runs `scripts/smtp.sh` on the server: it reads the address and the password (no echo),
logs in once without sending, then sets `KUBESEC_SMTP_URL` (`smtp://…:587?tls=required`, which
the notifications crate requires for STARTTLS) and `KUBESEC_EMAIL_FROM` to that address, sets the
`kubesec` realm's `smtpServer` (auth, starttls) through `kcadm.sh update --merge` with the JSON on
stdin, and recreates core-api and the worker. The realm template's `KUBESEC_KC_SMTP_*` stay on
mailpit.
— Why: the owner asked for it. Hetzner blocks outgoing 25 and 465 on new accounts (measured: both
time out; its FAQ: "Port 587 is not blocked", and unblocking 25 and 465 is a request after the first
paid invoice), and the server's PTR is Hetzner's default name, so a mail server of our own would be
refused or filtered anyway. Measured from the server: `openssl s_client -starttls smtp` verifies
smtp.gmail.com's chain (GTS Root R1) and the EHLO offers `AUTH LOGIN PLAIN`. Google's help: an app
password needs 2-Step Verification, is "a 16-digit passcode", and is revoked when the account's
password changes; more than about 500 messages a day hits "You have reached a limit for sending
mail". Gmail sends as the account itself, so From is that address. Keycloak's realm template has no
SMTP login fields, and a realm import skips an existing realm, so the setting lives in Keycloak's
database; `--merge` because kcadm does not merge when `--file` is given (`kcadm.sh update --help`).
— Reverse: a transactional mail service on 587 with the domain's own address (SPF and DKIM on
kubesec.uz), through the same script with another host; or `KUBESEC_SMTP_URL` empty again and the
realm's `smtpServer` back to mailpit.

### D-224
DECISION (2026-12-23, production) — Keycloak answers at `auth.<domain>` (auth.kubesec.uz), not
at a random label: `KUBESEC_AUTH_LABEL=auth` in kubesec-deploy `production/.env.example` and on the
server. The other services keep their random labels (D-221).
— Why: the owner pointed auth.kubesec.uz at the server and asked for it. Every visitor who signs in
is sent to Keycloak's host and sees it in the address bar, so a random label hid nothing there.
The wildcard certificate already covers the name, and compose and HAProxy build every host from
its label. Measured 2026-12-23: the realm's issuer is `https://auth.kubesec.uz/realms/kubesec`, the
old label answers 404, the web and admin sign-in reach the login page there, and Keycloak's database
named its old host nowhere, so no import was needed. Sessions signed in before the change ended at
their next refresh (Keycloak: "Invalid token issuer").
— Reverse: `KUBESEC_AUTH_LABEL=random-label` in `.env.example`, a new label in the server's `.env`
and its A record, then `docker compose up -d`; signed-in users sign in again.

### D-225
DECISION (2026-12-23) — GitHub Actions no longer runs the tests on a push. `ci.yml` keeps one
job, `image`: on pushes to main and v* tags it builds the five images, smoke-tests them, fails on
a CRITICAL Trivy finding (an image's `docker save` archive, scanned in the same job) and pushes
them to GHCR. The tests (checks, unit, integration, supply-chain) moved unchanged to `tests.yml`,
which runs only by hand (`workflow_dispatch`). Before every push the developer runs `make check`
(lint, all tests, cargo deny, cargo audit). Pull requests start nothing; a push that changes only
`**.md`, `docs/**`, `crates/*/tests/**` or `tests.yml` builds no image (`paths-ignore`).
- The separate `scan` job, its SARIF artifacts and the `code-scanning` job are gone: one job per
  push saves the runner start, the checkout and the image download a second job needed. Trivy's
  CRITICAL gate stays, inside `image`, before the push.
- trivy-action 0.36.0 (`action.yaml`): `input` scans an image archive; `skip-setup-trivy: true`
  on the second to fifth scan reuses the Trivy the first one installed.
— Why: the owner, 2026-12-23: the organisation's Actions minutes ran out; the tests should run on
the developer's machine. The image build stays in Actions because the production server's
Watchtower follows the `main` images in GHCR (kubesec-deploy docs/production.md). GitHub's
documentation: path filters are not evaluated for tag pushes, so a v* tag always builds.
— Reverse: restore `.github/workflows/ci.yml` from before this commit (checks → unit,
integration, supply-chain → image → scan, on pull requests too) and delete `tests.yml`.

### D-226
DECISION (2026-12-23) — The production lab host "kuber" runs 10 k8s lab sessions at once
(`KUBESEC_LABS_K8S_CAPACITY=10` in the server's `.env`; kubesec-deploy `production/compose.lab.yaml`
now passes the variable to the lab services). Before, production did not set it and ran with the
code's default of 4 (D-126), which is a guess and no measurement.
- The host, read on 2026-12-23: kubeadm, one node, 16 CPU, 30.3 GiB and 110 pods allocatable; 29
  pods are the cluster's own; node working set 4.8 GiB with one session.
- One session is 4 platform pods (virtual cluster, CoreDNS, toolbox, shell) and the lab's own, up
  to 4 in the 51 labs of `labs/`; its quota there was 5 CPU / 3.5 GiB of limits (platform 4 / 2.5,
  D-180, and the lab's 1 / 1; four labs ask 2 / 2). An idle session uses about 0.44 GiB (D-179).
- The pod limit binds first: 29 + 10 × 8 = 109 of 110. With every session busy that is about 13 of
  16 CPU and 20 of 30 GiB. These figures are computed from the host's numbers; the load test
  (`make test-labs-capacity`) has not run on this host.
- Linux labs are not affected: the host has no /dev/kvm, they stay fake (D-222).
— Why: the owner asked for the limit to use what the host has (2026-12-23).
— Found on the way, not fixed by this decision: the host's containerd has no `hosts.toml` for the
lab images' registry (`10.96.100.101:5000`), so a session's `toolbox` pod cannot pull its image
("server gave HTTP response to HTTPS client") and every k8s lab fails while it starts. The file
needs root on the lab host; kubesec-deploy docs/lab-host.md now has the step for kubeadm hosts.
— Reverse: remove `KUBESEC_LABS_K8S_CAPACITY` from the server's `.env` (or set 4) and
`docker compose up -d lab-orchestrator lab-checker terminal-gateway`. More than 10 needs a higher
`maxPods` on the node first, then the load test.

### D-227
DECISION (2026-12-23, step 20, W2) — Editable pages (only `about` so far) keep every language
as revisions in one table, `catalog.page_revisions`, and not in the step-19 translation tables
(D-210 to D-214). A page is a slug in `catalog.pages`; a revision is one saved state of the page
in one language (`uz`, `ru`, `en`), with a state `draft`, `published` or `superseded` and, once
published, a number 1, 2, … per (slug, locale). Unique indexes allow one draft and one published
row per (slug, locale). Publishing gives the draft the next number and makes the old published row
superseded; restoring copies an old revision into the draft, and publishing stays its own step.
- A trigger refuses every change of a published or superseded row except published → superseded,
  and every delete of one, whoever asks. Only drafts are edited or discarded.
- The blocks are JSON tagged by `type` (`hero`, `heading`, `richText`, `image`, `teamMember`,
  `cards`, `stats`, `cta`; `catalog::pages::PageBlock`). `clean_page` reads what the administrator
  sent as loose JSON, so that it can refuse an unknown field or block type by name: the answer is a
  422 whose `errors[].field` is the JSON pointer of the value (`/blocks/2/href`), as the contract
  asks (the other routes use `blocks[2].href`). Links pass `is_safe_href`. No field holds HTML and
  nothing unescapes text: `<script>` in a title is stored and answered as those eight characters.
- Texts are trimmed and lose control characters; a line break or tab becomes a space. The pieces
  of a paragraph keep the spaces at their ends, or `"a "` + bold `"b"` would read "ab".
- What is kept from step 19: Uzbek is the fallback, the fallback is for the whole page, and the
  public answer says `locale` and `localeFallback`. A page with no published Uzbek revision and
  none in the asked language is a 404; Russian is never a fallback for English.
- The seed is in the migration (`0003_pages.sql`): `about` with one published revision per
  language, generated from kubesec-frontend `apps/web/messages/{uz,ru,en}.json`, key `about`:
  eyebrow, title and lead as `hero`; the three values as `cards`; the team title as `heading`; four
  `teamMember` blocks with the placeholder name and role the page shows today. The page's meta
  description is the lead, as the web route has it. The contact section is not seeded.
- Beyond the contract, each for the editor's sake: `created_by` and `published_by` are NULL for
  the seed (nobody wrote it); the `draft` of `GET /admin/pages/{slug}/{locale}` is a full
  `PageRevision`; the admin answers carry `mediaUrl` and `photoUrl` like the public one, and a
  draft that sends them back is accepted with the two fields dropped (the address is always
  computed from the id).
- A slug that is not a page (`catalog.pages` has only `about`) is a 404 on every route: the admin
  API creates no pages. Terms, Privacy and Contact need a row and a web route.
— Why: the step-19 tables keep Uzbek in the entity's row with no draft and no history, and step 20
needs a draft, a history and a restore for every language, Uzbek included. One table with one rule
for three languages is less code than Uzbek in one shape and ru/en in another.
— Reverse: drop `catalog.page_revisions`, `catalog.pages` and the admin routes; the web route
renders from its message catalogue again (it still does when the API has no page).

### D-228
DECISION (2026-12-23, step 20, W2) — Uploaded images go through a new `platform::objects`
(`ObjectStore`: put, get, delete by key) into the bucket the certificates already use
(`KUBESEC_S3_*`, no new setting), under the prefix `media/`; `MemoryObjectStore` is the same
trait in memory, for tests. The row is `catalog.media`; the bytes are served by core-api
(`GET /api/v1/media/{id}`), not by a signed link to the bucket.
- Accepted: PNG, JPEG and WebP. The type is what the file's first bytes say; a `Content-Type` that
  is missing or names another type is a 415, as is everything else (SVG, GIF, HTML). At most
  2 MiB (413) and 4000 pixels a side (422). Width and height are read from the file's header
  (`IHDR`; the first JPEG frame header; `VP8 `, `VP8L` or `VP8X`). The picture is never decoded, so
  no image library is linked and a broken picture behind a valid header is stored as it is.
- Served with the stored type, `Cache-Control: public, max-age=31536000, immutable` (an id never
  changes its bytes; there is no route that replaces or deletes an image), `X-Content-Type-Options:
  nosniff` and `Content-Security-Policy: default-src 'none'; sandbox`.
- The body limit: `platform::http::HttpSettings::body_limits` lists the routes that take more than
  the server's 1 MiB (`admin::MEDIA_BODY_LIMIT`: `POST /api/v1/admin/media`, 2 MiB). One
  middleware of ours replaces tower-http's `RequestBodyLimitLayer`, which cannot make an exception
  for a route; a body over its route's limit is now a 413 problem document in the reader's
  language. `ApiError` got `PayloadTooLarge` (413) and `UnsupportedMediaType` (415).
- Order of an upload: check, put the object, then the row and the audit entry in one transaction;
  if that fails the object is deleted again. A crash between the two leaves an object no row
  names; nothing reads it.
- Without `KUBESEC_S3_BUCKET` the upload and `GET /media/{id}` answer 503 `storage-off`; pages
  without images work.
— Why: there was no upload path, only the certificate PDFs with their own two-method store. The
web app reads pages from core-api's origin, so serving the image from there needs no public bucket
host and no signed links that expire inside a cached page. W4a reuses the trait (`ctf/`).
— Not tested here: `S3ObjectStore` against a real S3 server. `make test-s3` does it against the
compose MinIO (ignored in the ordinary run, like the Keycloak tests).
— Reverse: remove the two routes and `catalog.media`; `platform::objects` stays for whoever uses
it. For another limit change `IMAGE_MAX_BYTES` (the route's body limit follows it).

### D-229
DECISION (2026-12-23, step 20, W2) — The public answer of `GET /api/v1/pages/{slug}` is cached in
Redis per language, key `<prefix>:pages:<slug>:<locale>`, for 60 seconds. Publishing deletes the
page's three keys right after its transaction commits (all three: a language without its own
revision is showing the Uzbek page), so the next request reads the new revision. Saving, discarding
or restoring a draft changes nothing readers see and drops nothing.
- The cached value is the JSON body itself. Only slugs that fit `catalog.pages.slug` reach a key;
  a 404 is not cached.
- Redis not answering is no cache: the page is read from PostgreSQL and a warning is logged. A
  failed delete after publishing is logged as an error; readers then get the old page for up to
  60 seconds.
- The same 60 seconds bound one race: a request that read the old revision just before the commit
  can write it to Redis just after the delete.
— Why: the web app renders the page on every request and has no data cache, and the admin app
cannot tell the web app to revalidate; the one place both meet is core-api.
— Reverse: make `Pages::cached` return `None`; nothing else depends on the cache.

### D-230
DECISION (2026-12-23, step 20, W4a) — CTF flags are kept as keyed hashes under
`KUBESEC_CTF_FLAG_KEY` (32 bytes, hex or base64); without the key every route that touches a flag
answers 503 `ctf-off` and no key is built in.
- One function for everything typed: `hex(hmac-sha256(key, label | 0 | id | 0 | text))` from
  `aws-lc-rs`, with the labels `static` (a challenge's flag and every submission, over the
  challenge id), `dynamic` (a learner's flag, over challenge and user) and `invite` (an event's
  invite code, over the event id). The text is normalised first: trimmed when `flag_trim`
  (default on), lowercased when not `flag_case_sensitive` (default case-sensitive).
- A static flag is right when the stored hash equals the hash of what was typed; the comparison
  is constant time (`subtle`) over the fixed-length hex. A dynamic flag is
  `KUBESEC{<32 hex of the first 16 MAC bytes>}`; it is computed again for the check and never
  stored by the ctf module; its hash goes to `ctf.dynamic_flags` before the lab session is asked
  for. In a team event a team mate's flag counts as right; any other participant's is answered as
  wrong and recorded as a `shared_flag` incident.
- A regex flag cannot be hashed: it is sealed with `SecretSealer` (context
  `ctf-flag-regex:<challenge id>`), at most 500 characters, compiled as `\A(?:pattern)\z` with a
  1 MiB size limit, refused with 422 without `KUBESEC_SEALER_KEY`. This is the one flag kept in a
  recoverable form.
- A dynamic flag needs an `instance` challenge (422 otherwise). A challenge without a flag is not
  published (`ctf-flag-missing`).
- No JSON answer and no audit row has a flag, hash or pattern (the tests search every body). The
  one place a keyed hash or sealed pattern leaves the server is the YAML export (D-232).
— Reverse: changing the key makes every stored hash and invite code useless: set the flags again.

### D-231
DECISION (2026-12-23, step 20, W4a) — An instance challenge's environment is an ordinary lab
session with the purpose `ctf` (labs migration 0007), asked for through a new labs port
`labs::app::LabInstances` (`template`, `start`, `session`). The ctf module never talks to a
driver.
- `start` is the learner's own start with another purpose: confirmed e-mail, the template's plan,
  the kill switch, the queue, one live session per user, the daily minutes and the template's time
  limit all apply; nothing is skipped and nothing new can be bypassed. The session is then used
  through the existing lab routes.
- The caller may give seed values, but only for seeds the template declares (422 otherwise). The
  ctf module gives one: `flag`. A template for a dynamic flag must declare the seed `flag` and use
  `{flag}` in its `setup` (the existing seed syntax); the challenge is refused otherwise, and is
  published only when the template is.
- The given values are written to `labs.session_seeds` in the transaction that queues the session;
  the orchestrator draws the template's other seeds and keeps the stored ones
  (`EXCLUDED.seed || stored`). So the plain flag of a live instance is in `labs.session_seeds`,
  like every other lab seed, for as long as the session's row lives. The contract's "never stored
  in plain" holds for the ctf schema only: the orchestrator is another process and has to get the
  value from somewhere.
- `ctf.instances` (session, event, challenge, user) is not in the contract's table list; the
  monitor's `instancesStarted` and the challenge's `instance` field read it.
— Only the lab cluster shows: the flag really in the pod, two players' instances not reaching each
other, and the setup step on the real drivers.

### D-232
DECISION (2026-12-23, step 20, W4a) — A challenge as YAML: one document, snake_case keys, checked
against `api/ctf-challenge.schema.json` (draft-07) with the line and column of every error, like a
lab template.
- Import takes `flag: {kind, value}` (hashed at once) or `flag: {kind, hash}` / `{kind, sealed}`.
  Export writes `hash` for a static flag, `sealed` for a pattern, nothing for a dynamic one, and
  always the challenge's `id`: hash and sealed text are bound to that id, so a file with either
  needs its `id`. Such a file imports back only on a server with the same keys.
- Import replaces the challenge with the file's `id`, else the one with its slug, else creates a
  draft. Hints keep their ids when the file has them. Attachments are listed in an export (name,
  sha256) and ignored on import.
- The export is the one answer with a keyed hash in it; it is an administrator's route.

### D-233
DECISION (2026-12-23, step 20, W4a) — KUBE for a CTF solve: the outbox event `ctf.solved`
(`eventId`, `challengeId`, `userId`, `points`) carries the value at the moment of the solve;
gamification credits it once to the user who typed the flag (reason `ctf.solved`) and awards
`first-flag`. In a team event only that member is credited. A later disqualification, a hidden
challenge or a falling dynamic value take nothing back: the ledger is not the scoreboard.

### D-234
DECISION (2026-12-23, step 20, W4a) — The scoreboard is computed on every read from solves and
hint unlocks. A dynamic challenge is worth `points − (points − min) × n² / decay²` (not below
`min`), where `n` is the number of solves before; on the board every solver has what the latest
solver got. Hidden challenges give no points while hidden. Disqualified scorers are not on the
learners' board and not in the solve counts; the administrator's board has them unranked, with the
reason. Ties go to the earlier last solve.
- Freeze: from `freeze_at`, and after the end until an administrator reveals the final board,
  learners get the board as it was at the freeze. The contract names that state but no switch, so
  `PATCH /admin/ctf/events/{id}` takes `scoreboardRevealed` (column `scoreboard_revealed`). A
  challenge's `value` and `solves` stay live during the freeze.
- Learners' rows have `isMe`, and `name` is null for a private profile. The board and the stream
  of an `everyone` event are for any signed-in user; of a `class` or `invite` event for its
  participants.

### D-235
DECISION (2026-12-23, step 20, W4a) — Hints are taken explicitly, also free ones; the cost is
charged once per scorer (the team in a team event). `unlockAfterMinutes` counts from the event's
start, for a hint added during the event from its creation.

### D-236
DECISION (2026-12-23, step 20, W4a) — The submission log keeps who, which challenge, when,
whether it was right, the keyed hash of what was typed and its length; never the text. The admin
routes return the length, never the hash. A try over a rate limit (10 a minute per
user, 5 a minute per user and challenge, sliding windows in Redis) is answered 429 with
`Retry-After`, is not evaluated and is not logged. Wrong invite and team codes are limited to 10
in 10 minutes per user. 15 wrong flags in 5 minutes by one user in one event make one
`wrong_burst` incident.

### D-237
DECISION (2026-12-23, step 20, W4a) — Attachments: `POST …/attachments` takes the raw body, at
most 20 MiB (`admin::CTF_ATTACHMENT_BODY_LIMIT` in core-api's `body_limits`; over it 413), stored
through `platform::objects` under `ctf/<challenge>/<attachment>` and always served as
`application/octet-stream` with `Content-Disposition: attachment` and `nosniff`, to participants
of a started event. At most 20 files per challenge; names have no path separators.
- The server's request timeout stays 15 seconds for this route too, so 20 MiB needs about
  11 Mbit/s from the administrator's browser to core-api. A slower line gets 504; raising the
  timeout for one route is a change in `platform::http` that was not made here.
— Not tested here: the route against a real S3 server (the tests use `MemoryObjectStore`).

### D-240
DECISION (2026-12-24, step 21, W1a) — One table, `catalog.content_revisions`, keeps the title,
summary and blocks of lessons and docs pages, keyed by owner (`owner_kind` `lesson` or `doc`,
`owner_id`) and language. Besides the contract's columns it has `plain` (the words of the blocks,
for the search and the reading time), `search` (the `tsvector`, set while published),
`imported_at` and `import_hash` (D-248), `returned_by` and `returned_at`.
- The old places are not read any more and stay for one step: `lessons.title`,
  `lessons.short_title`, `lessons.body` of text lessons, `lesson_translations.title`,
  `short_title` and its `body` of text lessons, `doc_groups`, `docs_pages`. A lab lesson's
  `LabBody` (`lessons.body`, and its translation in `lesson_translations.body`) stays where it is
  and is read as before. `shortTitle` and the docs navigation `label` are in the revision's `meta`.
- `catalog.migrate_legacy_content()` copies the old places into the new tables and adds only what
  is missing. Migration `0004_content.sql` ends with it; `seed/dev.sql` and the test helper
  `catalog::testing::insert_course` call it, because they still write the old way.
- The course editor of step 9 (`POST/PATCH /admin/.../lessons`) keeps its shape and publishes at
  once, as it always did: what it saves becomes the next published Uzbek revision. Its `DocBlock`s
  replace the revision's blocks only when they differ from what it was given, so opening and
  saving a lesson there does not flatten a table or tabs.
- Every `CatalogQueries` read shows only lessons whose Uzbek revision is published.
  `course_for_editing` shows all of them, for the administrator's course page.
— Not tested here: the migration on a copy of the production database.

### D-241
DECISION (2026-12-24, step 21, W1a) — One block module, `catalog::blocks` (`catalog::pages`
re-exports the step 20 names). `PageBlock` holds both sets; `clean_page` accepts the step 20
types only, `clean_content` the reading set: `heading` (with `id`), `richText`, `image`, `code`,
`terminal`, `callout` (`note`, `warning`, `security`), `table`, `tabs`, `quiz`, `labLink`,
`visual`, `video`. Limits: 300 blocks and 400 KiB a text, 2 to 8 tabs, no tabs in tabs.
- A heading without an `id` gets one from its text; ids are unique in a text.
- Code languages are a fixed list (`bash`, `sh`, `yaml`, `json`, `hcl`, `dockerfile`, `go`,
  `python`, `rust`, `sql`, `ini`, `toml`, `diff`, `text`).
- What a block points at (image, quiz of the same course, lab template, visual lesson, recording)
  is not checked when a draft is saved, and is checked when it is submitted or published.
- A `visual` block stores `visualId` only. `catalog::app::content::VisualLookup` answers whether
  it exists; its default knows none. The visual-lesson code gives its own to
  `catalog::Content::with_visuals` in `core_api::app::content`.

### D-242
DECISION (2026-12-24, step 21, W1a) — Review states are `draft`, `submitted`, `published`,
`superseded`. One working copy (draft or submitted) and one published row per owner and language;
a trigger makes published and superseded rows final. A teacher cannot save, discard or submit a
submitted copy (409 `submitted`); an administrator can save it (it stays submitted), return it
with a note, or publish it. Publishing does not need a submit. `baseUpdatedAt` is compared with
the working copy's `updatedAt` (409 `stale-draft`).
- The teacher routes are in the admin crate (`/api/v1/teach/...`, tag `teach`) under their own
  guard, so that every write commits with its audit entry (`details.as` is `teacher`). The guard
  wants the `teacher` realm role (else 403, administrators without the role too) and
  `catalog.course_teachers` (else 404).
- A teacher adds `text` lessons only. `visual` is refused (422) until visual lessons are merged.
- A teacher restores only revisions they wrote, and changes shared metadata only while the
  lesson's Uzbek text is not published (409 `lesson-published`).
- More audit actions than the contract lists: `content.meta_update`, `content.lesson_create`,
  `course.teachers_set`, `docs.node_create`, `docs.node_move`, `docs.node_delete`,
  `docs.section_name`.

### D-243
DECISION (2026-12-24, step 21, W1a) — The docs tree has at most 4 levels and only sections have
children. A section needs its Uzbek name first. A page's address in a language is the slugs from
the root: a section's slug in that language, else Uzbek; the page's published slug there, else
Uzbek. `doc_paths` is refreshed when a page is published, a node is moved or a section is named;
the old address stays with `current = false`. An address that is or was another page's is refused
(409 `path-taken`), a slug a sibling answers to in that language too (409 `slug-taken`).
- `comment_key` is `group/slug` for a migrated page, else the page's id; it never changes. The
  community module takes `doc:{uuid}` next to `doc:{group}/{slug}`.
- `GET /docs/page?path=` looks the address up in the asked language, then in the others. It
  answers the page and sets `redirectTo` when the address is not the current one of the asked
  language. The server does not send an HTTP redirect.

### D-244
DECISION (2026-12-24, step 21, W1a) — The routes the web app of step 19 reads keep their fields
and gain the new ones.
- The learner lesson view keeps `blocks` as `DocBlock`s, made from the new blocks (a table
  becomes paragraphs; images, tabs' frames and embeds are left out). The new blocks are in
  `content`.
- `GET /docs/{group}/{slug}` keeps `group`, `slug`, `title`, `lead`, `blocks`, `prev`, `next`,
  and has the page of `GET /docs/page` in `page`.
- `GET /docs` answers the tree; each node also has `slug`, `label`, and for a section `items`
  (its own pages as `{slug, label}`).
- `PUT /lessons/{id}/progress` answers `anchor` only when the request had one.

### D-245
DECISION (2026-12-24, step 21, W1a) — A lesson's reading position is the `id` of a heading, kept
in `learning.lesson_anchors` (migration `0004_anchor.sql`; `0003` is left for the visual lesson
kind). The view returns it only while the published text still has that heading.
`remainingSeconds` sums, over the lessons that are not done, the lesson's `duration_seconds`, or
for a text lesson without one its Uzbek words at 200 a minute, rounded up to whole minutes.

### D-246
DECISION (2026-12-24, step 21, W1a) — Docs search is PostgreSQL full text: `russian` for ru,
`english` for en, `simple` for uz (PostgreSQL has no Uzbek configuration). Title has weight A,
summary B, text D. The query is built in the server: the words (letters and digits) joined by
AND, the last one as a prefix. A page without a published text in the asked language is searched
in Uzbek. The excerpt is plain text from `ts_headline`.
- The limit is 30 searches a minute per address, a fixed window in Redis. The address is the last
  entry of `X-Forwarded-For` (the one the proxy in front wrote); requests without the header
  share one bucket.
— Not tested here: the limit behind the production proxy.

### D-247
DECISION (2026-12-24, step 21, W1a) — Markdown is our own dialect with our own parser and writer
(`catalog::markdown`; no Markdown crate was added, the front matter is read with `saphyr`). It
has exactly what the blocks can say: `## Heading {#id}`, paragraphs and lists with `**bold**`,
`_italic_`, `` `code` `` and links, fenced code with `title="…"`, a `terminal` fence (`$ ` lines
are commands), `> [!NOTE|WARNING|SECURITY] Title`, pipe tables, `![alt](media:<uuid> "caption")`,
`::lab`, `::visual`, `::quiz`, `::video`, `:::tabs` with `@tab`, and `::break` between two
paragraphs blocks. HTML stays text. An unknown directive is an error with its line.

### D-248
DECISION (2026-12-24, step 21, W1a) — `core-api content import <dir> [--dry-run]` reads
`courses/<code>.yaml`, `lessons/<code>/<nn>-<slug>.<locale>.md`, `docs/<section>/…/_section.yaml`
and `docs/<section>/…/<slug>.<locale>.md` (the file name is the page's Uzbek slug).
- It writes drafts only. A missing course (status `draft`), module, lesson (kind `text`), docs
  section or page is created; names that exist are not changed. A module without a title is
  named `Modul N`, a section without one by its slug.
- A course file has `code`, `slug`, `level`, `title` and `summary` (each `{uz, ru, en}`) and
  `modules` (a list of `title`); any other key fails the file. The summary is the lead of the
  course page and, like the titles, is written only when the course or its translation is
  created (added when the first lesson drafts were imported: they came with course summaries).
- Each draft keeps the SHA-256 of its file and the time of the import. A file with the same hash
  writes nothing. A working copy saved after the import, or waiting for review, is left alone and
  reported as `edited-since`.
- One transaction for the run, a savepoint per file; a failed file is reported and the others go
  on; the command exits non-zero when a file failed. A dry run rolls back.
- One audit entry `content.import` per written draft, actor the nil UUID, `details.as`
  `command`. The Uzbek file of a lesson also sets its shared metadata.

### D-249
DECISION (2026-12-24, step 21, W1a) — A `video` block names either `lectureId` (a live lesson
with a recording; its `recording_url` is the `embedUrl`) or `url`. A `url` is accepted only when
it is `https://` and its host is in `KUBESEC_CONTENT_VIDEO_HOSTS` (comma-separated; empty by
default, so only recordings work). For an allowed host `embedUrl` is the `url` itself.
- A `labLink` and `relatedLabs` show the titles of published lab templates, in Uzbek (the lab
  list has no per-language title yet).
### D-250
DECISION (2026-12-23, step 21, W3a) — A visual lesson is one document for all languages
(`catalog.visual_revisions.data`, jsonb). Every text is `{uz, ru?, en?}`; Uzbek is required. A
language is present only when every text of the document has it; a reader who asks for a
language that is not present gets the whole lesson in Uzbek (`locale: "uz"`,
`localeFallback: true`), never a mix. Admin answers name per language what is missing as JSON
pointers into `data`. Code (`steps[].code.text`) is not per language.
- Rejected: one row per language. The scene and the step states would be copied three times
  and could drift apart.

### D-251
DECISION (2026-12-23, step 21, W3a) — The scene is a grid (`cols`, `rows`, 4 to 24 each; `x`
grows right and `y` down from 0) with groups (rectangles), nodes (one cell each, no two nodes in
one cell) and links between two different nodes. Ids are unique among groups, nodes and links
together; step ids are unique among steps. A step names only what differs: a link it does not
name is `hidden`, a node it does not name is `normal`. The reader answer expands every step to
the state of every link and node, so a client draws a step without looking at other steps.
- Added to the contract: optional `steps[].short` (1 to 40 characters per language), the label
  of the step button on the design board.
- Pixels, colours and icons are not in the document; the client draws a kind in the theme.

### D-252
DECISION (2026-12-23, step 21, W3a) — A save runs in this order and answers 422 with every
problem found at the first stage that fails: texts are cleaned (plain texts: line breaks and
tabs to a space, control characters removed, trimmed; `code.text`: line breaks and tabs kept,
CRLF to LF) → size (at most 256 KiB) → `api/visual-lesson.schema.json` (draft-07, crate
`jsonschema`) → rules a schema cannot state, in code: unique ids, links and steps name what
exists, coordinates inside the grid, one node per cell, `description` in every language the step
has, safe `href` in rich text (the step-20 rule), a real date in `lastChecked`. `field` is a
JSON pointer into the request body (`/data/steps/1/links/b-a`); codes: `required`, `unknown`,
`type`, `length`, `range`, `format`, `duplicate`, `reference`, `overlap`, `loop`, `href`, `date`.
- `labTemplate` is checked against the lab templates on submit and publish, not on every save:
  a draft may name a lab that is written next.
- An administrator may edit a submitted working copy and it stays submitted; an author
  (`VisualActor::Author`, for the teacher routes) is answered 409 `submitted`. Restore and
  import always leave a draft.

### D-253
DECISION (2026-12-23, step 21, W3a; changed 2026-12-24 after the merge of W1a) — Lesson kind
`visual`: `catalog.lessons.kind = 'visual'` with `visual_id` → `catalog.visual_lessons`;
`learning.lesson_progress.lesson_kind` accepts it. Like every lesson it has its title and summary
in `catalog.content_revisions` (D-240) and is visible once its Uzbek revision is published. The
client reports completion at the last step and the report is the proof, as for a text lesson
(10 points). The learner's lesson view answers `visual: {slug}`; the document comes from
`GET /api/v1/me/learning/courses/{slug}/lessons/{lesson}/visual` under the lesson's own access
rule (added to the contract, because a paid course's visual lesson is not public, D-254).
- A course is not published while a visual lesson learners would see shows nothing published;
  in a published course the course editor cannot point one at nothing or at an unpublished one;
  the Uzbek text of a lesson of kind `visual` is not published before its visual lesson is
  (422).
- Publishing a new revision of a visual lesson changes what learners of every course that uses
  it see; their completion stays.
- Teachers (this replaces D-242's point that a teacher adds `text` lessons only): `POST
  /teach/content/courses/{courseId}/lessons` takes `kind: "visual"` with `visualId`, a visual
  lesson the teacher created or a published one (else 422 at `visualId`). `/api/v1/teach/visual-lessons`
  has the administrator's routes without `publish`, `return`, `import` and the review list, for
  the visual lessons the caller created (`visual_lessons.created_by`); anyone else's is 404.
  Course assignment is not asked: a visual lesson belongs to no course. A teacher restores only
  a revision they wrote (403). The audit entries have `details.as: "teacher"`.
- Review: submitted visual lessons are listed by `GET /api/v1/admin/visual-lessons/review`, next
  to `GET /admin/content/review`. Rejected: one list. `ContentReviewItem.kind` is the owner kind
  of `content_revisions` (`lesson`, `doc`) with a language per item; a visual lesson has neither.

### D-254
DECISION (2026-12-23, step 21, W3a; changed 2026-12-24 after the merge of W1a) —
`GET /api/v1/visual-lessons/{slug}` needs no account and answers the published revision only
when a public text shows the visual lesson: a published docs page has it in a `visual` block
(also inside a tab), or a lesson learners see in a published free course (`price_plan = 'free'`)
is it or has it in a block of a published text. Everything else is 404 there, also a published
visual lesson nothing shows.
- Learners of other courses read it under the lesson's access rule: `…/lessons/{lesson}/visual`
  for a lesson of kind `visual` (D-253) and
  `GET /api/v1/me/learning/courses/{slug}/lessons/{lesson}/visuals/{visualSlug}` for one a
  `visual` block of the lesson's published text shows (both added to the contract).
- `catalog.shows_visual(blocks, id)` (in `0005_visual.sql`) looks for the block with a JSON path;
  the public route runs it over the published texts on every request. The answer is not cached.
- `labTemplate: {id, title}` is in the answer only when the template is published.
- `catalog::Visuals` implements `VisualLookup` (D-241): a block may name any visual lesson that
  exists; readers get `slug` and `title` only for a published one.
— Not tested here: `labTemplate` against the real labs module (the tests use a fake port; the
  port over `labs::app::LabInstances` in core-api is only compiled). The cost of the public
  route's search with many published texts.

### D-255
DECISION (2026-12-24, step 21, W4a) — The teacher's home is one answer, `GET /api/v1/teach/home`
(realm role `teacher`, as the other `/teach` routes: an administrator without the role gets 403),
built in the admin module from the ports of the modules that own the data: `classroom::app::
TeacherQueries` (new), the live module's lectures, the catalog's `teacher_content` and visual
lessons. Nothing in it reads another module's tables.
- `classes`: the classes (not archived) where the caller is a class teacher, owner or co-teacher.
  `averageProgress` is the gradebook's number. `nextLive` is the class's first lesson on air or
  planned in the window, whoever teaches it.
- `live`: the caller's own lessons, `scheduled` or `live`. `today` is "on air, or starts before
  the end of today in Tashkent (UTC+5)"; `upcoming` is the 14 days after that.
- `stuck` (`?days=`, 1–60, default 7; else 422): a student with at least one assignment not
  completed, whose last work is `days` whole days old or more. Work is a write to
  `learning.lesson_progress` or a lab session started or passed, anywhere on the platform, not
  only in the class's assignments. A student who has done nothing is counted from the day they
  joined the class. A student without an open assignment is never listed. Rejected: counting
  sign-ins (we do not store them) and failed quiz attempts (the assessment module keeps them,
  but a port for one more date was not worth it; a passed quiz completes the lesson and counts).
- `drafts`: the working copies of lesson texts the caller wrote last (D-242) and of the visual
  lessons the caller created (D-253), newest first. `state` is `draft`, `submitted`, or
  `returned` (a draft with a review note). A visual lesson is one document for all languages:
  `locale` is `uz`, `courseTitle` is `null`, the title is the Uzbek one, else the slug. A visual
  lesson without a working copy (published, nothing in progress) is not listed.
— Not tested here: `today` against the clock (the tests plan lessons days ahead, so that they do
  not depend on the hour they run at); a lesson on air; the cost with many classes (one query
  set per request, no cache).

### D-256
DECISION (2026-12-24, step 21, W4a) — Classroom (`0002_teacher.sql`): two more assignment targets
and two progress pages.
- `kind: "lab"`: `targetId` is the id of a published lab template (text, not a UUID). It is done
  when the student passed that lab in any session (lesson, catalogue, playground, CTF; not an
  administrator's test run) at or after the moment the assignment was made; an earlier pass does
  not count, the teacher asked for it to be done now. `kind: "quiz"`: `targetId` is a quiz lesson
  of a published course; done when the lesson is completed, which for a quiz is a passed
  attempt. An unknown target is 422 at `targetId`.
- Contract change: `assignments.target_id` is text and `course_id` is `NULL` for a lab, so
  `AssignmentTarget.id` and `AssignmentDraft.targetId` are strings (a UUID in text for the other
  kinds) and `AssignmentTarget.courseId` may be `null`. The gradebook, its CSV and the deadline
  job read the new kinds through the same code.
- `GET /classes/{id}/students/{userId}/progress`: the student's lessons in the courses the
  class's assignments name (done, completion time, best quiz score, last write), the assigned
  labs, and the gradebook cells. `GET /classes/{id}/progress?courseId=`: per lesson how many
  students completed and how many only started; labs the same (left out with `courseId`). Both
  are for the class's teachers and administrators; a student of the class gets 403, anyone else
  404, a user who is not a student of the class 404.
- Ports: `Completions` (what the worker's deadline job needs too) gained lab sessions;
  `StudentWork` (core-api only) has lesson activity, quiz scores and last activity. The labs
  module answers through `labs::app::LabWork` (`PgLabWork`), learning and assessment through
  two new queries each on their existing ports.
— Not tested here: a lab session that passes through the real orchestrator (the tests insert the
  session row); the worker's deadline job with the real labs port (compiled, tested with fakes).

### D-257
DECISION (2026-12-24, step 21, W4a) — "Work to grade" is the overdue list. Nothing in the code
waits for a teacher's decision: quizzes and labs are checked by the platform, a lesson is
completed by the learner, and an assignment has no submission, mark or comment. A late
completion with `allowLate: false` is shown as `overdue`; it is not a question to the teacher.
So `toGrade` lists each assignment of the teacher's classes whose deadline has passed and that
some students have not completed, with their names, the oldest deadline first. No grading model
was added; one needs a product decision (what is handed in, who sees the mark) first.

### D-258
DECISION (2026-12-24, step 21, W4a) — Announcements: `PATCH
/classes/{id}/announcements/{announcementId}` changes the text, for its author only (another
teacher of the class and an administrator get 403; an archived class 409); the answer and the
feed have `editedAt`. `DELETE` is now for the author and for administrators. Before, any teacher
of the class could delete a colleague's announcement: that is a change of the contract.
- Audit: `classroom.announcement_audit` (class, announcement, actor, `edited` or `deleted`, the
  text before the change, time), written in the same transaction. Rejected: `admin.audit_log`,
  which belongs to the admin module and records what staff do in the admin routes; a class
  teacher's own announcement is classroom data. The rows go with the class (`ON DELETE CASCADE`).
  No route reads the table yet.

### D-259
DECISION (2026-12-24, step 21, W4a) — A teacher's public page: `accounts.teacher_profiles`
(`0005_teacher_profiles.sql`), one row per user.
- `GET`/`PUT /api/v1/teach/profile` (role `teacher`): `slug` (3–41 of `a-z`, `0-9`, `-`, not
  starting with `-`; unique, else 409 `slug-taken`), `public` (default `false`: the page is
  opt-in), `photoMediaId` (an image of `POST /teach/media`; unknown is 422), `bio` in `uz`, `ru`,
  `en`: plain text, at most 1000 characters each, line breaks kept, markup not interpreted.
- `GET /api/v1/teachers/{slug}` needs no account. 404 unless the page is public, not taken down,
  and the account is not blocked and still has the `teacher` role in our profile (the stored
  roles of D-114, which follow the newest token; a role taken away in Keycloak hides the page
  when the profile learns of it). The answer has the display name, photo, text, the published
  courses the teacher is assigned to and their live lessons with `access: public` in the next 60
  days. It has no e-mail address and no user id. The text is in the language of
  `Accept-Language` when the teacher wrote one, else Uzbek (`localeFallback: true`), else `null`.
- `POST /api/v1/admin/teachers/{userId}/hide {hidden}` (administrators) takes the page down
  whatever the teacher chose; audited as `teacher.profile_hide`. The teacher sees
  `hiddenByAdmin` and cannot undo it.
- The routes are in the admin module, next to the other `/teach` routes, over the port
  `accounts::app::TeacherProfiles`. The photo check is `PageEditor::image_exists` in the catalog
  (one new method; no catalog migration).
— Not tested here: the photo upload itself (the test inserts the media row: the test stack has
  no object storage); a role removed in Keycloak (the test sends a newer token without it).

### D-260
DECISION (2026-12-26, step 21, lead) — Saving a lesson or docs text without `baseUpdatedAt` means
"there was no working copy when I opened it", as for visual lessons (D-250 on). Before, it meant
"do not check": an editor opened on a text without a draft replaced, without a word, a draft that
someone else had saved meanwhile. Found with two administrator sessions on the real stack.
- A teacher who writes to a copy in review still gets 409 `submitted`; that is checked first.
- Importing one text's file (`POST …/import`) still replaces the working copy: that is what it is
  asked to do. `core-api content import` is unchanged (D-248: `edited-since`).
— Rejected: an "overwrite" flag. The editors already overwrite on request by naming the newer copy.
— Reverse: compare only when `base_updated_at` is present, in `save_draft`.

### D-277
DECISION (2026-12-27, step 22) — Per-address limits are HAProxy stick tables (kubesec-deploy
`production/haproxy/haproxy.cfg`): sign-up 100 in 15 min, reset 20 in 1 h, sign-in 120 in 5 min,
flags 120 in 1 min, uploads 60 in 5 min; partner networks 500, 60, 600, 600 and 300. Sized for a
class of 30 behind one address. The key is the socket's address, IPv6 by /64; a client's own
`X-Forwarded-For` is dropped. Refused requests are not counted; the answer is 429 with
`Retry-After`, in uz, ru and en. On the web and admin hosts a request is recognised by its body and
not its path, because Next.js runs an action from any page: multipart is a form a person filled in
(a flag) or, from 16 KiB, an upload; `text/plain` is the app itself and is not counted. Partner
ranges are in `haproxy/partners.lst`, on the server only; HAProxy starts without it. The log has
paths and no query strings, which carry reset tokens and download signatures. — Limits in the proxy
stop a flood before it reaches Keycloak or core-api, and HAProxy needs no plugin for them (the
owner kept it over Caddy). — Exempting private addresses (not needed: the token endpoint, which web
and admin call, is not counted at all); limiting every POST.

### D-278
DECISION (2026-12-27, step 22) — No second per-account sign-in limit in HAProxy. Keycloak counts
wrong passwords and one-time codes per account, whatever the address: measured on 26.8.2, the 10th
failure locks the account for 1 minute, growing to 15. A stranger can keep an account locked this
way with one try per lock; a shorter cap would ease that and let a guesser try more often, so the
realm's settings stay as they are. — A count keyed on the submitted name would refuse nothing more,
give a stranger a second way to lock an owner out, and make the proxy read bodies that hold
passwords. — `maxFailureWaitSeconds` 300 instead of the default 900.
**Replaced by D-299**: the lock on the account is gone.

### D-279
DECISION (2026-12-27, step 22) — HSTS has one source, HAProxy: `max-age=31536000;
includeSubDomains` on every answer of every host, its own redirects and errors included, replacing
what an app sends. — Every name under the domain is served there over TLS, and a forged
`http://x.<domain>` could otherwise set cookies for the whole domain. No preload: leaving that list
takes months. — HSTS in each app. Going back takes `max-age=0` for a year.
**The value changed with D-298.**
### D-261
DECISION (2026-12-27, step 22, worker A) — Each service logs in to PostgreSQL with a role of its
own; no service uses the superuser `kubesec` any more. kubesec-deploy `postgres/roles.sh`, run by the
compose job `db-roles` before `migrate` on every `up`, sets the roles on new and existing volumes;
running it again changes nothing. The rights are what the code uses (docs/security.md, "The
database").
- `kubesec` stays a superuser: PostgreSQL does not let the role it was initialised with be anything
  else. It is for the script, backups and people.
- Three roles for the lab services in place of one `kubesec_labs`: lab-checker needs `learning` and
  `catalog` (a passed lab completes its lesson), terminal-gateway only reads `labs`. So the passwords
  are `KUBESEC_DB_{OWNER,API,WORKER,LAB_ORCHESTRATOR,LAB_CHECKER,TERMINAL_GATEWAY}_PASSWORD`.
- On an existing volume the schemas and their tables, sequences, functions and types change owner one
  by one (`REASSIGN OWNED` refuses the bootstrap superuser); no row is touched.
- Default privileges of `kubesec_owner` cover the tables of later migrations. They would also open
  `_sqlx_migrations`, so `core-api migrate` ends with taking every right but the owner's from those
  tables.
- `kubesec_owner` has CREATE on the database: sqlx begins with `CREATE SCHEMA IF NOT EXISTS`, which
  asks for it even when the schema exists.
- A new module adds its schema to `roles.sh`, deployed before the module's image. kubesec-deploy
  `make test` compares the script with the migrations here.
— Rejected: one role per module inside core-api. It is one process with one pool; the module
  boundaries there are the code's (scripts/check-boundaries.sh).
— Reverse: `KUBESEC_DATABASE_URL` with the superuser still works on such a database.

### D-262
DECISION (2026-12-27, step 22, worker A) — This repository's own `compose.yaml` keeps the superuser
login. It is a developer's throwaway database on 127.0.0.1, used with sqlx-cli and test fixtures.
The stack that people run, and `make dev`, are in kubesec-deploy and have the roles.

### D-263
DECISION (2026-12-27, step 22, worker A) — `KUBESEC_ENV=production` (kubesec-deploy's production
compose file) makes core-api refuse to start when `KUBESEC_CTF_FLAG_KEY` is empty, not 32 bytes, or
an example. An example is a key with fewer than 16 different byte values or whose bytes count up; a
list of known placeholders would miss the next one, and 32 random bytes fail the rule less often
than once in 10^14. The error names the variable, never the value. `core-api migrate` does not need
the key. Anywhere else an empty key still means "CTF off" (503 `ctf-off`).

### D-264
DECISION (2026-12-27, step 22, worker A) — The flag key can be rotated. A stored hash is
`<key id>:<hash>`; the id is the first 8 hex digits of HMAC(key, "key-id"). `KUBESEC_CTF_FLAG_KEYS_OLD`
holds the earlier keys: what they made is still accepted, new hashes use the current key only.
Hashes without an id (all from before this step) are compared under every configured key; no migration
rewrites them, because the flags themselves are not stored. Comparisons stay constant-time and try
every key.
- Dynamic flags are computed, not stored, so one is right if any configured key makes it: an
  environment that started before the rotation holds the old key's flag. When the old key leaves the
  list, such an environment has to be started again.
- Known limit: an environment started again after a rotation replaces the user's row in
  `ctf.dynamic_flags`. If someone else then submits that user's flag from before the rotation, it is
  counted as wrong but no longer reported as shared.
- A hash imported from a challenge file with the id of a key that this server does not have is
  accepted by the import, as a hash made with another server's key was before; no flag matches it.
- After a leak the old key has to leave the list; the steps are in runbook.md section 6.

### D-265
DECISION (2026-12-27, step 22, worker A) — Uploads are limited per account: 30 a minute and 300 an
hour, together over `POST /admin/media`, `POST /teach/media` and CTF attachments, across sessions,
addresses and instances (Redis). A lesson has a dozen or two images, so filling one, even by dropping
them all at once, stays below; at 2 MiB an image an account can store at most 600 MiB an hour. Over
it: 429 `rate-limited` with `Retry-After`. The slot is taken after the role check and before the body
is read; an upload that is then refused (type, size) also counts.
- Constants, not settings: nobody has asked for other numbers, and a setting would need checks and a
  place in two repositories.
- Imports of texts, labs and challenges (JSON or YAML, at most 1 MiB, administrators and teachers)
  are not counted: they are ordinary requests.
- The sliding window that the CTF and the live chat each had is now one: `platform::limits`.

### D-266
DECISION (2026-12-27, step 22, worker A) — core-api and the other services built on
`platform::http` put `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and
`Content-Security-Policy: default-src 'none'; frame-ancestors 'none'` on every answer, errors
included; a handler's own value wins (media: `sandbox`). They serve JSON and files, no pages, so the
strictest policy costs nothing. HSTS stays the proxy's.
### D-270
DECISION (2026-12-27, step 22, 1.5) — Every YouTube broadcast is `unlisted` before and during its
lesson, for `public` lessons too. Replaces D-102. It is checked, not assumed:
- `create` reads the new broadcast back (up to 3 times, 0.5 s apart, while YouTube does not list it
  yet) before a stream is made. Another privacy, an unknown one or no answer: no key is stored, the
  broadcast is deleted, and when that fails too it goes to the worker, which deletes it or makes it
  private (D-272). The work runs in a task of its own, so a browser that leaves cannot stop it half
  way. Two first requests at once: the second one's broadcast is removed again.
- Each request for the stream key, and each new key, reads the privacy first: 409
  `video-not-unlisted`, or the usual refusal when YouTube does not answer. This also covers lessons
  planned before this change and changes made by hand in YouTube Studio.
- Updating a planned lesson sends `unlisted` again. Going on air corrects a broadcast that is not
  `unlisted` and reads it back; if it stays wrong, the lesson does not start.
- `GET …/studio` still opens in that case. It shows the ingest address without the key.
— Not covered: if the answer to `liveBroadcasts.insert` is lost on the way, we do not know the new
broadcast's id. It stays on the channel, `unlisted` as asked, without a stream, until somebody
deletes it.
— Costs: one unit of quota and one call to YouTube for each request of the key.

### D-271
DECISION (2026-12-27, step 22, 1.5) — A lesson has its own broadcast and its own stream. The
channel's default ones are refused: `snippet.isDefaultBroadcast`, `snippet.isDefaultStream`, and a
stream that is not `isReusable: false`. Google says both defaults belong to the retired "Stream now"
workflow, and that YouTube has made no default streams since October 2020
([liveBroadcasts](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts),
[liveStreams](https://developers.google.com/youtube/v3/live/docs/liveStreams), read 2026-12-27).
We never ask for them; the check costs nothing, since the same answers are read anyway.

### D-272
DECISION (2026-12-27, step 22, 1.5) — After a lesson the worker sets its video's privacy.
- Ending (or cancelling) a lesson writes the wish into `live.video_changes` in the same transaction;
  one row per video, a newer wish replaces an older one (`revision`). The worker's job
  `live-video-privacy` runs every 15 seconds where YouTube (or the fake) is configured.
- Attempts: after a failure it waits 30 s, 2 min, 10 min, 30 min, 1 h, 3 h, 6 h, 12 h and 12 h, 10
  attempts in about 34 hours: longer than a day, because a used-up quota comes back at midnight
  Pacific Time. Then the change is `failed` and stays in the admin app's list until an administrator
  tries again. Every kind of error is tried again, refusals too: a forgotten authorization is
  repaired by connecting the channel again.
- The call: `liveBroadcasts.update` with `part=id,status` (1 unit), which works on the broadcast we
  know. Google's update page names no state in which it is allowed or not; the errors page lists 400
  `MODIFICATION_NOT_ALLOWED`. When YouTube refuses, `videos.update` changes the same field on the
  video (50 units), as the broadcast resource's page allows; it resets what its part leaves out, so
  `embeddable`, `license`, `publicStatsViewable` and `selfDeclaredMadeForKids` are read and sent
  back. Either way the privacy is read again, and only that counts. Pages (read 2026-12-27):
  [liveBroadcasts.update](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts/update),
  [liveBroadcasts](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts),
  [errors](https://developers.google.com/youtube/v3/live/docs/errors),
  [videos.update](https://developers.google.com/youtube/v3/docs/videos/update),
  [quota](https://developers.google.com/youtube/v3/determine_quota_cost).
- One attempt at a time per video (`pg_try_advisory_xact_lock`), so an older wish cannot reach
  YouTube after a newer one. The lock's transaction stays open during the calls to YouTube: one
  database connection per change, at most one in the worker.
- A cancelled lesson that was never on air is deleted (D-103) by the request, or by the worker when
  YouTube failed; cancelling no longer fails because YouTube does. What cannot be deleted is made
  private.
- The outcome is audited as `live.video_privacy`, `done` or `failed`, by the server (nil user id).
  The live module writes through a port (`live::app::LiveAudit`), which the admin module implements,
  because the audit log belongs to the admin module. **The worker therefore inserts into
  `admin.audit_log`.**
— Rejected: doing it in the request that ends the lesson (a teacher would wait for YouTube, and a
failure would have nobody to try again); an outbox event (its retries are not made for a day and a
half, and nobody sees them).

### D-273
DECISION (2026-12-27, the owner; step 22, 1.5) — Private after the lesson is the default; the
platform's setting and each lesson's own choice can say `unlisted`.
- `live.settings.video_after` (admin app, Live page) and `live.lectures.video_after` (`NULL`: the
  setting). The lesson wins. The setting counts at the moment the lesson ends; a later change of the
  setting does not touch lessons that are over. A choice after the end changes the video at once.
- A `private` video does not play on our page. Such a lesson offers no recording
  (`recordingExpected: false`, `recordingUrl: null`, state `ended`), the recording poll leaves it
  out, and a `video` block with this lesson has no address. When the video becomes `unlisted`, the
  recording is asked for at once and the lesson is `recording_ready` again, for those whom its
  access rule lets in.
- Lessons that were over before this change keep their videos as they are: the migration records
  `unlisted` as their own choice. A `public` lesson of that time is still **public** on YouTube.
  The video card says so; "Hide" or a choice changes it.
— Rejected: hiding every old video in the migration. Learners would lose recordings nobody decided
about.

### D-274
DECISION (2026-12-27, step 22, 1.5) — "Hide on YouTube" wins over a lesson set to `unlisted`. It
makes the video private now **and** writes `private` as the lesson's own choice. So the end of the
lesson, the worker, a retry and a change of the setting all agree with it; only a person's later
choice of `unlisted` (or of the setting, when that is `unlisted`) shows the video again.
- On air: 409 `lesson-on-air` first, `confirmLive: true` then. The lesson goes on, but new viewers
  get 409 on `join` and the stream key is refused. A choice of `unlisted` while the lesson is still
  on air waits for its end.
- If YouTube fails, our page stops offering the recording at once and the worker goes on.
- Before the lesson there is nothing to hide (409): cancelling deletes the broadcast.
— Rejected: a separate "hidden" flag next to the choice. Two values that can contradict each other
would need a rule and a text for each combination.

### D-275
DECISION (2026-12-27, step 22, 1.5) — Who sees and does what. The video's privacy, the choice and
"Hide" are for the lesson's own teacher (`/live/{id}/video…`) and administrators (there and
`/admin/live/{id}/video…`); others get 403, signed out 401. A lesson's `videoAfterLesson` is `null`
for everybody else; learners get only `recordingExpected`. The setting can be read by teachers
(`GET /live/settings`) and changed by administrators. The provider's own words (`detail`) are for
administrators: they can name the Google project. No key is in an audit entry, an error or a log.
The privacy shown is read from YouTube at each request and never from our database, and says so when
YouTube does not answer.

### D-276
DECISION (2026-12-27, step 22, 1.5) — The fake provider plays along: its videos have a privacy, it
refuses the key of one that is not `unlisted`, forgets a session that was cancelled, and hides the
recording of a private one. It lives in one process, and core-api and the worker each have their
own; so for a fake video the answer takes the privacy of the last change from the database. Every
such answer has `simulated: true`, which the apps show: nothing was changed at YouTube.

### D-280
DECISION (2026-12-27, step 22, worker E; the owner agreed to pinned tags and to Watchtower's removal) —
Production runs a pair of tags, `KUBESEC_BACKEND_TAG` and `KUBESEC_FRONTEND_TAG`, each a full commit SHA
or a `v*` tag. `main`, `latest`, a short SHA and an empty value are refused. The server changes only
when somebody runs `deploy.sh`; Watchtower is gone. This replaces the part of D-221 about following
`main`.
- Two variables, because a commit SHA names images of one repository only.
- All checks run on the server in `.next/`, beside the running files, before anything changes: the
  tags, the settings, the CPU limits, HAProxy's configuration and that every image is there. Not every
  commit has images (CI's path filter, cancelled builds), so a missing one is an ordinary mistake.
- A tag that the server has is not pulled again, so a `v*` tag must not be moved.
- The first deploy on a server that follows `main` reads the running commits from the images' revision
  labels and records them as the pair to return to.
— Rejected: images by digest (eight values to keep in step instead of two); a second copy of the stack
for a switch without an outage (twice the memory on one server, for about 15 seconds).

### D-281
DECISION (2026-12-27, step 22, worker E) — `migrate` has a tag of its own, `KUBESEC_MIGRATE_TAG`: the
newest backend tag that has migrated the database. A deploy sets it, a rollback leaves it. sqlx refuses
a database with a migration that the image does not know ("was previously applied but is missing"; seen
with an image of step 21 on a database of step 22), and core-api, the worker and the lab services wait
for `migrate`, so a rollback that only set the old tag would have stopped them all.
- A deploy migrates by itself first, while the old containers serve; `.env` gets the new pair only when
  that worked. A failed migration therefore leaves the old version running and `.env` true.
— Rejected: `set_ignore_missing(true)` in `core-api migrate`. It would also hide a wrong image in
development and at every deploy.

### D-282
DECISION (2026-12-27, step 22, worker E) — No mail catcher in production. `KUBESEC_SMTP_URL` is required
and is the one place with the e-mail login: `scripts/smtp.sh realm` derives Keycloak's settings from it.
On a new server that happens before core-api starts, because core-api sends the first administrator's
invitation only once.

### D-283
DECISION (2026-12-27, step 22, worker E) — Every production container has a memory and a CPU ceiling with
a default in `compose.yaml` and an override in `.env`. Idle use is measured, the ceilings are estimates.
No CPU default is above 2, and a deploy compares them with the server first, because Docker refuses a
container whose limit is above the machine's number of CPUs.
- Keycloak's healthcheck now reads the status of `/health/ready`. It looked for the text "UP", which is
  also in the 503 answer while Keycloak still starts, so compose went on too early (seen: `kcadm.sh` got
  503 from a "healthy" Keycloak). The same line is corrected in the local stack and in this
  repository's `compose.yaml`.

### D-284
DECISION (2026-12-27, step 22, worker E) — `scripts/smoke.sh` makes an account of its own through the real
forms and gets a token by the code flow with PKCE, with curl only. Labs need a confirmed address and the
admin host is secret, so with `--server` it asks the server: it confirms the account in Keycloak and
deletes it at the end. Without the server those checks are named as skipped, never passed silently.
— Rejected: a permanent test account (a password to keep, on a public site); direct access grants on a
client for the test (a way to guess passwords past the sign-in form).

### D-285
DECISION (2026-12-27, step 22, worker F) — Production is backed up with restic 0.20.0, from its own image by
digest, run by `scripts/backup.sh` in kubesec-deploy. It encrypts on the server, takes S3 and SFTP targets,
sends only what changed, and has retention and an integrity check built in. A night is one snapshot
of both dumps, the bucket, the realm export and a manifest, so its parts cannot be mixed up.
- The dumps are uncompressed: restic compresses, and finds yesterday's data only in plain files. The
  second backup of a 363 MiB test set added 1 MiB.
- The row counts of every table are read in the snapshot that `pg_dump` uses, so a restore is compared
  exactly.
- Order: `kubesec`, `keycloak`, the bucket. Rows name accounts and objects, so what is made in between is
  extra, not missing. One moment for all would need a stop of the platform.
- The settings are in `.env`, not in a file of their own: the owner has to keep that file off the server
  anyway, and with it alone a new server can be restored. `sync-env.sh` generates the password.
- Kept: 7 days, 5 weeks, 3 months. A deleted account is therefore gone from the backups after three months.
- No target: exit code 2, a line in every deploy, and an alert.
- A deploy that brings another backend version makes a backup before `migrate` and stops if it fails;
  a rollback makes none.
— Rejected: streaming each dump into restic (nothing plain on disk, but four snapshots a night, and a dump
that breaks off is stored as if it were whole); copying MinIO's volume (only the same MinIO reads it);
`pg_basebackup` with WAL archiving (no loss between two nights, but much more to run and to restore; to be
looked at again when a lost day costs more than that); borg (needs its own program on the target, no S3).

### D-286
DECISION (2026-12-27, step 22, worker F) — The Keycloak realm is exported by `kc.sh export` in a second
container next to the running server. Measured with 26.8.4 and 5,005 users: no row of the database
changed, the running Keycloak answered as before, about 760 MiB for one to two minutes. The files hold password
hashes, one-time-code secrets, client secrets, the realm's private keys and the SMTP password in clear
text, so they exist only inside the encrypted snapshot. A restore uses the database dump; the export is for
reading and for a move to another Keycloak. If it fails, the snapshot is saved without it and the run ends
with exit code 3.
— Rejected: the Admin API's partial export (no users).

### D-287
DECISION (2026-12-27, step 22, worker F) — A restore loads into new databases beside the old ones, compares
the row counts and the files' checksums, and only then stops the platform and exchanges the databases by name in
one transaction. A bad backup, a wrong password or a missing image therefore changes nothing, and the
platform is off for the exchange and the start only. Over existing data it asks for `--overwrite <domain>`. It
refuses when the keys of `.env` are not those the data was made with (the snapshot has 8 hex digits of a
hash of each).
- `restore.sh drill` does the same in a compose project of its own and deletes it. It does not start the
  services: a second worker with the real settings would send real e-mails.
- Redis is emptied: its caches belong to the replaced data, and the worker builds the leaderboards again.

### D-288
DECISION (2026-12-27, step 22, worker F) — Monitoring is one Python script on a systemd timer, every 5
minutes, with the standard library only. It checks containers, the way in through HAProxy, 5xx answers,
disk, memory, load, the certificate and the backup, and remembers what it has told: one message when
something breaks, one when it is over. Alerts go to a webhook (Telegram's format or plain JSON) and to an
e-mail address. An alert that was not delivered is sent by the next run, and the heartbeat to an outside service
is left out meanwhile.
- The 5xx rate comes from HAProxy's counters, which cost the same at any traffic; reading the log does not.
- The server cannot report its own death: an outside check of the public names and the heartbeat do that.
- The random labels are in no message, and the outside check must not use them.
— Rejected: Prometheus, Alertmanager and Grafana. Nothing that was asked for needs them, and they would take
memory from a single server and have to be kept up to date. What is missing without them is history: graphs
over weeks.
### D-289
DECISION (2026-12-27, step 22, part 3) — Signing up during the closed beta. The web app's form calls
the public `POST /api/v1/sign-up` with a code, a name, an e-mail address and a language. core-api
checks the code and creates the Keycloak account as for an invited user: no password, no role. The
e-mailed link confirms the address and sets the password.
- **The answer does not tell whether an address has an account.** With a usable code it is 202 in
  both cases; for a taken address nothing is sent and the code keeps its use. (Answering "bad code"
  there would tell the holder of a good code exactly that.) The e-mail is sent after the answer, so
  that the time it takes says nothing. The name is checked against the characters Keycloak refuses
  before Keycloak is asked: it looks at the address first (measured on 26.8.4: a taken address with
  a bad name is 409, a free one 400).
- **One answer for every unusable code**: unknown, used up, expired, revoked: 422
  `invite-code-invalid`.
- **Nothing is lost half-way.** The work runs in a task of its own, so a closed page does not cut it
  off. When Keycloak refuses or is down, the use is given back. An account that a crash left without
  a profile and without any way to sign in (a password, a linked GitHub account) is taken up by the
  next try with that address.
- **An e-mail that never arrived:** "Forgot password" on the sign-in page sends a link to an account
  without a password too. The page after the form always says so, and there is no "send again".
— Rejected: Keycloak's registration form with a code field (a Java extension in Keycloak, and codes
in a second place); telling a person that the address is taken.

### D-290
DECISION (2026-12-27, step 22, part 3) — The second lock. `KUBESEC_BETA_INVITE_ONLY` and the realm's
`registrationAllowed` are two switches, and someone can open one in the Keycloak console. So while
the beta is on, the account gate gives no profile to an account that nobody invited: 403
`invite-only`.
- Invited accounts have a profile from the start (a code, an administrator, the bootstrap). An
  account without one gets it when its token has a staff role, which only an administrator can give,
  or when Keycloak created it before the beta began.
- "Began" is when core-api first started with the switch on (`accounts.invite_only`); a start with
  the switch off forgets it. Someone who registered before that and never opened the app is let in.
- When Keycloak does not say when the account was made, the answer is 503, not a profile.
- The order in kubesec-deploy's `scripts/beta.sh` follows from this: on closes the realm first, then
  restarts core-api; off restarts core-api first, then opens the realm. Nobody who could register is
  refused.
— Rejected: a list of the accounts that exist (Keycloak's own date says the same and cannot be out
of date); core-api changing or watching the realm setting (it would need `manage-realm` or
`view-realm`).

### D-291
DECISION (2026-12-27, step 22, part 3) — Invite codes. 16 characters without look-alikes (79 random
bits), shown as `XXXX-XXXX-XXXX-XXXX` once; case, spaces and hyphens do not matter. Stored as plain
SHA-256: that many random bits cannot be guessed from the hash, so no key is needed.
- An administrator sets the uses (1–1000), the days (1–365) and a note, sees who came in, and
  revokes. Revoking stops new sign-ups only; the accounts stay.
- A use is taken in one conditional `UPDATE` before the account is created, so the last use goes to
  one of many who try at once. It is given back when no account comes of it. A use that a crash left
  `pending` is given back by the next sign-up with the code after ten minutes.
- Codes can be made while the beta is off, to have them ready.
- `core-api invite-code <uses> <days> <note>` makes one from the server's shell and prints it, with
  the nil UUID as its maker. For kubesec-deploy's `scripts/smoke.sh --beta`: the test signs up as a
  visitor does, and the second lock (D-290) needs no exception for it.
— Rejected: codes bound to an address (an administrator's invitation does that already); editing a
code (revoke and make another).

### D-292
DECISION (2026-12-27, step 22, part 3) — Limits of sign-up, in 15 minutes: 300 per visitor's
address, 1000 in all. core-api sees the web app's address, not the visitor's, and its own route is
public, so a header alone proves nothing. The web app vouches for the address with
`KUBESEC_WEB_SECRET`; it takes the last `X-Forwarded-For` entry, the one our proxy wrote. Requests
without the secret, whatever address they name, share one count of 60: a forged header gains nothing.
- 300, because a class signs up behind one address. Guessing is hopeless at any of these rates (79
  bits); the limits protect Keycloak, the database and the mail server.
- Bad codes count like good ones. Fields that are wrong in form are not counted: nothing is looked
  up for them.
- The secret is optional. Without it everything works, with the limit of 60 for all.
- The check of the proof is `platform::visitor`, the windows are `platform::limits`: other forms
  for signed-out visitors use the same two.
— Rejected: trusting `X-Forwarded-For` in core-api (whether its last entry is the visitor or the web
app depends on the path the request took); an account lockout per code (one person could close a
class's code).

### D-293
DECISION (2026-12-27, step 22, part 3) — The switch and the trail. `KUBESEC_BETA_INVITE_ONLY` is
read at the start by core-api and the web app; off is the default and changes nothing: the route
answers 404 and the gate is as before. A value other than `true` or `false` stops core-api's start.
The settings page of the admin app shows it. It is not a setting in the database, because core-api
cannot change the realm (D-290), and a button that changes one half would lie.
- Audited: `invite.create`, `invite.revoke` (by the administrator); `user.sign_up` (nil UUID, with
  the code's id; `failed` when the use was given back) and `user.invite` for its e-mail.
- No code and no address is in the log or the audit log. Errors of the Keycloak client lost their
  URL for this: the search for an address had it in the query.
### D-294
DECISION (2026-12-27, step 22, part 3) — Feedback is a module of its own (`crates/feedback`) with a
schema of its own, because rights are given per schema: in `community` or `admin` the worker could
read what people wrote. kubesec-deploy's `postgres/roles.sh` gives `feedback` to `kubesec_api` alone;
it has to be deployed before (or with) this core-api.
- `POST /api/v1/feedback` is open to everybody. Signed in, the message keeps the account's id; the
  name and e-mail are read from `accounts` when an administrator looks. Signed out, nothing about
  the visitor is stored, no address either.
- The screenshot comes in the same JSON request, in base64, so a message is one request and either
  arrives whole or not at all. The route alone takes a body of about 2.7 MiB.
- Reading, done, open again and delete are `/api/v1/admin/feedback…`, administrators only. The audit
  log names the message by its id and never quotes it; neither does the log.
— Rejected: multipart (a dependency for one route); an upload route of its own for visitors (images
that belong to no message, to be cleaned up).

### D-295
DECISION (2026-12-27, step 22, part 3) — The page's address is kept as a path of our own site. The
server drops the query string and the fragment itself, whatever the client sent, refuses an address
of another origin (422), and writes `…` for what follows `/join/` and `/verify/`: a class's and a
certificate's code are in the path. A database CHECK refuses `?` and `#`. What a person writes in the
text cannot be cleaned; the dialog asks for no passwords and codes.

### D-296
DECISION (2026-12-27, step 22, part 3) — Limits: 10 an hour and 30 a day per account; signed out, 10 an
hour per visitor's address and 60 an hour, 200 a day for all of them together. core-api sees the web
app's address, so the web app vouches for the visitor's with `KUBESEC_WEB_SECRET`, as for sign-ups
with a code (D-292: one mechanism, `platform::visitor`). Without the secret a named address counts
for nothing: all such requests share 20 an hour, so a forged header gains nothing.
- An address that is over its limit does not use up the common count.
- The common count can be filled by somebody with many addresses. Then only signed-out visitors wait;
  accounts have their own.

### D-297
DECISION (2026-12-27, step 22, part 3) — Screenshots are personal data. They lie in the existing private
bucket under `feedback/<id>`, checked like every other image (D-228), and only the administrators'
route answers with them. No signed link is made.
- Sending: the row first, then the object, then the row is marked. If the storage fails, the sender
  gets 503 and the row is taken back; if even that is unsure, the row stays with
  `screenshot.available: false`, so that no object exists that nothing points to.
- Deleting: the object first, then the row. If the storage fails, the answer is 503
  `screenshot-not-deleted` and the message stays: the image is not lost silently, and the delete can
  be repeated.
— Rejected: a queue for deletions (nobody would see one that hangs); a second bucket (the first one is
private already, and one more setting could be wrong).

### D-298
DECISION (2026-12-28, the owner's request) — HSTS starts at `max-age=86400`, without
`includeSubDomains` and `preload`, and is a setting: `KUBESEC_HSTS` in the server's `.env`, sent by
HAProxy as before (D-279). kubesec-deploy `docs/deploy-production.md`, "HTTPS only", has the steps up to
a year with `includeSubDomains`. `scripts/haproxy.sh check`, which every deploy runs, refuses a
misspelled value, because browsers ignore one silently. — A mistake of the first weeks is then
forgotten after a day. — A constant in `haproxy.cfg` (each step would be a deploy). A change needs a new
container, not a reload: HAProxy reads its environment only at the start.

### D-299
DECISION (2026-12-28, the owner's request; replaces D-278) — Wrong passwords make an address wait, not
the account. A Keycloak extension (kubesec-frontend `apps/auth-theme/sign-in-delays`, frontend D-19.100)
takes the place of the server's own brute-force protection:

| Counted | By | Free | Then |
|---|---|---|---|
| Wrong password | account and address (IPv6 /64) | 5 | 30 s, doubling up to 5 min; forgotten after 1 h without a try |
| The same, after 50 wrong passwords for the account in 1 h from any addresses | account and address | 2 | 1 min, doubling up to 5 min |
| Wrong one-time code or recovery code | account | 5 | 30 s, doubling up to 15 min; forgotten after 12 h |

- An address without wrong tries is never refused, so a stranger elsewhere cannot keep an owner out.
- The count of codes stays on the account: only who has the password reaches that step, so a
  stranger cannot cause the wait, and a six-digit code needs the stricter count. Staff still need it.
- A refused try is not counted. Completing a sign-in, or resetting the password by e-mail, ends the
  wait of that address.
- What it gives up: before, one account took about 100 guesses a day in total; now each address
  gets about 290. HAProxy's 120 sign-in posts in 5 minutes per address (D-277) stay on top.
- What remains: somebody behind the **same** public address (a classroom, a dormitory) can make the owner
  wait there, up to 5 minutes at a time. Another network or a password reset helps.
- The counts are in Keycloak's memory: a restart clears them, and a second Keycloak would count alone.
- The administration console's "attack detection" shows nothing any more; the log has a warning when an
  account reaches 50.
- Without the JAR, Keycloak's own lock is back with the realm's `failureFactor` of 10: it fails closed.
— Rejected: only a shorter `maxFailureWaitSeconds` (still a lock by strangers); the count in HAProxy
(it would read bodies with passwords); a cookie that recognises the owner's browser (it would close the
gap behind a shared address; more code and a signed cookie, so only if it turns out to be needed).

### D-300
DECISION (2026-12-28, the owner's request) — A password has at least 12 characters and is not the
account's username or e-mail (`passwordPolicy` of the realm file). No kind of character is asked for.
- Keycloak checks the rule when a password is set: sign-up, a reset, an invitation, a change in the
  settings. Passwords from before keep working until then; nobody is signed out or asked to change.
- Only an exact match with the e-mail is refused, not a password that contains it.
- A realm that exists does not read the file again. kubesec-deploy `scripts/password-policy.sh` gives it
  the rule, and every deploy runs that. It writes only into a realm without any rule, so one that
  the owner sets in the console stays.
- The pages show the rule in uz, ru and en with the realm's own number (frontend D-19.102).
— Common passwords: D-301.

### D-301
DECISION (2026-12-28, the owner's request) — A password that is on public lists of leaked passwords is
refused (`passwordBlacklist(common-passwords.txt)` in the realm's rule). The list, its sources and licences:
`infra/keycloak/README.md`.
- A list of the 100,000 most used passwords alone has only 1,197 of 12 characters or more. The million most
  used of an older list add the rest: 46,825 in the file, and nothing shorter, which could never matter.
- Capitals do not help ("PasswordPassword" is refused); a changed or added character does.
- Keycloak keeps the list as a filter that by its documentation also refuses about 1 in 10,000 passwords
  that are not on it. The person chooses another one.
- The realm names the file, so Keycloak needs it at the import and whenever a password is set. Every
  compose file mounts it beside the realm.
- kubesec-deploy `scripts/password-policy.sh` also replaces the rule of D-300 as it was without the list.
— Rejected: asking Have I Been Pwned at each sign-up (a request to an outside service, and sign-up would
depend on it).
