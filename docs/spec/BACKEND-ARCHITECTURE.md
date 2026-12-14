# KubeSec.uz — Backend Architecture (v2)

Status: approved direction for Phase 1 (MVP) with a path to Phase 2–3.
Frontend counterpart: `Kubesec-uz/kubesec-frontend` (Next.js monorepo: `apps/web`, `apps/admin`,
`packages/{ui,tokens,api-client}`; mock data in `apps/*/lib/mock/`). Frontend phases 1–5 are done.

**What changed in v2:** classroom and live-lesson modules (4.6, 4.7), lab hosting plan (4.8), hosting and
data location (4.9), Keycloak roles aligned with the frontend (`kubesec-admin`, `teacher`), GitHub Actions as
the primary CI, shared Keycloak realm with the frontend compose, a frontend contract section (8.1).

---

## 1. Principles

1. **Start as a modular monolith, split only where it pays off.** One `core-api` with strict module
   boundaries; separate services only for things with a different security, scaling or runtime profile
   (labs, media, identity).
2. **Untrusted code never runs in the platform cluster.** Student labs run in separate lab clusters.
3. **Each module owns its data.** Separate PostgreSQL schema per module; no cross-schema joins or writes.
   Modules talk through in-process interfaces now and through events later.
4. **Events, not chains of calls.** Side effects (points, certificates, notifications) react to domain
   events delivered through a transactional outbox.
5. **API-first.** OpenAPI 3.1 is the contract; the frontend `api-client` is generated from it.
6. **Runs air-gapped.** No hard dependency on public SaaS; every component can run on-prem.

---

## 2. Phase plan

| Phase | Services | Messaging |
|---|---|---|
| **1 — MVP** | `core-api` (modular monolith), `worker`, `lab-orchestrator` (+ `terminal-gateway`, `lab-checker`), `media-service`, Keycloak | PostgreSQL outbox → `worker` |
| **1b — Classroom & live** | `classroom` and `live` modules inside `core-api`; video via an external provider (Cloudflare Stream) or self-hosted MediaMTX | same outbox |
| **2 — Scale** | Split `progress`, `assessment` out of `core-api` when load or team size requires it | Kafka (KRaft); outbox relay publishes to Kafka |
| **3 — Growth** | `ctf-service`, `billing-service`, `search` (OpenSearch), AI tutor | Kafka |

Split triggers (any one): a module needs independent scaling, a separate team owns it, or its
release cadence blocks others. Not before.

**Business priority:** the first paid release is catalog + learning + labs + billing. Classroom and live
lessons come after it (Phase 1b), even though the UI for them is designed.

---

## 3. System overview

```
 Browser (web, admin)   Telegram bot
         │                   │
   ┌─────▼───────────────────▼─────┐
   │ Ingress (TLS) + API gateway    │  JWT validation (Keycloak JWKS), rate limits, CORS
   └─────┬──────────┬─────────┬─────┘
         │          │         │
   ┌─────▼────┐ ┌───▼─────┐ ┌─▼──────────────┐
   │ core-api │ │ media-  │ │ lab-orchestrator│──► Lab clusters (vcluster / VM)
   │ (modules)│ │ service │ │ terminal-gateway│◄─► WebSocket terminals
   └─────┬────┘ └───┬─────┘ └─┬──────────────┘
         │ outbox   │         │ results
   ┌─────▼──────────▼─────────▼─────┐
   │ worker (Phase 1) / Kafka (Ph 2) │──► notifications, certificates, points
   └─────┬───────────────────────────┘
   PostgreSQL (Patroni) · Redis (Sentinel) · MinIO · Vault
```

Two Kubernetes environments:
- **Platform cluster** (RKE2): all services above, trusted code only.
- **Lab clusters**: per-student environments; no network path back to the platform cluster.

---

## 4. Services

### 4.1 `core-api` — modular monolith
Language: **Rust** (whole backend, including the lab operator, in one language; memory safety; small static images for air-gapped delivery).
Runtime/HTTP: `tokio` + `axum` + `tower` middleware; DB: `sqlx` (compile-time checked queries) with `sqlx` migrations;
OpenAPI: `utoipa` (spec generated from handler types); validation: `validator`; errors: `thiserror`/`anyhow`;
config: env + Vault Agent files; logging/tracing: `tracing` + `opentelemetry`.

