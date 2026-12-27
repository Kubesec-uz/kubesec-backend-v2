# Architecture

What runs, what each part owns and how the parts talk. Every statement names the file it was
read from; line numbers are left out because they move. The design history is in
[decisions.md](decisions.md) and the first plan in `spec/BACKEND-ARCHITECTURE.md`.

## The system

```mermaid
flowchart LR
    learner["Learner, teacher (browser)"]
    staff["Administrator (browser)"]

    subgraph frontend["kubesec-frontend"]
        web["web (Next.js)"]
        admin["admin (Next.js)"]
    end

    subgraph backend["kubesec-backend"]
        api["core-api"]
        worker["worker"]
        orch["lab-orchestrator"]
        checker["lab-checker"]
        gw["terminal-gateway"]
    end

    pg[("PostgreSQL")]
    redis[("Redis")]
    s3[("MinIO, S3 API")]
    kc["Keycloak, realm kubesec"]
    smtp["SMTP"]
    cluster["Lab cluster (Kubernetes)"]
    video["YouTube, BigBlueButton"]

    learner --> web
    staff --> admin
    learner -- "sign-in pages" --> kc
    learner -- "terminal WebSocket" --> gw
    web --> api
    admin --> api
    api --> pg
    api --> redis
    api --> s3
    api -- "JWKS, Admin API" --> kc
    api --> video
    worker --> pg
    worker --> redis
    worker --> s3
    worker --> smtp
    worker --> kc
    worker --> video
    orch --> pg
    orch --> redis
    orch --> cluster
    checker --> pg
    checker --> redis
    checker --> cluster
    gw --> pg
    gw --> redis
    gw --> cluster
```

Browsers call the web and admin apps, and those call core-api from their servers. Two things a
browser opens itself: the lab terminal's WebSocket on terminal-gateway and the live chat's
WebSocket on core-api (`KUBESEC_PUBLIC_API_URL`). The proxy in front and the frontend apps are in
the other two repositories.

## Binaries

| Binary | Does | Listens on | Probes |
|---|---|---|---|
| `core-api` | The HTTP API under `/api/v1`. Commands `serve`, `migrate`, `openapi`, `healthcheck`, `content import <dir> [--dry-run]` (`bins/core-api/src/main.rs`) | `KUBESEC_HTTP_ADDR`, default `0.0.0.0:8080` | `/healthz`, `/readyz` |
| `worker` | Delivers outbox events and runs periodic jobs. Commands `serve`, `healthcheck` | `KUBESEC_WORKER_HEALTH_ADDR`, default `0.0.0.0:8081`, probes only | `/healthz`, `/readyz` |
| `lab-orchestrator` | Claims queued lab sessions, provisions and removes environments, keeps warm pools, reaps what nothing holds (`bins/lab-orchestrator/src/lib.rs`) | `KUBESEC_LAB_ORCHESTRATOR_HEALTH_ADDR`, default `127.0.0.1:8091` | `/healthz`, `/readyz`, `/metrics` |
| `lab-checker` | Runs queued check runs through the driver and stores the result (`bins/lab-checker/src/lib.rs`) | `KUBESEC_LAB_CHECKER_HEALTH_ADDR`, default `127.0.0.1:8092` | `/healthz`, `/readyz`, `/metrics` |
| `terminal-gateway` | The lab terminal's WebSocket, `GET /terminal/v1/sessions/{id}?ticket=…` (`bins/terminal-gateway/src/lib.rs`) | `KUBESEC_TERMINAL_ADDR`, default `127.0.0.1:8090` | same listener: `/healthz`, `/readyz`, `/metrics` |

- All five need `KUBESEC_DATABASE_URL` and `KUBESEC_REDIS_URL` (`crates/platform/src/config.rs`).
- `/healthz` says the process is up. `/readyz` runs `SELECT 1` and a Redis `PING` and answers 503
  when one fails (`crates/platform/src/http.rs`). core-api and worker have no `/metrics`.
