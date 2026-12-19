# Step 12 contract: classrooms and live lessons

The contract is the code committed as "step 12 contract" (decisions D-70 to D-79). This page says
where it is, who owns what, and the rules that the code alone does not show.

## Where the contract is

| Part | Where |
| --- | --- |
| REST routes and bodies | `api/openapi.json`, generated from the stubs (`crates/classroom/src/adapters/http.rs`, `crates/live/src/adapters/{http,chat,providers}.rs`, `crates/admin/src/adapters/{live,live_youtube}.rs`). Every stub answers 501 until built. |
| WebSocket messages | `crates/live/src/chat.rs` (`ChatClientMessage`, `ChatServerMessage`, close codes in the module comment); also in `api/openapi.json`. |
| Cross-module read access | `crates/classroom/src/app.rs`: `ClassroomQueries` (implemented by `PgClassroom`, used by live and notifications). |
| Provider interface | `crates/live/src/provider.rs`: `LiveProvider` (new: `update`, `ingest`, `rotate_ingest`; `SessionRequest` has `description`, `access`, `record`). |
| Secret sealing | `crates/platform/src/sealer.rs`: `SecretSealer`, `Sealed`. |
| Tables | the migrations below. |
| Frontend types | kubesec-frontend `packages/api-client/src/generated/schema.ts` (from a copy of `api/openapi.json`). |

Changing any of these is a contract change: ask the lead. Check before every commit that
`git diff main -- api/openapi.json` is empty and `cargo test -p core-api --test it openapi::`
passes without `UPDATE_OPENAPI`.

## Owners

| Worker | Branch | Owns (may edit) |
| --- | --- | --- |
| W1 classroom | `wip/12-classroom` | `crates/classroom/**`; `crates/notifications/**` for the class kinds (texts, consumer, link column); `bins/worker/src/lib.rs` (deadline job, classroom outbox in `producer_schemas`); `bins/core-api/src/{app,ports}.rs` (ports that classroom needs: course/lesson titles and completions) |
| W2 live | `wip/12-live` | `crates/live/src/{app,domain,fake,lib}.rs`, `crates/live/src/adapters/{http,chat,db}.rs`, new files under `crates/live/src/adapters/` for the hub; `crates/live/tests/**` except provider fixtures; `crates/admin/src/adapters/live.rs` and `crates/admin/tests/it/live_lessons.rs`; `crates/notifications/**` for `live_starting` only; `bins/core-api/src/app.rs` (state: Redis, settings) |
| W3 providers | `wip/12-providers` | `crates/live/src/providers/**` (new), `crates/live/src/provider.rs` (only `LiveProviders::from_env` and helpers, not the trait), `crates/live/src/adapters/providers.rs`, `crates/admin/src/adapters/live_youtube.rs`, `crates/platform/src/sealer.rs` (implementations below the trait), `crates/live/tests/providers*.rs` and `crates/live/tests/fixtures/**`, `docs/providers-notes.md`, `.env.example`; `bins/worker/src/lib.rs` (recording poll job) |
| W4 frontend | `wip/12-frontend` | kubesec-frontend only |

Files two workers touch (`bins/core-api/src/app.rs`, `bins/worker/src/lib.rs`,
`crates/notifications/src/domain.rs`, `Cargo.toml`, `Cargo.lock`): keep the change small and local;
the lead merges W1 → W2 → W3 → W4 and resolves them. Ask before adding a crate.

## Migrations

Files are pre-assigned; numbers never clash. The owner may still edit its files (nothing has been
deployed), keeping the table and column names that the contract uses.

| File | Owner |
| --- | --- |
| `crates/classroom/migrations/0001_init.sql` (written), `0002_*.sql` (spare) | W1 |
| `crates/notifications/migrations/0003_step12.sql` (written: kinds, `link`) | lead |
| `crates/notifications/migrations/0004_*.sql` (spare) | W1 |
| `crates/notifications/migrations/0005_*.sql` (spare) | W2 |
| `crates/live/migrations/0002_sessions.sql`, `0003_chat.sql` (written), `0005_*.sql` (spare) | W2 |
| `crates/live/migrations/0004_provider_secrets.sql` (written), `0006_*.sql` (spare) | W3 |