| Module | Owns | Key endpoints (prefix `/api/v1`) |
|---|---|---|
| `catalog` | courses, modules, lessons, learning paths, docs pages, articles | `GET /courses`, `GET /courses/{slug}`, `GET /docs/{path}`, `GET /articles` |
| `learning` | enrollments, lesson progress, bookmarks | `POST /enrollments`, `PUT /lessons/{id}/progress`, `GET /me/learning` |
| `assessment` | quizzes, exams, attempts, answers, grading | `POST /exams/{id}/attempts`, `PUT /attempts/{id}/answers/{q}`, `POST /attempts/{id}/submit` |
| `gamification` | KUBE points ledger, achievements, leaderboard | `GET /leaderboard?period=week|month|all`, `GET /me/achievements` |
| `certificates` | issued certificates, public verification | `GET /me/certificates`, `GET /certificates/verify/{code}` (public) |
| `billing` | plans, subscriptions, orders, payment transactions | `POST /checkout`, `POST /webhooks/payme`, `POST /webhooks/click/{prepare|complete}` |
| `community` | comments, forum threads, events | `GET/POST /threads`, `POST /comments` |
| `notifications` | in-app notifications, user channel settings | `GET /me/notifications`, `POST /me/notifications/read` |
| `accounts` | profile data, settings (identity itself is in Keycloak) | `GET/PATCH /me`, `GET/PATCH /me/settings` |
| `classroom` | classes, members, invite codes, assignments, submissions, announcements | `GET /me/classes`, `POST /classes/join`, `GET /classes/{id}`, `GET /classes/{id}/feed`, `POST /classes/{id}/assignments` (teacher), `GET /classes/{id}/gradebook` (teacher) |
| `live` | live lessons (schedule, state), chat, questions, recordings, provider config | `GET /live?from=&to=`, `GET /live/{id}`, `GET /live/{id}/playback` (signed URL), `POST /live/{id}/questions`, `GET /live/{id}/studio` (teacher: ingest URL + key), `POST /webhooks/video/{provider}` |
| `admin` | admin read models and actions over the modules above | `/api/v1/admin/...` (role-gated) |

Module rules: each module is its own crate in a Cargo workspace (`crates/<module>`) with `domain`, `app`
(use cases, traits) and `adapters` (http, db) modules. A module may depend only on other modules' `app`
traits, never on their `adapters` or tables — the crate dependency graph enforces this at compile time.

### 4.2 `worker`
Consumes the outbox (Phase 1) and runs background jobs: point awards, achievement checks, certificate
PDF generation, email/Telegram sending, leaderboard rebuilds, cleanup. Same Cargo workspace as `core-api`,
separate binary and Deployment. Certificate PDFs: rendered with `typst` (template in the repo).

### 4.3 `lab-orchestrator` (+ `terminal-gateway`, `lab-checker`)
Kubernetes operator written in Rust with `kube-rs` (`kube`, `kube-runtime` controller, CRDs derived with
`#[derive(CustomResource)]`). CRDs: `LabTemplate`, `LabSession`
(full design in the lab design notes). Responsibilities:
- `POST /api/v1/labs/{template}/sessions` → checks entitlement with `core-api`, creates a `LabSession`.
- Reconcile: provision environment (namespace / vcluster / VM), quotas, NetworkPolicy, setup manifests,
  toolbox pod; warm pool for fast start; TTL expiry and cleanup.
- `terminal-gateway`: WebSocket ↔ toolbox pod exec; accepts only a short-lived token bound to one session;
  writes an audit log of commands.
- `lab-checker`: runs `checks` from the template against the lab cluster state; emits `lab.passed` /
  `lab.failed` with per-check results.
- Lab pods: gVisor or Kata runtime class; egress denied except the internal registry.

### 4.4 `media-service`
- Upload: admin requests a presigned MinIO URL → browser uploads directly.
- Transcode: job (ffmpeg) produces HLS renditions (e.g. 360p/720p/1080p) and a thumbnail.
- Playback: short-lived signed URLs; only enrolled users get them (checked against `core-api`).

### 4.5 Identity — Keycloak
- One realm `kubesec`; clients `web` (public, PKCE), `admin` (confidential), service accounts for services.
- **One realm export for everything:** the frontend repo already has `infra/keycloak/realm-kubesec.json`
  for its compose. The backend uses the same file (copy it, then keep one source of truth — later in
  `kubesec-gitops`). Do not create a second, diverging realm.
- Login: email+password, GitHub, Telegram (via a custom identity provider or Telegram Login widget bridge).
  The password is only ever typed on Keycloak's own page — the frontend has no password fields.