- `healthcheck` asks the same container's `/readyz`. The images have no shell, so container
  healthchecks use it.
- `core-api serve` does not migrate. On start it creates the first administrator when
  `KUBESEC_BOOTSTRAP_ADMIN_EMAIL` asks for one, and imports the lab templates of `labs/`.
- Only the three lab services link `crates/lab-drivers`, so core-api and worker compile no
  Kubernetes client (`crates/lab-drivers/src/lib.rs`).

## Modules and schemas

core-api is a modular monolith: one crate per module, one PostgreSQL schema per crate, named like
the crate (`crates/<module>/sqlx.toml`), each with its own migrations table. A module reads
another module's data only through that module's `app` traits (ports) or through events.
`scripts/check-boundaries.sh` rejects SQL that names another module's schema.

| Crate | Owns |
|---|---|
| `accounts` | Profiles, settings, stored roles, teacher profiles. Identity itself is in Keycloak |
| `catalog` | Courses, modules, lessons, learning paths, docs, articles, editable pages, uploaded images (`media`), content revisions, visual lessons |
| `learning` | Enrolments, lesson progress, reading position, bookmarks, the dashboard |
| `assessment` | Course exams, quizzes, attempts, grading |
| `gamification` | The KUBE points ledger, achievements, leaderboards |
| `certificates` | Issuing, PDFs (rendered in the worker with typst), public verification |
| `billing` | Plans, checkout, orders, subscriptions, the Payme and Click webhooks |
| `community` | Forum threads, comments, community events |
| `classroom` | Classes, join codes, members, assignments, announcements, the gradebook |
| `live` | Live lessons, the provider interface, chat and questions |
| `labs` | Lab templates, sessions, check runs, the driver interface, the fake driver |
| `ctf` | Challenges, events, teams, flags, scoring |
| `notifications` | In-app notifications and the e-mail queue |
| `feedback` | What people send with the web app's feedback button, with a private screenshot. Only core-api may read its schema (D-294) |
| `admin` | The admin app's API over the other modules' ports, the audit log, CSV exports, and the teacher routes (`/api/v1/teach/...`) |
| `platform` | No schema. Config, telemetry, database and Redis clients, token checks, errors, HTTP layers, outbox, object storage, the sealer, languages |
| `lab-drivers` | No schema. The real drivers: virtual clusters (vcluster) and KubeVirt machines |

`core-api migrate` runs the 15 migrators in a fixed order (`migrators()` in
`bins/core-api/src/app.rs`).

## HTTP

Set in `crates/platform/src/http.rs` and applied in `bins/core-api/src/app.rs`:

- Errors are RFC 9457 problem documents (`application/problem+json`) with `type`, `title`,
  `status`, `code`, and `errors[]` for field errors. The text is in the request's language.
  Internal errors are logged and never sent (`crates/platform/src/error.rs`).
- A request body is at most 1 MiB. Four routes take more: `POST /api/v1/admin/media` and
  `POST /api/v1/teach/media` 2 MiB, `POST /api/v1/feedback` 2 MiB of image in base64 (about 2.7 MiB),
  CTF attachments 20 MiB.
- A request gets 15 seconds, then 504.
- CORS is on only when `KUBESEC_CORS_ALLOWED_ORIGINS` lists origins.
- Every authenticated request passes the account gate: it creates the profile on the first
  request and refuses a blocked account.

## PostgreSQL, Redis

PostgreSQL holds all durable state. Redis holds what can be rebuilt or may be lost. Every key
starts with `KUBESEC_REDIS_PREFIX` (default `kubesec`), written `P` below.

