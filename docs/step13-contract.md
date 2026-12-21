# Step 13 contract: labs

The contract is the code committed as "step 13 contract" (decisions D-119 to D-126) with the
owner's answers (D-127). This page
says where it is, who owns what, and the rules that the code alone does not show.

## Where the contract is

| Part | Where |
| --- | --- |
| REST routes and bodies | `api/openapi.json`, generated from the stubs: learner routes in `crates/labs/src/adapters/http.rs`, admin routes in `crates/admin/src/adapters/labs.rs`. Every stub answers 501 until built. |
| Template format | `api/lab-template.schema.json` (JSON Schema draft-07, also served by `GET /api/v1/admin/labs/template-schema`) and `crates/labs/src/template.rs` (the types it reads into). Seed labs: `labs/*.yaml`. |
| Check types and results | `crates/labs/src/check.rs`: `CheckSpec`, `CheckResult`, `CheckRun`, `CheckRequest`. |
| Sessions and the state machine | `crates/labs/src/session.rs`: `SessionState::can_become`, `LabSession`. |
| Session events (SSE) | `crates/labs/src/events.rs`: `LabEvent`, `LabEventKind`; wire format in the module comment; `LabNudge` and `publish` (what services send on Redis). |
| Seeds and placeholders | `crates/labs/src/seed.rs`: `draw`, `fill`, `placeholders`, `check`, `Builtins`. |
| Redis names | `crates/labs/src/keys.rs`: `RedisKeys` (session channel, wake-ups, terminal tickets). |
| Terminal socket | `crates/labs/src/terminal.rs`: ticket flow, `TerminalClientMessage`, `TerminalServerMessage`, close codes; also in `api/openapi.json`. |
| Environment drivers | `crates/labs/src/driver.rs`: `EnvironmentDriver`; `crates/labs/src/fake.rs`: `FakeDriver`; `crates/lab-drivers` (skeleton): `build(driver, role)`, `client(kubeconfig)`. |
| Admin interface and settings | `crates/labs/src/app.rs`: `LabsAdmin` (W1), `LabTemplates` (W2), `LabSettings`, `LabsConfig`. |
| Tables | the migrations below. |
| Frontend types | kubesec-frontend `packages/api-client/src/generated/schema.ts` (from a copy of `api/openapi.json`). |

Changing any of these is a contract change: ask the lead. Check before every commit that
`git diff main -- api/openapi.json api/lab-template.schema.json` is empty and
`cargo test -p core-api --test it openapi::` passes without `UPDATE_OPENAPI`.

## Owners

| Worker | Branch | Owns (may edit) |
| --- | --- | --- |
| W1 orchestrator | `wip/13-orchestrator` | `bins/lab-orchestrator/**` (new); `crates/lab-drivers/src/vcluster/**` (and its `mod` line and `build` arm in `lib.rs`), including its terminal attach; new files under `crates/labs/src/adapters/` for sessions, limits, the session view and the SSE stream; in `crates/labs/src/adapters/http.rs` the session stubs (`lesson_labs`, `lab_playgrounds`, `start_lab_session`, `my_lab_sessions`, `lab_session`, `lab_session_events`, `extend_lab_session`, `stop_lab_session`) and `LabsState`; in `crates/admin/src/adapters/labs.rs` the overview, sessions, stop, settings and test-run stubs; `bins/core-api/src/app.rs` (labs state and ports); kubesec-deploy `lab-cluster/rbac/orchestrator.yaml` and what the vcluster driver needs on the host (branch `wip/13-orchestrator` there) |
| W2 checker and templates | `wip/13-checker` | `bins/lab-checker/**` (new); `crates/lab-drivers/src/linux/**` (and its `mod` line and `build` arm in `lib.rs`), including its terminal attach; new files under `crates/labs/src/` for the validator and the check types; in `crates/labs/src/adapters/http.rs` the stubs `run_lab_checks`, `lab_check_history`; in `crates/admin/src/adapters/labs.rs` the template stubs (list, create, validate, schema, get, save, status); the seed import at core-api start (one call in `bins/core-api/src/app.rs`); `labs/*.yaml` and their end-to-end tests; `seed/dev.sql` (lab lesson templates); kubesec-deploy `lab-cluster/kubevirt/**` and `lab-cluster/rbac/checker.yaml` (branch `wip/13-checker` there) |
| W3 terminal-gateway and the lab cluster | `wip/13-terminal` | kubesec-deploy `make lab-cluster`, `make lab-cluster-down` and `lab-cluster/**` except the files of W1 and W2 (branch `wip/13-terminal` there), built first; `bins/terminal-gateway/**` (new); in `crates/labs/src/adapters/http.rs` the stub `lab_terminal_ticket` (and the Redis it needs in `LabsState`); `lab-cluster/rbac/gateway.yaml`; tests of the socket against `FakeDriver`, and against the real drivers after the merge |
| W4 frontend | `wip/13-frontend` | kubesec-frontend only |