- 2FA (TOTP) optional for users, **required** for all admin roles.
- Realm roles (read from the access token claim `realm_access.roles`; verify with a decoded token):
  `student`, `teacher`, `content-editor`, `lab-operator`, `support`, `kubesec-admin`.
  `kubesec-admin` is the role the admin frontend already checks (`AUTH_ADMIN_ROLE`).
- Class-level permissions (who teaches which class) live in `classroom`, not in Keycloak.
- Plan entitlements (free/pro/team) live in `billing`, not in Keycloak roles; services check them via `core-api`.

### 4.6 `classroom` module
- A class has one or more teachers (`teacher` role required to create classes) and students who join with
  an invite code or link. Codes are random, case-insensitive, revocable.
- Assignments reference existing content only: a course module, a lab template, an exam or a CTF set,
  each with a deadline and `allow_late`. Lab assignments are graded automatically from `lab.passed`.
- Feed: teacher announcements + system posts generated from events (`assignment.created`,
  `live.scheduled`).
- Gradebook: read model per class (student × assignment → status, score, late flag), CSV export.
- Privacy: a student sees only their own grades; teachers see only their own classes.

### 4.7 `live` module and video provider
Lecture format: **only the teacher broadcasts**; students watch, chat and ask questions. Expected scale:
up to 5 000 students, 12–24 lectures a month per programme, ~1 000 concurrent viewers per lecture.

```
Teacher (OBS) ──RTMPS/SRT──► Video provider ──HLS──► web player (hls.js, already built)
                                  │ webhooks (connected / disconnected / recording ready)
                                  ▼
                        core-api `live` module ──outbox──► notifications, classroom feed
Chat + Q&A: core-api WebSocket (our own, so user data stays with us)
```

- **Provider-agnostic by design.** A `VideoProvider` trait with: `create_live_input`, `rotate_stream_key`,
  `playback_url(signed, ttl)`, `parse_webhook`, `list_recordings`, `delete_recording`.
  Implementations: `CloudflareStream` (start) and `MediaMtx` (self-hosted, Phase 2 / development).
  Switching provider is a config change, not a code change.
- Cloudflare Stream: live inputs via its API, webhooks for live-input state and recordings, signed
  playback URLs for members only. **Verify every endpoint, field and webhook payload against the current
  Cloudflare Stream documentation** before implementing; list anything you could not confirm.
- Stream keys are secrets: stored encrypted (Vault Transit), shown only to the lecture's teacher, rotatable.
- Recordings: after a lecture the worker copies the recording into `media-service` (our HLS), then
  deletes it from the provider — replays are served from our storage to avoid per-minute delivery cost.
- Q&A: questions are moderated (teacher approves), upvotes are one per user, rate-limited.
- Cost guard: the module records delivered minutes from provider analytics/webhooks; admin sets a monthly
  budget and gets an alert (design: Admin → Jonli darslar).

### 4.8 Lab hosting (where labs run)
- Labs never run in the platform cluster. They run on **separate lab hosts** with hardware virtualization
  (KVM): bare-metal, not ordinary VPS (Kata and KubeVirt need KVM; gVisor does not, but KVM keeps both open).
- Start: one bare-metal host (Ryzen 9 9950X, 16 cores; RAM upgraded to 2×32 GB DDR5 before launch —
  2 modules only, 4 modules lowers memory speed). In colocation in Tashkent, or on-prem while developing.
- Inside: RKE2 host cluster → one vcluster per student session → toolbox pod; pods use gVisor
  (RuntimeClass). Node-level CKS labs (KubeVirt VMs with kubeadm) come later.
- Link to the platform: WireGuard tunnel; only `lab-orchestrator` and `terminal-gateway` cross it. Lab hosts
  cannot open connections to the platform. Egress from labs is denied except the internal registry.
- Capacity is measured, not guessed: measure one session (vcluster + toolbox + lab workload) with
  `kubectl top`, then `RAM needed = concurrent sessions × session RAM + 20–30 % headroom`. TTLs and quotas keep
  abandoned sessions from holding resources.
- Consumer motherboard (no IPMI): plan remote hands in the data centre or an IP-KVM device.

### 4.9 Hosting and data location
- Platform cluster (core-api, PostgreSQL, Keycloak, Redis, media) runs **in Uzbekistan** until a lawyer
  confirms otherwise. The personal-data localization rule (Art. 27-1, in force since 2021) was narrowed by
  Law No. 1125 (signed 26 March 2026) to specific data categories whose list was still pending Cabinet
  approval — treat this as an open legal question, not as settled.