| Key or channel | Use | Code |
|---|---|---|
| `P:lb:all`, `P:lb:month:<YYYY-MM>`, `P:lb:week:<YYYY-Www>` | Leaderboards (sorted sets); the worker rebuilds them from the ledger | `crates/gamification/src/domain.rs` |
| `P:pages:<slug>:<locale>` | The public answer of an editable page, 60 s, deleted on publish | `crates/catalog/src/adapters/pages.rs` |
| `P:docs:search:<address>` | Docs search limit | `crates/catalog/src/adapters/docs.rs` |
| `P:classroom:wrong-codes:<user>` | Wrong class codes | `crates/classroom/src/adapters/http.rs` |
| `P:labs:session:<id>` (channel) | "This session changed": core-api re-reads the database and tells the browser (SSE) | `crates/labs/src/keys.rs` |
| `P:labs:wake:orchestrator`, `P:labs:wake:checker` (channels) | Wake a lab service before its next poll | `crates/labs/src/keys.rs` |
| `P:labs:terminal-ticket:<sha256>` | A terminal ticket, 60 s, single use | `crates/labs/src/adapters/terminal_ticket.rs` |
| `P:labs:terminal-rate:<user>:<minute>` | Terminal ticket limit | same |
| `P:labs:terminals:<user>`, `P:labs:terminal-live:<connection>`, `P:labs:terminal-evict` | Open terminals per user and their eviction | `bins/terminal-gateway/src/limit.rs` |
| `P:live:chat` (channel) | Chat events between core-api instances | `crates/live/src/adapters/hub.rs` |
| `P:live:ticket:<token>`, `P:live:join:<token>` | Chat socket ticket; join link of a BigBlueButton room. 60 s, single use | same |
| `P:live:viewers:<lesson>` | Viewer counts per instance | same |
| `P:live:rl:<kind>:<user>` | Chat and question limits | same |
| `P:live:youtube:oauth-nonce:<nonce>` | The YouTube OAuth state's nonce, 600 s, single use | `crates/live/src/providers/youtube.rs` |
| `P:ctf:event:<id>` (channel) | Feeds an event's SSE stream | `crates/ctf/src/adapters/stream.rs` |
| `P:ctf:rl:submit:<user>[:<challenge>]`, `P:ctf:wrong-codes:<user>`, `P:ctf:wrong-flags:<event>:<user>` | CTF limits | `crates/ctf/src/adapters/limits.rs` |

Redis channels carry only a nudge. The receiver reads the truth from PostgreSQL.

## Keycloak

One realm, `kubesec`, exported in `infra/keycloak/realm-kubesec.json`.

| Client | Type | Use |
|---|---|---|
| `kubesec-web` | public, authorization code with PKCE (S256) | The learner's web app |
| `kubesec-admin` | confidential, authorization code with PKCE | The admin app |
| `kubesec-core-api` | confidential, service account only | core-api's and the worker's calls to the Admin API (`manage-users`, `view-users`) |

Both app clients put the audience `kubesec-api` into their access tokens. core-api accepts a
token when it is RS256, its key is in the realm's JWKS, and `iss`, `aud`, `exp`, `nbf` and a UUID
`sub` are right (`crates/platform/src/auth.rs`). Roles come from `realm_access.roles`.

| Realm role | What the code does with it |
|---|---|
| `kubesec-admin` | Opens every `/api/v1/admin/...` route (`AdminUser`; the role name is `KUBESEC_AUTH_ADMIN_ROLE`) |
| `teacher` | Opens `/api/v1/teach/...`, planning live lessons, creating classes |
| `moderator` | May hide forum threads and comments (`crates/admin/src/adapters/moderation.rs`) |
| `content-editor`, `lab-operator`, `support` | Defined in the realm and assignable in the admin app (`crates/accounts/src/identity.rs`). No route checks them today |
| `staff` | Included in the six roles above. The sign-in flow asks staff for a one-time code |
| `student` | Given to every new account. No route checks it |

core-api uses the Admin API to create and invite users, read and set roles, end sessions, send
action e-mails and set a user's language (`crates/accounts/src/identity.rs`). Without
`KUBESEC_KEYCLOAK_CLIENT_SECRET` that client is off. More in [security.md](security.md).