Files several workers touch (`crates/labs/src/adapters/http.rs`, `crates/admin/src/adapters/labs.rs`,
`crates/labs/src/lib.rs`, `crates/lab-drivers/src/lib.rs`, `bins/core-api/src/app.rs`,
`Cargo.toml`, `Cargo.lock`, `.sqlx/`, `docs/labs-notes.md`, `docs/decisions.md`): replace only your
own stubs, keep the change small and local; the lead merges W1 → W2 → W3 → W4 and resolves them.
A service that uses `lab-drivers` adds exactly `lab-drivers = { path = "crates/lab-drivers" }` to
the workspace dependencies, right after the `labs` line. The lead adds the three services to
kubesec-deploy `compose.yaml` and the Dockerfile builds at the merge.

Decision numbers: W1 D-130 to D-139, W2 D-140 to D-149, W3 D-150 to D-159, appended at the end
of `docs/decisions.md`. W4 writes to kubesec-frontend `docs/decisions.md`.

Crates: `kube` and `k8s-openapi` are pinned (D-128); W2 may add, after reading their docs and
noting them in `docs/labs-notes.md`, a YAML parser that reports line and column, a JSON Schema
validator, `regex` and a Rego evaluator (or use the OPA binary). Metrics are Prometheus text
written by hand. Any other crate: record a decision with the reason, and list it in the report.

## Migrations

Files are pre-assigned; numbers never clash. The owner may still edit its spare file; the written
files keep the table and column names that the contract uses.

| File | Owner |
| --- | --- |
| `crates/labs/migrations/0001_templates.sql`, `0002_sessions.sql`, `0003_capacity.sql` (written) | lead |
| `crates/labs/migrations/0004_*.sql` (spare) | W1 |
| `crates/labs/migrations/0005_*.sql` (spare) | W2 |
| `crates/labs/migrations/0006_*.sql` (spare) | W3 |

## Rules the code does not show

### Templates

After the JSON Schema, the validator (W2) checks, each error with its line and column:

- check ids and task ids are unique; every id in a task's `checks` names a check; every check is
  in a task (playgrounds have neither);
- `pass_points` is at most the sum of the points;
- every `{name}` in `setup` and `checks` is a seed or `{registry}`, `{session}` or `{shell_image}`
  (D-187); every seed
  generator is well formed (`{rand:N}`, `{hex:N}` with N 1–32, `{int:A-B}` with A ≤ B);
- regular expressions compile (Rust `regex` syntax; no look-around);
- by kind: `k8s` only: `apply`, `wait`, `k8s_resource`, `policy`, `probe_script`,
  `behaviour_probe` with `create`; a `k8s` lab's `script_test` path is under `/home/student/`
  (D-187); `linux` only: `write_log`, `start_service`, `stop_service`, `enable_service`,
  `disable_service`, `service`;
- `from`: `namespace/pod` in `k8s` labs; in `linux` labs absent or `outside`, on `http` and `tcp`
  only. An outside URL is `http://machine[:port]/…` and an outside `tcp` host is `machine`, with a
  literal port (D-168);