- Lab hosts hold no personal data (session ids only); video providers receive video and signed tokens only.

---

## 5. Data (PostgreSQL, one database, one schema per module)

Key tables (non-exhaustive):

- `catalog`: `courses(id, slug, code, title, level, status, price_plan, …)`, `modules`, `lessons(id, module_id,
  kind[video|text|lab|quiz], position, media_id, lab_template, …)`, `paths`, `path_items`, `articles`, `docs_pages`
- `learning`: `enrollments(user_id, course_id, started_at, completed_at)`, `lesson_progress(user_id, lesson_id,
  status, seconds_watched, completed_at)`, `bookmarks`
- `assessment`: `exams`, `questions`, `options`, `attempts(id, user_id, exam_id, started_at, submitted_at, score)`,
  `attempt_answers`
- `gamification`: `points_ledger(id, user_id, amount, reason, source_event_id UNIQUE)`, `achievements`,
  `user_achievements` — leaderboard served from Redis sorted sets, rebuilt from the ledger
- `certificates`: `certificates(id, user_id, course_id, code UNIQUE, issued_at, pdf_object_key)`
- `billing`: `plans`, `subscriptions(user_id, plan, status, current_period_end)`, `orders`,
  `payment_transactions(provider, provider_txn_id UNIQUE, order_id, amount_tiyin, state, …)`
- `labs` (owned by lab-orchestrator): `lab_sessions(id, user_id, template, state, started_at, expires_at)`,
  `lab_check_results`
- `classroom`: `classes(id, title, invite_code UNIQUE, archived_at)`, `class_members(class_id, user_id, role[teacher|student])`,
  `assignments(id, class_id, kind[module|lab|exam|ctf], ref_id, due_at, allow_late, auto_check)`,
  `submissions(assignment_id, user_id, status, score, submitted_at, late)`, `announcements`
- `live`: `lectures(id, class_id NULL, title, starts_at, duration_min, state[scheduled|live|ended|cancelled],
  provider, provider_input_id)`, `stream_keys(lecture_id, key_ciphertext, rotated_at)`, `questions(id, lecture_id,
  user_id, text, state[pending|approved|hidden|answered])`, `question_votes(question_id, user_id) PK`,
  `chat_messages`, `recordings(lecture_id, media_id, minutes)`, `usage_minutes(month, provider, delivered)`
- `outbox(id, aggregate, type, payload jsonb, created_at, published_at)` in every writing schema

Conventions: UUIDv7 primary keys, `created_at/updated_at` timestamptz, money as integer tiyin, soft delete
only where the UI needs restore. Redis: sessions cache, rate limits, leaderboard, idempotency keys.

---

## 6. Events

Transactional outbox: the use case writes its change and an `outbox` row in one transaction; `worker`
(Phase 1) or an outbox relay (Phase 2 → Kafka) delivers it at-least-once. Consumers are idempotent
(dedupe by event id).

| Event | Producer | Consumers |
|---|---|---|
| `user.registered` | accounts | notifications (welcome) |
| `lesson.completed` | learning | gamification, certificates |
| `lab.passed` / `lab.failed` | lab-checker | learning, gamification, classroom (auto-grade), notifications |
| `exam.submitted` / `exam.passed` | assessment | gamification, certificates, notifications |
| `certificate.issued` | certificates | notifications |
| `payment.succeeded` / `payment.refunded` | billing | billing (subscription), notifications |
| `subscription.changed` | billing | lab-orchestrator (limits), notifications |
| `assignment.created` / `assignment.graded` | classroom | notifications, classroom feed |
| `live.scheduled` / `live.started` / `live.ended` | live | notifications (reminders), classroom feed |
| `live.recording_ready` | live | worker (copy to media-service), classroom feed |

Envelope: `{ id, type, version, occurredAt, actor, data }`; schemas kept in the repo as JSON Schema.

---

## 7. Payments (Uzbekistan)

- **Payme — Merchant API** (JSON-RPC from Payme to our endpoint): implement `CheckPerformTransaction`,
  `CreateTransaction`, `PerformTransaction`, `CancelTransaction`, `CheckTransaction`, `GetStatement`
  (and `SetFiscalData` if fiscalization is used). Amounts in tiyin. Basic-auth with the merchant key.
- **Click — SHOP API**: two callbacks, `prepare` (action=0) and `complete` (action=1), each verified with the
  MD5 `sign_string` built from the documented fields and the secret key.
- Both: store every provider transaction with a unique provider id; state machine
  `created → performed | cancelled`; webhooks are idempotent; only `performed` grants access.