## Object storage

One bucket, `KUBESEC_S3_BUCKET` (`kubesec-certificates` in `.env.example`); without it storage is
off. `platform::objects::ObjectStore` (`put`, `get`, `delete`) is the interface, with an S3
implementation and one in memory for tests.

| Prefix | What | How a reader gets it |
|---|---|---|
| `certificates/<id>.pdf` | Certificate PDFs | A signed link to the bucket's public endpoint, valid 1 hour (`crates/certificates/src/adapters/storage.rs`) |
| `media/<id>` | Images of pages, lessons, docs and teacher profiles | core-api serves the bytes: `GET /api/v1/media/{id}` (`crates/catalog/src/adapters/pages.rs`) |
| `feedback/<id>` | Screenshots sent with feedback | core-api serves the bytes to administrators: `GET /api/v1/admin/feedback/{id}/screenshot` (`crates/admin/src/adapters/feedback.rs`) |
| `ctf/<challenge>/<attachment>` | CTF attachments | core-api serves the bytes to participants (`crates/ctf/src/adapters/learner.rs`) |

## Events: the outbox

A module that announces something writes a row to its own `<schema>.outbox` in the same
transaction as the change (`platform::outbox::enqueue`). The worker's relay polls the outbox of
ten schemas: accounts, learning, assessment, certificates, billing, community, classroom, live,
labs, ctf (`producer_schemas()` in `bins/worker/src/lib.rs`).

```mermaid
sequenceDiagram
    participant M as Module (core-api)
    participant DB as PostgreSQL
    participant W as worker relay
    participant C as Consumer

    M->>DB: BEGIN, change rows, INSERT outbox row, COMMIT
    loop every 500 ms when idle
        W->>DB: SELECT up to 50 due rows FOR UPDATE SKIP LOCKED
        W->>C: handle(event), inside the relay's transaction
        C->>DB: claim (consumer, event id) in its inbox, then its effect
        alt every handler succeeded
            W->>DB: mark published, COMMIT
        else a handler failed
            W->>DB: attempts + 1, next try after backoff
        end
    end
    Note over W,DB: after 10 failed attempts the row gets failed_at (parked)
```

- Delivery is at least once. A consumer records `(consumer, event id)` in its module's `inbox`
  with its effect, so a repeat is skipped.
- Backoff doubles per attempt up to 900 s. Parked events: [runbook.md](runbook.md), section 4.
- The event contracts are `api/events/<type>.v1.schema.json` (`make event-schemas`). The three
  `class.*` events have no schema file.

| Consumer | Events | Effect |
|---|---|---|
| `gamification.points` | `lesson.completed`, `lab.passed`, `ctf.solved`, `exam.passed` | KUBE points and achievements |
| `certificates.issue` | `lesson.completed`, `exam.passed` | Issues a course certificate |
| `certificates.pdf` (only with storage) | `certificate.issued` | Renders the PDF |
| `accounts.verify-email` | `user.registered` | Sends the confirmation e-mail |
| `notifications.events` | `user.registered`, `certificate.issued`, `exam.passed`, `payment.succeeded`, `payment.refunded`, `thread.replied`, `class.assignment_created`, `class.announcement_posted`, `class.deadline_soon`, `live.reminder_due` | In-app notifications and queued e-mails |

`exam.submitted` and `subscription.changed` are published and have no consumer.

The worker's jobs (`bins/worker/src/lib.rs`): `leaderboard-rebuild` (every 600 s),
`admin-export` (5 s), `admin-export-purge` (600 s), `class-deadlines` (300 s),
`certificate-pdf-backfill` (300 s, with storage), `live-recording-poll` (300 s, with a live
provider), `live-video-privacy` (15 s, with YouTube; [live.md](live.md)), `email-send` (15 s) and `email-purge` (3600 s), both with SMTP. A failed run is logged
and the job runs again at its next interval.