## Rules the code does not show

Access (live): `public` lets anyone watch, signed in or not (chat is read-only when signed out);
`signed_in` any signed-in user; `class` members of `classId` and administrators. Checked on
`GET /live/{id}/join`, the chat ticket, the chat history and the recording. Lists show `class`
lessons only to members. The teacher of a lesson and administrators moderate.

Class permissions: members read; teachers of the class (owner and co-teachers) manage; only the
owner (or an administrator) changes roles and archives; the owner cannot leave or be removed. The
admin realm role (`kubesec-admin`) may do everything in every class. A non-member gets 404, not
403. Audit rows (`classroom.member_audit`) for create, join, leave, remove and role change.

Join codes: 8 characters from `ABCDEFGHJKMNPQRSTUVWXYZ23456789` (no 0/O/1/I/L), stored upper case,
input upper-cased with spaces and dashes removed. Invite link: `<KUBESEC_PUBLIC_WEB_URL>/join/<code>`.
Wrong codes are rate-limited per user (Redis): 10 per 10 minutes, then 429.

Progress: an assignment is completed when learning has a verified completion of the lesson (for a
course: of every lesson of it). Status `done` / `late` / `pending` / `overdue` as documented on
`AssignmentStatus`. Class average = mean of the students' `progressPercent`.

Events (one per recipient, see D-77), each with `user_id` and what the text needs:
`class.assignment_created`, `class.announcement_posted`, `class.deadline_soon` (worker job, 24 h
before `due_at`, students who have not completed it, once per assignment), `live.reminder_due` (when
a lesson with reminders goes on air). Notification links: `/classes/<id>`, `/live/<id>`.

Chat: messages 1–500 characters, questions 1–300; per user at most 1 message per second and 10 per
30 s, 3 questions per minute (then `error` `rate_limited` with `retryAfterMs`). History: 50 on
`welcome`, older ones by `GET /live/{id}/chat`. Viewers = sockets connected to the lesson on all
instances (Redis), sent at most every 5 s. Socket Origin must be one of `KUBESEC_CORS_ALLOWED_ORIGINS`
or the public web URL. Pub/sub channel and key names start with the Redis prefix of the config.

Stream key: only the lesson's teacher, from 30 minutes before `startsAt` until the lesson ends,
`Cache-Control: no-store`, never logged. Studio answers `ingest` without the key.

Recording: lessons with `record` get `recording_ready` and `recordingUrl` when the provider has the
recording (BigBlueButton callback or the worker's poll; YouTube when the broadcast is complete).

## Configuration

`YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET` (both empty: YouTube disabled), `BBB_URL`, `BBB_SECRET`
(empty: BigBlueButton disabled), `KUBESEC_SEALER_KEY` (dev sealer key, base64 of 32 bytes; required
when a real provider is enabled), `KUBESEC_PUBLIC_API_URL` (base of the socket address in the chat
ticket), `KUBESEC_LIVE_FAKE=true` (the fake provider for both kinds, development and tests). A
disabled provider is missing from `GET /live/providers`; the UI hides it. Placeholders only in
`.env.example`; never a real value anywhere.

## Web routes (for links)

Web: `/classes`, `/classes/<id>`, `/join/<code>`, `/live`, `/live/<id>`, `/live/<id>/studio`.
Admin: `/live`, `/live/youtube/callback`.

## Checks per worker

Backend (from the worktree root, after `source <scratchpad>/env.sh` or with the same variables):
`cargo fmt --all -- --check`, `cargo clippy -p <crates> --all-targets -- -D warnings`,
`cargo test -p <crates>`, `cargo test -p core-api --test it openapi::`. The test Postgres and Redis
are shared (`KUBESEC_TEST_DATABASE_URL`, `KUBESEC_TEST_REDIS_URL`); every test gets its own database.

Report in at most 15 lines: done / not done, commits, tests run with counts, open questions.
