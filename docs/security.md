# Security

What the code and the configuration enforce today, each item with where it lives, and at the end
what is not covered. `D-nnn` is a decision in [decisions.md](decisions.md). "kubesec-deploy"
means the other repository.

## Sign-in and tokens

Identity is in Keycloak (realm `kubesec`, `infra/keycloak/realm-kubesec.json`). The backend holds
no passwords.

- **Clients.** `kubesec-web` is public, `kubesec-admin` confidential; both use the authorization
  code flow with PKCE (S256). `kubesec-core-api` is a service account for the Admin API with
  `manage-users` and `view-users` only. No client accepts the password grant.
- **Token check** (`crates/platform/src/auth.rs`): RS256 only, the key looked up by `kid` in the
  realm's JWKS; `iss` and `aud` must match (`KUBESEC_AUTH_ISSUER`, audience `kubesec-api`);
  `exp` and `nbf` are checked with 30 seconds of leeway; `sub` must be a UUID. `azp` is not
  checked (D-12).
- **Keys.** The JWKS is cached for 600 seconds; an unknown `kid` forces a refresh at most every
  30 seconds. Cached keys keep working while Keycloak is down; with no key at all the answer is
  503.
- **Lifetimes** (realm): access token 300 seconds, SSO session idle 1800 seconds, at most 36000.
- **Brute force** (D-299): five wrong passwords make that address wait for that account, from 30
  seconds up to 5 minutes; other addresses are not touched, so nobody can lock an owner out. After 50
  wrong passwords for one account in an hour every address has only two free tries. Five wrong
  one-time codes make the whole account wait, up to 15 minutes. It is an extension of Keycloak
  (kubesec-frontend `apps/auth-theme/sign-in-delays`); without it the realm's own protection applies
  (10 failures lock the account).
- **Passwords** (D-300): at least 12 characters, of any kind, and not the account's e-mail. Checked when
  a password is set; older ones keep working. 46,825 leaked passwords are refused too (D-301,
  `infra/keycloak/README.md`).
- **Blocked accounts.** Every authenticated request passes the account gate, which reads the
  profile and refuses a blocked account with 403, also for a token issued before the block
  (D-50, D-68). "End sessions" in the admin app stops new tokens; an issued one lives out its
  5 minutes.
- **Confirmed e-mail.** Not needed to sign in (`verifyEmail` is false, D-60). Needed to start a
  lab, to start a CTF instance and to join an `everyone` CTF event.

### The closed beta

With `KUBESEC_BETA_INVITE_ONLY=true` new people come in only with an invite code or an
administrator's invitation (D-289 to D-293). Two locks, each enough alone against an uninvited
visitor:

- The realm's own registration is closed (`registrationAllowed: false`); Keycloak itself refuses.
  kubesec-deploy's `scripts/beta.sh` changes it, because core-api has no right to change the realm.
- The account gate refuses a profile (403 `invite-only`) to an account that no code, administrator
  or bootstrap made and that Keycloak created after the beta began.

`POST /api/v1/sign-up` makes an ordinary learner's account: no role, no password; the e-mailed link
confirms the address and sets the password. Its answers do not tell whether an address has an
account, nor why a code is not accepted. Codes are stored as SHA-256 hashes of 79 random bits and
shown once. Neither codes nor e-mail addresses are in the log or the audit entries.

## Roles

Roles come from the token's `realm_access.roles`.

| Role | Guard | Opens |
|---|---|---|
| `kubesec-admin` | `AdminUser` (`crates/platform/src/auth.rs`) | Every `/api/v1/admin/...` route |
| `teacher` | `Teacher` (`crates/admin/src/adapters/teach.rs`, `crates/live/src/adapters/http.rs`) | `/api/v1/teach/...` for the courses the user is assigned to (else 404); own live lessons; creating classes. An administrator without the role gets 403 on `/teach` |
| `moderator` | `Caller` (`crates/admin/src/adapters/moderation.rs`) | Hiding forum threads and comments (D-117). Not the live chat |
| `content-editor`, `lab-operator`, `support` | none | Nothing. They are assignable, and through `staff` they bring the one-time code |

## The one-time code for staff (TOTP)

- **What enforces it.** The realm's browser flow "kubesec browser" has a sub-flow that requires
  the one-time-code form for every user with the role `staff` (D-62). `staff` is included in
  `teacher`, `content-editor`, `lab-operator`, `support`, `moderator` and `kubesec-admin`. A
  staff user without an authenticator must set one up at sign-in. Other users are asked only if
  they set one up themselves.