## Labs

A lab is a template (`labs/*.yaml`, format in [lab-templates.md](lab-templates.md)) and, per
learner, a session with an environment of its own. The session's row in `labs.sessions` is the
queue: there is no separate queue table.

```mermaid
sequenceDiagram
    actor L as Learner (browser)
    participant W as web
    participant A as core-api
    participant DB as PostgreSQL
    participant O as lab-orchestrator
    participant K as Lab cluster
    participant C as lab-checker
    participant G as terminal-gateway

    L->>W: start the lab
    W->>A: POST /api/v1/labs/sessions
    A->>DB: limits checked, session inserted (queued)
    A-->>O: wake (Redis)
    O->>DB: claim the oldest queued session
    O->>K: provision the environment, run setup
    O->>DB: session ready
    A-->>W: SSE: the session changed
    L->>W: open the terminal
    W->>A: POST /api/v1/labs/sessions/{id}/terminal
    A-->>W: WebSocket URL with a one-time ticket (60 s)
    L->>G: WebSocket /terminal/v1/sessions/{id}?ticket=...
    G->>K: attach to the learner's shell
    L->>W: check my work
    W->>A: POST /api/v1/labs/sessions/{id}/checks
    A->>DB: check run queued, session checking
    A-->>C: wake (Redis)
    C->>K: run the template's checks
    C->>DB: result stored, session passed or failed
    A-->>W: SSE: the session changed
```

- **States** (`crates/labs/src/session.rs`): `queued` → `provisioning` → `ready` ⇄ `checking` →
  `passed` or `failed` (a failed session can be checked again); a live session can be `stopped`
  or become `expired`; a session that cannot be provisioned ends in `error`.
- **Polling.** The orchestrator and the checker wake on Redis and also poll every 5 seconds. The
  orchestrator's reaper runs at start and every 60 seconds and removes environments no session
  holds.
- **Drivers.** `KUBESEC_LABS_DRIVER` is `fake` (default) or `real`. `fake` simulates sessions,
  checks and the terminal with no cluster, and its sessions are marked simulated. `real` uses
  the vcluster driver for `k8s` labs: a host namespace `lab-<id>` with a virtual cluster, a
  toolbox pod and the learner's shell pod (`crates/lab-drivers/src/vcluster/`). For `linux` labs
  `KUBESEC_LABS_LINUX_DRIVER` is `fake` (default) or `kubevirt`: one virtual machine per
  session, reached over SSH (`crates/lab-drivers/src/linux/`). So `real` alone still simulates
  Linux labs.
- **Credentials.** Each lab service has its own kubeconfig
  (`KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG`, `KUBESEC_LAB_CHECKER_KUBECONFIG`,
  `KUBESEC_LAB_GATEWAY_KUBECONFIG`), or the pod's ServiceAccount when it runs in the cluster.
- **Other users of sessions.** CTF instance challenges start an ordinary session with the
  purpose `ctf` through the port `labs::app::LabInstances` ([ctf.md](ctf.md)).
- Isolation and limits: [security.md](security.md). The cluster itself: kubesec-deploy
  `lab-cluster/` and `docs/lab-host.md`.

## Live providers

The live module plans lessons and leaves the video to a provider
(`crates/live/src/provider.rs`, `crates/live/src/providers/`):

| Provider | On when | What it does |
|---|---|---|
| YouTube | `YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET` and `KUBESEC_SEALER_KEY` are set | Broadcasts on one platform channel through the YouTube Data API v3; viewers get an embedded player |
| BigBlueButton | `BBB_URL` and `BBB_SECRET` are set | A meeting per lesson; each person joins through a single-use link of ours |
| Fake | `KUBESEC_LIVE_FAKE=true` | Replaces both, with no video and no network calls (development) |

With none configured the provider list is empty and no lesson can be planned. Details:
[live.md](live.md).
