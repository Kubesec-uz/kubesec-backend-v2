# Step 22: contract

The brief is `STEP22.md`. Part 0 is done: step 21 is merged and reported (PROGRESS.md). This page
fixes what the workers share. Decision numbers are given out in blocks; unused ones stay unused.

| Worker | Part | Repositories | Branch | Decisions |
|---|---|---|---|---|
| A | 1.1, 1.3, 1.4, API headers and upload limits of 1.6 | backend, deploy | `wip/step-22-db` | D-261..269 |
| B | 1.5 | backend, frontend | `wip/step-22-youtube` | D-270..276, D-19.86..88 |
| C | 1.6: web and admin headers, audits, history scan | frontend, deploy | `wip/step-22-headers` | D-19.89..92 |
| D | 1.6: limits at the public proxy; TLS and the proxy's part of 2.2 | deploy | `wip/step-22-edge` | D-277..279 (text to the lead) |

The lead does 1.2, the Trivy scan of the built images, the merges and the real-stack run.
Parts 2 and 3 get their sections here when part 1 is merged.

## Facts at the start

- PostgreSQL's `kubesec` role is `POSTGRES_USER`: the cluster's bootstrap superuser. Every service,
  the migrations and the seed connect as it. `keycloak` is a separate role that owns its database.
- `KUBESEC_LIVE_FAKE` already comes from `.env` in both compose files (true locally, false in
  production); no doc describes a `compose.override.yaml`. A only checks this and adds a test.
- `KUBESEC_CTF_FLAG_KEY` is empty in both `.env.example` files, `sync-env.sh` generates it, and the
  code accepts only 32 bytes. Without it core-api starts and the flag routes answer 503.
- Regex flags already use the `regex` crate with a size limit.
- YouTube: a `public` lesson makes a `public` broadcast today (D-102). A cancelled lesson that was
  never on air is deleted at YouTube (D-103).

## A. Database roles, CTF key

Roles, made by one idempotent script in kubesec-deploy that runs as the superuser before `migrate`
on every `up`, on a new volume and on an existing one:

| Role | Use | Rights |
|---|---|---|
| `kubesec` | administration only: this script, backups | the superuser PostgreSQL was started with; it cannot be demoted (bootstrap role) |
| `kubesec_owner` | `migrate`, `seed` | LOGIN, no superuser/createdb/createrole; owns the product's schemas and everything in them |
| `kubesec_api` | core-api | LOGIN; DML only, on the schemas it uses |
| `kubesec_worker` | worker | the same, on the schemas it uses |
| `kubesec_labs` | lab-orchestrator, lab-checker, terminal-gateway | the same, on the schemas they use |

- "The schemas it uses" is measured from the code, not guessed. Split `kubesec_labs` per service if
  their needs differ.
- No app role may connect to `keycloak`, and `keycloak` may not connect to `kubesec` (REVOKE CONNECT
  from PUBLIC on both).
- Default privileges cover tables that later migrations create.
- On an existing volume the script moves ownership from `kubesec` to `kubesec_owner` without losing
  data (`REASSIGN OWNED` does not work for the bootstrap role).
- Passwords: `KUBESEC_DB_OWNER_PASSWORD`, `KUBESEC_DB_API_PASSWORD`, `KUBESEC_DB_WORKER_PASSWORD`,
  `KUBESEC_DB_LABS_PASSWORD`, `change-me` in both `.env.example` files; `sync-env.sh` generates them.
- Tests: an app role cannot create a role, read the `keycloak` database, or drop a schema or table;
  and every service still works under its role.

CTF key:

- `KUBESEC_ENV=production` (set in the production compose file; anything else or empty is
  development). In production core-api refuses to start when the flag key is empty, a known
  placeholder or shorter than 32 bytes. The error names the variable, never the value.
- `scripts/ctf-key.sh`: makes the key on the server, writes it to the env file (mode 600), prints
  nothing secret, never replaces an existing key without an explicit rotate argument.
- Rotation: a stored hash names the key it was made with, and `KUBESEC_CTF_FLAG_KEYS_OLD` holds
  earlier keys, which still verify. Hashes without a key id (made before this step) keep working.

API: `X-Content-Type-Options`, `Referrer-Policy`, a CSP of `default-src 'none'; frame-ancestors
'none'` on every core-api answer, unless a handler sets its own. A per-user limit on every upload
route. Confirm by test that flag submission and live chat are limited.

## B. YouTube privacy