- `linux`: the checks the learner's root cannot fake (`answer` on a seed drawn per session,
  `http` and `tcp` `from: outside`) reach `pass_points`, and the checks that run in the machine
  cannot make up for a missing one (D-168; how to write them: [lab-templates.md](lab-templates.md));
- `resources`: quantities in Kubernetes notation, within the pool's limits (W1 gives the limits);
- the `version` is the number the save gives it (D-120).

Status: `draft → testing | published`, `testing → draft | published`, `published → disabled`,
`disabled → published`; publishing a version disables the template's previous published one.
Live sessions keep their version; a disabled version starts no new session.

Seed labs: `labs/*.yaml` are embedded in the binary and inserted as `draft` at core-api start when
their `(id, version)` is absent (as `published` with `KUBESEC_DEV_AUTOPUBLISH_LABS=true`, the dev
stack only, when the lab's catalogue status is `ready`, D-188); an existing row is never changed
(D-127). The dev seed lesson
`lab-01` gets `lab_template: logs-find-crash` in `seed/dev.sql` (W2).

A lesson's lab is `catalog.lessons.lab_template` (set in the course editor). `GET
/lessons/{id}/labs` shows it only when that template has a published version; otherwise the lesson
says the lab is not ready.

### Sessions

Access to start: signed in, e-mail verified, enrolled in the course with a plan that covers it
(lesson labs), `access.plan` covered (playgrounds), new sessions not paused, under the limits
(D-121). Administrators' test runs skip the plan and the daily minutes, not the live-session limit.

Refusals: every refused lab request names its reason in the problem's `code` (D-165:
`lab-paused`, `lab-queue-full`, `lab-active-exists`, `lab-daily-limit`, …; the full list is the
`LabProblemCode` schema). A session that ends in `error` names its reason in `errorCode`
(`LabErrorCode`: `LAB-RUNTIME`, `LAB-PROVISION`, …). The apps show one Uzbek text per code.

Queue: `queuePosition` is 1 for the oldest queued session; it changes only by events, never by
polling. Sessions leave the queue oldest first when a pool has room.

Passed: `expiresAt` becomes the earlier of itself and now plus `PASSED_GRACE_MINUTES` (10); extend
answers 409; the page says "Lab bajarildi — 10 daqiqadan so'ng yopiladi" with the stop button.

Expiry and reaper: the orchestrator ends sessions at `expiresAt` (reason `expired`) and destroys
their environments; on start it compares `driver.list()` with the live sessions and destroys
environments no live session holds. `labs.usage` adds the seconds from `ready` to the end.

Visibility: a learner sees only their own sessions (another's is 404). Seeds, `setup`, expected
values, the driver's handle and the pool never reach a browser; administrators see the pool.

### Checks

The checker never runs anything through the learner's shell and never reads files the learner
could fake when a behaviour check can decide. In a `linux` lab the learner is root in the machine,
so whatever the checker runs there can lie; the points that pass a lab come from checks that run
nothing there (D-168, [lab-templates.md](lab-templates.md)). Per run: the checks in template order, each with a
timeout (10 s unless the check says otherwise), `check_progress` after each, `check_done` at the
end. A run that cannot reach the environment ends `error` and gives no points. Logged per run: the
session, each check's status and duration; never answers or seeds.

### Terminal

Ticket only for a `usable` session of the caller (administrators: any session, read-only unless it
is their own test run). The gateway checks the ticket and the session state, then attaches; beyond
`terminalsPerUser` open terminals the user's oldest closes (4409). Idle means no
input from the browser for `terminalIdleSeconds`. The `Origin` must be one of
`KUBESEC_CORS_ALLOWED_ORIGINS` or the public web URL.

### Observability

Metric names (Prometheus, served on each service's health address under `/metrics`):
`kubesec_lab_sessions{state}`, `kubesec_lab_queue_length`, `kubesec_lab_provisioning_seconds{kind}`
(orchestrator), `kubesec_lab_check_runs_total{result}` (checker: `passed`, `failed`, `error`),
`kubesec_lab_terminals` (gateway). Logs carry session and template ids, never seeds, answers,
tickets or credentials. Admin actions write audit rows (`lab.template_*`, `lab.session_stop`,
`lab.settings`).

## Configuration

| Variable | Read by | Meaning |
| --- | --- | --- |
| `KUBESEC_LABS_DRIVER` | core-api, the three services | `fake` (default) or `real` |
| `KUBESEC_LABS_MAX_ACTIVE_PER_USER`, `KUBESEC_LABS_DAILY_MINUTES`, `KUBESEC_LABS_CHECKS_PER_MINUTE`, `KUBESEC_LABS_MAX_QUEUE` | core-api | defaults of the admin settings (1, 90, 6, 20) |
| `KUBESEC_TERMINAL_IDLE_SECONDS`, `KUBESEC_TERMINALS_PER_USER` | core-api, gateway | defaults (900, 2) |
| `KUBESEC_TERMINAL_PUBLIC_URL` | core-api | base of the socket address in tickets (default `ws://127.0.0.1:8090`) |
| `KUBESEC_TERMINAL_ADDR` | gateway | listen address (default `127.0.0.1:8090`) |
| `KUBESEC_LAB_ORCHESTRATOR_HEALTH_ADDR` | orchestrator | health and metrics (default `127.0.0.1:8091`) |
| `KUBESEC_LAB_CHECKER_HEALTH_ADDR` | checker | health and metrics (default `127.0.0.1:8092`) |
| `KUBESEC_LABS_REGISTRY` | orchestrator, checker | host of the internal registry mirror, for `{registry}` |
| `KUBESEC_LABS_SHELL_IMAGE` | orchestrator, checker | the learner's shell image (the track image by digest), for the shell, sandbox pods and `{shell_image}` (D-187) |
| `KUBESEC_DEV_AUTOPUBLISH_LABS` | core-api | `true` imports the catalogue's `ready` seed labs as published; drafts stay drafts (dev stack only; default `false`; D-188) |

Each service gets its own lab-cluster credentials (W1 names the variables from the kube-rs docs).
Placeholders only in `.env.example`; never a real value anywhere.

## The lab cluster (development)

One shared cluster, made by W3's `make lab-cluster` in kubesec-deploy: kind or k3s on the lead's
rootless Podman (never the default Podman storage, which holds the owner's stack), gVisor
installed, a CNI that enforces NetworkPolicy, `/dev/kvm` passed to the node when present (this
machine has it) for KubeVirt, which W2's `lab-cluster/kubevirt/` installs and `make lab-cluster`
calls when present. Its admin kubeconfig is `~/code/Kubesec/.work/lab-cluster/kubeconfig`, written
last, when the cluster is ready. Only W3 changes the cluster itself; W1 and W2 create objects only
in namespaces starting with `w1-` or `w2-` (or through their drivers) and delete them. Until the
kubeconfig exists, work against the fake driver and look again later. The cluster stays up when
W3 is done; the lead stops it.

The `linux` driver is KubeVirt unless its docs show a real blocker (D-127); W2 measures VM boot
time and sizes the warm pool for it.

## Web routes (for links)

Web: `/learn/<course>/lab/<lab>`, `/play`, `/play/servers` (the learner's playground sessions).
Admin: `/labs` (overview, sessions, pools, kill switch), `/labs/templates/<id>` (editor, new).

## Checks per worker

Backend (from the worktree root, with the session's environment variables):
`cargo fmt --all -- --check`, `cargo clippy -p <crates> --all-targets -- -D warnings`,
`cargo test -p <crates>`, `cargo test -p core-api --test it openapi::`. The test Postgres and
Redis are shared (`KUBESEC_TEST_DATABASE_URL`, `KUBESEC_TEST_REDIS_URL`); every test gets its own
database. Tests use the fake driver; tests against a real lab cluster are `#[ignore]` and run with
`make test-labs`.

Report in at most 15 lines: done / not done, commits, tests run with counts, what ran on a real
cluster and what on the fake, open questions.