- **What does not.** core-api checks no `acr`, `amr` or other claim about the second factor.
  The rule holds because every token comes from that Keycloak flow.
- **Policy.** TOTP with SHA-1, 6 digits, 30 seconds (the realm's `otpPolicy`).
- **The first administrator** is created by core-api from `KUBESEC_BOOTSTRAP_ADMIN_EMAIL` with
  no password: an invitation link valid for 3 days, and the code is set up at the first sign-in
  (D-116; [runbook.md](runbook.md), section 7).
- **Test.** `make test-keycloak` signs a staff user in with a code against a real Keycloak. It
  is not part of the ordinary run.
- **Not covered.** Keycloak's own bootstrap administrator (the `master` realm) is outside this
  flow. In kubesec-deploy's production setup its console is published on the server's loopback
  only.

## Audit log

`admin.audit_log` (`crates/admin/migrations/`): actor, action, target, details, time, and an
outcome (`pending`, `done`, `failed`).

- A change in the database and its audit row commit in one transaction (D-49). An action that
  calls Keycloak, a provider or the lab cluster writes a `pending` row first and settles it
  afterwards; a crash in between leaves `pending` (D-50).
- **Who writes:** every changing admin route; the teacher routes (`details.as` is `teacher`);
  moderation; the first-administrator bootstrap and `core-api content import` (actor: the nil
  UUID); a sign-up with an invite code (nil UUID; the entry names the code's id, D-293); what is
  done with a lesson's YouTube video, by its teacher, an administrator or, with the
  nil UUID, the worker (D-272).
- **Reading:** `GET /api/v1/admin/audit`, administrators only. Reads are not audited.
- **Limits.** The code never updates a settled row or deletes one, but no trigger or grant stops
  someone with core-api's or the worker's database role. There is no retention rule and no
  export of the log.
- Kept next to their data, not in the admin log: `classroom.announcement_audit` (D-258),
  `classroom.member_audit`, `live.moderation_log`. The CTF submission log is described in
  [ctf.md](ctf.md).

## Lab isolation

Learners run their own commands, so a lab session is treated as hostile code. The measures
below are for the real drivers; the fake driver runs nothing. Details and measurements:
[labs-notes.md](labs-notes.md).

**Kubernetes labs** (`crates/lab-drivers/src/vcluster/`):

- One virtual cluster per session in a host namespace `lab-<id>`. The learner is administrator
  inside it; the shell holds only a token of that virtual cluster.
- **gVisor.** Every pod the virtual cluster syncs to the host runs with
  `runtimeClassName: gvisor`: the learner's pods, the shell, the virtual cluster's CoreDNS. The
  virtual cluster's control plane and the toolbox pod (the platform's own code) do not. Where
  gVisor cannot start a sandbox the pool reports unhealthy and sessions wait; no learner pod is
  run without it.
- **Pod Security.** The host namespace enforces `baseline` and warns and audits at `restricted`
  (D-135).
- **Network.** Default deny for the platform's pods. Learner pods have no route to the internet.
  With Calico's policy tier on a lab host they reach only their own session's pods, their
  virtual cluster's API and DNS, and the registry mirror (D-178). On the local kind cluster the
  virtual cluster chart's own policy is the boundary.
- **Quotas.** A ResourceQuota and LimitRange per namespace: the template's CPU and memory plus
  the platform's share, a pod count, no NodePort or LoadBalancer Services, a storage limit
  (D-142, D-180). A template may ask for at most 4 CPU and 8 GiB
  (`crates/labs/src/validate.rs`).
- **Pods of the platform.** The toolbox has no ServiceAccount token, runs as non-root with a
  read-only root filesystem and no capabilities. The shell runs as uid 1000 with no privilege
  escalation, no capabilities and the default seccomp profile.

**Linux labs** (`crates/lab-drivers/src/linux/kubevirt/`): one KubeVirt virtual machine per
session in a namespace with Pod Security `restricted`, default deny, ingress only for SSH from
KubeVirt's API and for the template's outside checks, no egress, key-only SSH with a pinned host
key. The learner has sudo inside their own machine (D-166).

**Time and capacity** (`crates/labs/src/app.rs`, `bins/lab-orchestrator/`):

| Limit | Default | Setting |
|---|---|---|
| Live labs per user | 1 | `KUBESEC_LABS_MAX_ACTIVE_PER_USER` |
| Lab minutes per user and day | 90 | `KUBESEC_LABS_DAILY_MINUTES` |
| Checks per minute | 6 | `KUBESEC_LABS_CHECKS_PER_MINUTE` |
| Waiting sessions | 20 | `KUBESEC_LABS_MAX_QUEUE` |
| Sessions at once per driver | 4 | `KUBESEC_LABS_K8S_CAPACITY`, `KUBESEC_LABS_LINUX_CAPACITY` |
| A session's lifetime | per template: 5 to 480 minutes, extensions capped | `api/lab-template.schema.json` |

Administrators can change the first four in the admin app and pause all labs (the kill switch).
The orchestrator ends expired sessions, removes their environments, and its reaper removes
environments no session holds. The defaults are guesses, not measurements (D-126).

**Terminal** (`crates/labs/src/adapters/terminal_ticket.rs`, `bins/terminal-gateway/`): the
browser gets a ticket of 32 random bytes that works once and for 60 seconds; only its SHA-256 is
stored. The gateway refuses a missing or unlisted `Origin`. A user has at most 2 terminals
(the oldest is closed), and an idle terminal closes after 900 seconds. An administrator can open
another user's session read-only.

**The cluster's side** (kubesec-deploy `lab-cluster/`): a host firewall that lets in SSH from
the admin network and the API server's port from the platform (D-169); one ServiceAccount per
lab service with only the rights it needs, the orchestrator's writes limited to labelled
`lab-*` namespaces by an admission policy (D-136, D-158); tokens of 7 days renewed daily
(D-170); a registry mirror so that sessions need no internet.

## The database

In kubesec-deploy, locally and in production, each service logs in to PostgreSQL with a role of its
own (`postgres/roles.sh` there, D-261):

| Role | Used by | Rights |
|---|---|---|
| `kubesec_owner` | `core-api migrate`, the local seed | Owns the 15 schemas and what is in them |
| `kubesec_api` | core-api | SELECT, INSERT, UPDATE, DELETE in all 15 schemas |
| `kubesec_worker` | worker | The same in 13; SELECT in `catalog`; nothing in `feedback` (D-294) |
| `kubesec_lab_orchestrator` | lab-orchestrator | SELECT, INSERT, UPDATE, DELETE in `labs` |
| `kubesec_lab_checker` | lab-checker | The same in `labs` and `learning`; SELECT in `catalog` |
| `kubesec_terminal_gateway` | terminal-gateway | SELECT in `labs` |

- No role above is a superuser or may create roles or databases, and none can connect to Keycloak's
  database; the role `keycloak` cannot connect to `kubesec`. The five service roles own nothing, so
  they cannot create, change or drop a table, and they cannot read `_sqlx_migrations`.
- The superuser `kubesec` is for the script, backups and people. The `compose.yaml` of this
  repository, for development alone, still uses it for everything (D-262).
- Within a schema a service role can read and change every row: the roles separate services, not
  modules inside core-api.

## Rate limits

### Limits per account

These count per user, in every session, on every instance of core-api and from every address
together. The numbers are constants in the code.

| What | Limit | Window | Enforced in | Kept in |
|---|---|---|---|---|
| CTF flag submissions, all challenges, team events too (D-236) | 10 | 1 minute, sliding | `crates/ctf/src/adapters/limits.rs` | Redis |
| CTF flag submissions to one challenge | 5 | 1 minute, sliding | the same | Redis |
| Wrong CTF invite and team codes, together | 10 | 10 minutes from the first | the same | Redis |
| Uploads: images by administrators and teachers, CTF attachments, together (D-265) | 30 and 300 | 1 minute and 1 hour, sliding | `crates/admin/src/adapters/uploads.rs` | Redis |
| Live chat messages (D-92) | 1 and 10 | 1 second and 30 seconds, sliding | `crates/live/src/adapters/hub.rs` | Redis |
| Live questions | 3 | 1 minute, sliding | the same | Redis |

The first four answer 429 `rate-limited` with `Retry-After` in seconds; a try over the limit is not
checked and not counted. The chat is a socket: it answers an error message `rate-limited` with
`retryAfterMs`. Flag submissions and uploads are counted when they are made, right or wrong. The
limit of an upload is checked after the caller's role and before the body is read.

The limits of sign-in, and the limits per address with their higher values for partner networks, are
in HAProxy: kubesec-deploy `docs/deploy-production.md`. Keycloak also counts sign-in failures (above).

### Other limits

| What | Limit | Per | Kept in |
|---|---|---|---|
| Resending the confirmation e-mail | 1 a minute | user | PostgreSQL |
| Quiz attempts | 10 an hour | user and quiz | PostgreSQL |
| Forum threads; comments (D-43) | 5; 30 an hour | author | PostgreSQL |
| Wrong class codes (D-82) | 10 in 10 minutes | user | Redis |
| Docs search (D-246) | 30 a minute | address | Redis |
| Feedback, signed in (D-296) | 10 an hour, 30 a day | account | Redis |
| Feedback, signed out | 10 an hour | visitor's address (IPv6: its /64), when the web app vouches for it | Redis |
| The same, address not vouched for | 20 an hour | all such requests together | Redis |
| Feedback, signed out | 60 an hour, 200 a day | everybody together | Redis |
| Sign-ups with an invite code (D-292) | 300 in 15 minutes | visitor's address (IPv6: its /64), when the web app vouches for it | Redis |
| The same, address not vouched for | 60 in 15 minutes | all such requests together | Redis |
| The same | 1000 in 15 minutes | everybody together | Redis |
| Lab checks | 6 a minute | session | PostgreSQL |
| Terminal tickets | 10 a minute | user | Redis |

The docs search limit takes the address from the last `X-Forwarded-For` entry; requests without
the header share one counter. Its behaviour behind the production proxy has not been tested
(D-246).

## Secrets and keys

Names only. Values come from the environment; `<NAME>_FILE` can name a file instead
(`crates/platform/src/config.rs`). None is in a repository; `.env.example` has placeholders.

| Name | What it protects | Without it |
|---|---|---|
| `KUBESEC_DATABASE_URL`, `KUBESEC_REDIS_URL` | The stores | The service does not start |
| `KUBESEC_SEALER_KEY` | Seals (AES-256-GCM, the context as associated data) the YouTube refresh token, the OAuth state, stream keys and CTF regex flags (D-100) | A configured YouTube stops the start; regex flags are refused |
| `KUBESEC_CTF_FLAG_KEY` | Keyed hashes of CTF flags, submissions and invite codes (D-230) | 503 `ctf-off` on routes that need it; with `KUBESEC_ENV=production` core-api does not start (D-263) |
| `KUBESEC_CTF_FLAG_KEYS_OLD` | The flag keys before it, still accepted (D-264) | Nothing they made is valid |
| `KUBESEC_KEYCLOAK_CLIENT_SECRET` | core-api's and the worker's Admin API client | User management answers 503 |
| `KUBESEC_KC_ADMIN_CLIENT_SECRET`, `KUBESEC_KC_SERVICE_CLIENT_SECRET` | The secrets the realm import gives the two confidential clients | — |
| `KUBESEC_WEB_SECRET` | The web app's word for a visitor's address (D-292, D-296). It opens nothing: who has it can only choose which address a request counts for | Signed-out visitors share the lower limit |
| `KUBESEC_S3_ACCESS_KEY`, `KUBESEC_S3_SECRET_KEY` | The bucket | Required once `KUBESEC_S3_BUCKET` is set |
| `KUBESEC_PAYME_KEY`, `KUBESEC_CLICK_SECRET_KEY` | Authenticating the payment providers' calls | That provider is off |
| `BBB_SECRET`, `YOUTUBE_CLIENT_SECRET` | The live providers | That provider is off |
| `KUBESEC_SMTP_URL` | May hold the SMTP password | No e-mail is sent |
| `KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG`, `KUBESEC_LAB_CHECKER_KUBECONFIG`, `KUBESEC_LAB_GATEWAY_KUBECONFIG` | Each lab service's identity on the lab cluster | The real driver does not start outside a pod |
| `KUBESEC_LABS_LINUX_CHECKER_KEY`, `KUBESEC_LABS_LINUX_LEARNER_KEY` | SSH keys of the KubeVirt driver | — |

- Terminal and chat tickets are random values, not signed tokens: there is no ticket key.
- kubesec-deploy's `scripts/sync-env.sh` generates the random values, prints names only and
  never changes a value that exists. In production it runs on the server, so the values exist
  only in the server's `.env`.
- `KUBESEC_ENV=production` (kubesec-deploy's production `compose.yaml`) makes core-api refuse a flag
  key that is empty, shorter than 32 bytes or an example: fewer than 16 different bytes, or bytes
  that count up. The error names the variable, not the value (D-263).
- Rotation: [runbook.md](runbook.md), section 6. `LocalSealer` keeps the sealer key in the
  environment; the Vault sealer it names is not built (D-100).

## Uploads and served files

- A request body is at most 1 MiB (`crates/platform/src/http.rs`); larger is 413. Exceptions,
  listed in `bins/core-api/src/app.rs`: image uploads 2 MiB, feedback about 2.7 MiB (a 2 MiB
  image in base64), CTF attachments 20 MiB.
- **Images** (`POST /api/v1/admin/media`, `POST /api/v1/teach/media`): PNG, JPEG or WebP,
  decided from the file's first bytes, which must match the declared type (else 415); at most
  4000 pixels a side. SVG, GIF and HTML are refused. The picture is never decoded (D-228).
- **Serving images** (`GET /api/v1/media/{id}`, public): the stored type,
  `X-Content-Type-Options: nosniff` and `Content-Security-Policy: default-src 'none'; sandbox`.
- **Screenshots of feedback** (`POST /api/v1/feedback`): the same checks. Personal data, so private:
  only `GET /api/v1/admin/feedback/{id}/screenshot` answers with it, to administrators, with the
  stored type, `private, no-store`, `nosniff` and a sandboxing policy. The bucket refuses anonymous
  requests, also through its public address (`crates/platform/tests/it/objects_live.rs`). Deleting a
  message deletes the image first; if that fails, the message stays and says so (D-297).
- **CTF attachments**: at most 20 per challenge; served only to participants of a started
  event, as `application/octet-stream` with `Content-Disposition: attachment`, `nosniff` and
  `private, no-store` (D-237).
- Texts hold no HTML: blocks are typed JSON and links pass `is_safe_href`
  ([content-model.md](content-model.md)).

## HTTP and webhooks

- A request gets 15 seconds; a panic becomes a 500 problem document; internal errors are logged
  and not sent. `Authorization` and `Cookie` are marked sensitive for logging.
- CORS is off unless `KUBESEC_CORS_ALLOWED_ORIGINS` lists origins.
- **Payment webhooks.** Payme: Basic auth, compared in constant time. Click: the MD5 signature
  its protocol defines, compared in constant time. With billing off (the default) these routes
  do not exist (D-118).
- **Sockets.** The live chat and the lab terminal both need a single-use ticket and check the
  `Origin`.
- **Headers.** Every answer of core-api has `X-Content-Type-Options: nosniff`, `Referrer-Policy:
  no-referrer` and `Content-Security-Policy: default-src 'none'; frame-ancestors 'none'`, errors and
  panics too, unless its handler sets its own (`crates/platform/src/http.rs`, D-266). In production
  the proxy adds HSTS and terminates TLS (kubesec-deploy `production/haproxy/haproxy.cfg`).

## Supply chain

- `unsafe_code = "forbid"` for the whole workspace (`Cargo.toml`).
- `cargo deny` (`deny.toml`): a licence allow-list, `openssl-sys` and `native-tls` banned,
  unknown registries and git sources denied, two advisories ignored with reasons (D-32).
  `cargo audit` beside it. Both run in `make check`, not in CI.
- CI builds the images and refuses to push one with a CRITICAL Trivy finding
  (`.github/workflows/ci.yml`). Actions are pinned by commit SHA.
- The runtime image is distroless, runs as a non-root user and its base is pinned by digest
  (`Dockerfile`).

## Not covered

Known gaps, so that nobody assumes them closed:

- **No tests in CI** (D-225). A push that skips `make check` is caught by nothing.
- **Backups** need a target that the owner sets; until then there are none. Someone who takes over the
  server can delete them, unless the storage keeps versions. A deleted account stays in them for up to
  three months ([backup-restore.md](backup-restore.md), D-285 to D-287).
- **The audit log** is protected by code only, and is never pruned.
- **No general rate limit** in the API (the proxy has some per address), and no malware scan of
  uploads.
- **Three roles do nothing** (`content-editor`, `lab-operator`, `support`).
- **The sealer key is in the environment.** Someone who can read both the database and the
  server's environment can open the sealed secrets.
- **Lab limits are guesses** (D-126), and the production capacity is computed, not load-tested
  (D-226). Linux labs have not run in production: its lab host has no `/dev/kvm` (D-222).
- **Not tested against the real thing:** S3 in the ordinary run (D-228, D-237), the content
  migration on a copy of production (D-240), the search limit behind the proxy (D-246), the live
  providers with real credentials, the Payme and Click points of D-37 to D-39.
- **Images are not signed** and no SBOM is produced.
- **Live lessons:** see "What the code does not do" in [live.md](live.md).