- `liveBroadcasts.insert` always sends `unlisted`, also for a `public` lesson (replaces D-102).
  Updates never change it to `public`.
- After the insert the privacy is read back from the API. The stream key is stored and handed out
  only when it is `unlisted`; it is read again each time the studio asks for the key.
- Each lesson has its own broadcast and its own non-reusable stream. The channel's default
  broadcast or stream is refused.
- After the end the video becomes `private`. The setting (admin Live page, stored in the database):
  `private` (default) or `unlisted`. A lesson can have its own choice, which wins over the setting
  (owner, 2026-12-27); its teacher sees clearly which one applies and what it means for learners. A cancelled lesson that never went on air is still deleted
  (D-103); if deleting fails, it is made private.
- The change runs in the worker with retries and backoff, writes to the audit log, and shows an
  error in the admin app when it gives up, with a way to try again.
- A private video does not play in our page: a lesson whose video is private must not offer a
  recording that cannot be watched.
- "Hide on YouTube": for administrators and for the lesson's own teacher, nobody else. When the
  lesson is live the first call answers 409 with a code; the UI warns, and the second call confirms.
- Studio and admin show the current privacy as read from the API, and say so when it cannot be read.
- Tests use a stubbed YouTube. No call to Google.

## C. Headers and audits

- web and admin: CSP, HSTS (only over https), `X-Content-Type-Options`, `frame-ancestors`,
  `Referrer-Policy`. The CSP must allow what the pages really use (YouTube player, BigBlueButton,
  HLS, the terminal and chat sockets, signed certificate links), with hosts read at run time. No
  `unsafe-eval` in production; `unsafe-inline` for scripts only with a measured reason.
- `pnpm audit --prod`, `cargo audit`, `cargo deny`, Gitleaks over the full history of the three
  repositories, Trivy on the third-party images of both compose files. Findings are fixed, or
  listed with the fixed version and the reason. A secret found in history is reported by commit and
  path, never printed.

## D. The public proxy

The owner's decisions of 2026-12-27: HAProxy stays (the brief's "Caddy" is withdrawn), Watchtower
goes, a deploy names pinned tags, and the per-address limits are HAProxy's.

- Stick tables per client address for sign-up, password reset, sign-in, flag submission and uploads.
  Each limit's paths are taken from what a browser really sends (Keycloak's form posts, the web
  app's Server Actions and route handlers), and each is low enough to matter and high enough for a
  classroom behind one address. Refusals are 429 with `Retry-After`.
- They come on top of the per-user limits in core-api and Keycloak's brute-force protection.
- TLS: certbot issues and renews by itself with a reload hook; HTTP goes to HTTPS; HSTS has one
  source and one value; Mozilla's intermediate profile. The docs say how to check the expiry.
- The configuration is validated in CI with `haproxy -c`, in the image and digest that production
  runs.
- Partner networks (owner, 2026-12-27): a list of address ranges, IPv4 and IPv6, kept on the server
  and empty in the repository, gets higher per-address limits. It never lifts a limit completely and
  never touches the per-account limits.

## Limits per account

Owner, 2026-12-27: sign-in, flag submission and uploads are also limited per account, whatever the
address. Flag submission and uploads: core-api, per user (A). Sign-in: per account name, on top of
Keycloak's brute-force protection where that leaves a gap, without letting a stranger lock an owner
out for long (D). Both kinds are described in one table in kubesec-deploy's `docs/production.md` (D)
and in `docs/security.md` here (A).

# Part 2: release readiness

| Worker | Items | Repositories | Branch | Decisions |
|---|---|---|---|---|
| E | 2.1, 2.2, 2.5, 2.6, 2.7, 2.8 | deploy, CI files of backend and frontend | `wip/step-22-release` | D-280..284 |
| F | 2.3, 2.4 | deploy, backend docs | `wip/step-22-backup` | D-285..288 |

Everything is prepared here and run by the owner. Nobody connects to the server, to GitHub or to an
outside service. `wip/production` was the branch that held `production/`; it was merged into `main`
(fast-forward, nothing lost) and is not needed any more.

## E. Deploying

- One way to deploy, one document: `docs/deploy-production.md` replaces `docs/production.md` (links
  are updated in all three repositories).
- Images are named by commit. Two variables, `KUBESEC_BACKEND_TAG` and `KUBESEC_FRONTEND_TAG`, each a
  full commit SHA or a `v*` tag. `main`, `latest` and an empty value are refused before anything
  changes. CI pushes every image under its commit's SHA. Watchtower goes; the server changes only
  when the owner deploys. The tags that ran before are kept on the server for a rollback.