- Card data never touches our servers; checkout redirects to the provider.

---

## 8. API conventions

- REST, JSON, OpenAPI 3.1 per service; versioned under `/api/v1`.
- Errors: RFC 9457 `application/problem+json`. Validation errors list field paths.
- Pagination: cursor-based (`?cursor=…&limit=…`), `limit` ≤ 100.
- Idempotency: `Idempotency-Key` header on POSTs that create money or sessions.
- Auth: Bearer JWT from Keycloak; services validate via JWKS; admin API only on the admin hostname.
- Real-time: WebSocket for terminals and live chat/Q&A; Server-Sent Events for notifications and lab status.

### 8.1 Frontend contract
- The frontend already renders every screen from typed mock data in `apps/web/lib/mock/` and
  `apps/admin/lib/mock/`. **Those types are the first draft of the API.** Before writing handlers, read them
  and produce a mapping table: mock type → endpoint → response schema. Differences must be decided
  explicitly (change the mock or the API), never silently.
- `packages/api-client` is generated from `api/openapi.json`. When the spec changes, CI in the frontend repo
  regenerates the client and type-checks; a breaking change needs a version bump.
- Placeholders (`[N]`, `[SANA]`, `[ISM]`…) in the design mean "real data goes here". Seed data uses neutral
  placeholders too — never realistic fake people, prices or statistics.

---

## 9. Security

- Secrets: Vault (Kubernetes auth); PostgreSQL dynamic credentials; Transit for signing certificate codes.
- Policy: Kyverno (images only from Harbor, signed; no privileged pods; required labels/limits).
- Network: default-deny NetworkPolicies; lab clusters isolated; admin hostname behind VPN or IP allow-list.
- Supply chain: Trivy in CI and Harbor; image signing (cosign); SBOM per image.
- App: rate limits at the gateway, audit log of every admin action, PII minimization, backups encrypted.

---

## 10. Observability

OpenTelemetry SDK in every service → Prometheus (metrics), Loki (logs), Tempo (traces), Grafana dashboards.
SLOs to start with: API availability 99.5%, p95 latency < 300 ms for read endpoints, lab start p95 < 60 s
(warm pool target < 15 s). Alerts on outbox lag, lab provisioning failures, payment webhook errors.

---

## 11. Delivery

- Repos (GitHub org `Kubesec-uz`, private): `kubesec-backend` (Cargo workspace: `bins/core-api`, `bins/worker`,
  `crates/<module>`, `crates/platform`), `kubesec-lab-operator`, `kubesec-media`, `kubesec-gitops`.
- CI: **GitHub Actions is the source of truth** (same rules as the frontend repo: every action pinned to a
  full commit SHA, least-privilege `permissions`, no secrets except `GITHUB_TOKEN`, Dependabot without
  semver-major updates). Pipeline: `cargo fmt --check` + `clippy -D warnings` → unit tests → integration tests
  (testcontainers: Postgres, Redis, MinIO) → `cargo deny` / `cargo audit` → build → Trivy → push to GHCR.
  A `.gitlab-ci.yml` with the same stages is kept for later self-hosting (Harbor + cosign).
- Commits: author `Axmedov Jaloliddin`, small and logical, **no AI attribution lines** (no Co-Authored-By).
- CD: ArgoCD app-of-apps; environments `dev`, `staging`, `prod`; DB migrations as a pre-sync Job.
- Local dev: `compose.yaml` (Postgres, Redis, MinIO, Keycloak with the shared realm, Mailpit, MediaMTX for
  live-lesson development) + `kind` for the lab operator. Images pinned to version tags, ports on 127.0.0.1.
- Build speed: `cargo-chef` for Docker layer caching, `sccache` in CI, `mold` linker locally.

---

## 12. Open decisions

1. Telegram login: custom Keycloak identity provider vs. a small bridge service.
2. Lab environment default: vcluster for most labs; VM-based clusters only for node-level CKS labs — confirm budget for VM hosts.
3. Video volume and storage size for MinIO; CDN in front of HLS or not.
4. Fiscalization requirements for Payme/Click receipts.
5. Personal-data location after Law No. 1125 — needs a lawyer's answer (see 4.9).
6. Live video at scale: stay on Cloudflare Stream (usage-priced) or move to self-hosted MediaMTX + HLS in
   Tashkent — depends on quotes for 1–2 Gbit/s Tas-IX/internet bandwidth (not yet requested).
7. Keycloak login theme matching the frontend Auth design (Keycloakify or a hand-written theme).