- An existing server has `KUBESEC_IMAGE_TAG=main` and a running Watchtower: the first deploy after
  this moves it over, removes Watchtower's container, and loses no data.
- Mailpit leaves the production compose file. SMTP settings are required, with placeholders in
  `.env.example`; `scripts/smtp.sh` stays the way to set them.
- Every service has memory and CPU limits, a restart policy, a healthcheck and log rotation. Limits
  come from a measurement or say that they are an estimate.
- `scripts/first-run.sh`: names each missing or placeholder secret (never a value), generates what can
  be generated, prepares the first administrator's invitation, runs the migrations, prints the next
  steps. A second run changes nothing.
- `scripts/smoke.sh <domain>`: home in uz, ru and en, sign-up, sign-in, one Kubernetes lab if the lab
  cluster answers, the admin sign-in page, API health. Exit code 1 on any failure; what was skipped is
  named. It cleans up the account it makes, or says exactly what it left. It must also work while the
  beta switch of part 3 has closed sign-up.
- `docs/release-checklist.md`: every step in order with a checkbox, rollback, and contacts as
  placeholders for the owner to fill in.

## F. Backups and monitoring

- Every night: both databases, the MinIO bucket and an export of the Keycloak realm; encrypted before
  they leave the server; the target is a setting; a retention policy. The databases and the bucket
  belong to one moment as closely as the tools allow, and the difference is written down.
- `.env` and the encryption key are not in the backup. The document says plainly that without them it
  cannot be used, and where the owner should keep them.
- A restore script, and a restore that was really run on a local stack into empty volumes, with a
  check that data, accounts, one-time codes and files are back, and the time it took.
- A backup that fails, or that is too old, raises an alert.
- Monitoring stays small: health endpoints, an uptime check, disk, CPU and memory, the rate of server
  errors, the certificate's expiry (`scripts/certs.sh check`) and the age of the backup. Alerts go to a
  destination that the owner sets (placeholder). An alert has been seen to arrive at a local stub.

# Part 3: beta

| Worker | Item | Repositories | Branch | Decisions |
|---|---|---|---|---|
| G | the invite-only switch and its codes | backend, frontend, deploy | `wip/step-22-beta` | D-289..293, D-19.93..95 |
| H | the feedback button | backend, frontend | `wip/step-22-feedback` | D-294..297, D-19.96..98 |

## G. Invite-only beta

Accounts are made in one place today, Keycloak's registration form; the realm has no outside
identity provider. A form of ours in front of it could be walked around, so while the beta is on:

- Keycloak's own registration is closed (`registrationAllowed: false`), and the web app's
  `/register` is a form of ours: invite code, name, e-mail, language. core-api checks the code and
  creates the account as it does for an invited user (no password; the e-mail with the link confirms
  the address and sets it).
- As a second lock, core-api refuses to make a profile for a new account that no code, administrator
  or bootstrap made while the beta is on. Accounts that exist when the beta starts keep working.
- The switch is `KUBESEC_BETA_INVITE_ONLY` (core-api and web) and the realm setting. One script in
  kubesec-deploy changes both, on the laptop and on the server, and says what it did. core-api gets no
  new right in Keycloak for this.
- Codes: administrators create them with a number of uses, an expiry and a note, see who used them,
  and revoke them. A code is stored as a keyed or otherwise unguessable hash if that costs nothing in
  use, and shown once; if it must stay readable for the administrator, a decision says why.
- Uses are counted correctly under concurrent sign-ups, and a use is given back when creating the
  account fails. A wrong, used-up, expired or revoked code gets one answer. The form does not tell
  whether an address has an account. Tries are limited per address of the visitor and in total.
- Everything in uz, ru and en, the e-mail's language included. Audited.

## H. Feedback

- A small button on the web app's pages opens a dialog: text, the page's address (shown, sent by
  itself), an optional screenshot the person attaches. Signed-out visitors can send it too, within
  tight limits.
- The page's address is kept without its query string and fragment. No token, code or key is stored.
- A screenshot is an image like the others (same size and type checks), but private: only
  administrators can load it, through core-api. It never gets a public address.
- Administrators see a list with filters, open one, mark it done or reopen it, and delete it with its
  image. Texts are shown as plain text.
- Limits per account, and for signed-out visitors per address and in total. HAProxy's upload limit
  already counts the request.
- The button does not cover what people work with (lab terminal, exam, the players) and is not on
  those pages if it would.
