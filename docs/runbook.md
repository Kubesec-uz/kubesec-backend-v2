# Runbook

How to run, test and migrate kubesec-backend, how to handle parked events and e-mails, how to
rotate keys, how a new installation gets its first administrator, and what to do about the
failures the project has met (section 10). Commands run from the repository root. `make help`
lists every target.

## 1. Run locally

Needs: Rust (version from `rust-toolchain.toml`), Docker or Podman with Compose, `sqlx-cli`,
`cargo-deny`, `cargo-audit`.

```sh
cp .env.example .env    # replace every change-me value; .env is git-ignored
make dev                # infra + migrations + seed, then core-api and worker with cargo
```

| Service | Address |
|---|---|
| core-api | `http://127.0.0.1:8080` (`/healthz`, `/readyz`, `/api/v1/...`) |
| worker probes | `KUBESEC_WORKER_HEALTH_ADDR` (`127.0.0.1:8082` in `.env.example`) |
| Keycloak | `http://127.0.0.1:8081` (realm `kubesec`) |
| Mailpit (e-mails sent in dev) | `http://127.0.0.1:8025` |
| MinIO console | `http://127.0.0.1:9001` |

Smaller steps: `make up` (infrastructure only), `make migrate`, `make seed`, `make run-api`,
`make run-worker`, `make down` (keeps volumes).

`make migrate` (and so `make dev`) applies the modules in the Makefile's `MODULES` list, which
lacks `labs` and `ctf`. Apply all 14 with core-api's own command:

```sh
set -a; . ./.env; set +a; cargo run -p core-api -- migrate
```

To run the two services as containers instead of with cargo:
`docker compose --profile app up --build`. Compose overrides the host addresses from `.env` with the
compose service names (database, Redis, MinIO, Mailpit, Keycloak JWKS).

All five binaries have a `healthcheck` command. It asks the running process on the same host for
`/readyz` and exits with 1 when the answer is not 200. The images have no shell and no HTTP client,
so container healthchecks use this command. The whole product (these services, web, admin, proxy)
runs from the separate `kubesec-deploy` repository.

Optional integrations stay off while their variables are empty:

- **Payments** — off unless `KUBESEC_BILLING_ENABLED=true`: checkout and the provider webhooks
  are then not routed and answer 404 (D-118). On, a provider without its keys answers 503 on its
  webhook, and checkout refuses that provider.
- **SMTP** (`KUBESEC_SMTP_URL`) — no e-mails; in-app notifications still work.
- **S3** (`KUBESEC_S3_BUCKET`) — certificates are not rendered; image uploads, `GET
  /api/v1/media/{id}` and CTF attachments answer 503 `storage-off` (D-228, D-237).
- **Keycloak Admin API** (`KUBESEC_KEYCLOAK_CLIENT_SECRET`) — user management in the admin app
  answers 503.
- **CTF** (`KUBESEC_CTF_FLAG_KEY`) — routes that need the key answer 503 `ctf-off`
  ([ctf.md](ctf.md)). With `KUBESEC_ENV=production` core-api does not start without it (D-263).
- **Live lessons** — YouTube is on when `YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET` and
  `KUBESEC_SEALER_KEY` are set; BigBlueButton when `BBB_URL` and `BBB_SECRET` are set. A provider
  with empty settings is off and the UI hides it; half a pair stops the server at start-up (D-109).
  With neither, no lesson can be planned. `KUBESEC_LIVE_FAKE=true` puts a fake one without video in
  the place of both (development only). Browsers open the chat socket at `KUBESEC_PUBLIC_API_URL`,
  which BigBlueButton also calls back. Live calls to verify with real credentials:
  `docs/providers-notes.md`.

## 2. Test

```sh
make test              # unit + integration; testcontainers start PostgreSQL and Redis, removed afterwards
make test-unit         # no containers
make test-integration
make test-keycloak     # needs `make up`: staff sign-in with a one-time code, real tokens, the Admin API
                       # calls, core-api's admin routes without view-realm, the first administrator
make test-s3           # needs `make up`: the object store against MinIO
make lint              # fmt --check, clippy -D warnings, scripts/check-boundaries.sh
make deny audit
make check             # lint, test, deny, audit: run it before every push (CI runs no tests, D-225)
```

- **Test containers.** The test binaries of a run share one PostgreSQL and one Redis container
  (`kubesec-test-postgres`, `kubesec-test-redis`, data in tmpfs, so no volumes). `make test` and
  `make test-integration` run `scripts/test.sh`: it fails the run if a test database is left and
  then removes both containers with their volumes. After a plain `cargo test`, `make test-clean`
  removes them. Every test drops its own database when its `TestDb` goes away, and the first test
  of each binary drops what an interrupted run left (D-111). `KUBESEC_TEST_KEEP_DB=1` keeps the
  database of a failed test and the containers. To use servers you already have, set
  `KUBESEC_TEST_DATABASE_URL` (an admin URL; every test makes its own database) and
  `KUBESEC_TEST_REDIS_URL`.
- **Podman instead of Docker.** Set `DOCKER_HOST` to the Podman API socket.
- **Offline builds.** Builds use the committed `.sqlx` data (`SQLX_OFFLINE=true` in
  `.cargo/config.toml`), so `cargo build` and `cargo test` do not need a database.
- **One test binary per crate.** A crate with several integration test files keeps them as
  modules of `tests/it/main.rs`. Each test binary links every dependency again, so one binary
  per crate saves link time and disk. Run one module with, for example,
  `cargo test -p billing --test it payme::`.

**Ignored tests.** Tests marked `#[ignore]` need something the ordinary run does not have. The
README's "Test" section lists each group with what it needs and its Makefile target: a live
Keycloak (`make test-keycloak`), MinIO (`make test-s3`), the lab cluster or a lab host
(`make test-labs`, `test-labs-kubevirt`, `test-labs-capacity`, `test-labs-catalogue`), and three
billing tests that describe Payme and Click points to check against the providers. Those three
fail on purpose until someone checks the points (D-37, D-38, D-39).

**Generated files.** A test fails when the first three are stale; a build fails when `.sqlx` is.
CI does not run these tests (D-225), so `make check` is what catches a stale file.

- `api/openapi.json` — `make openapi`.
- `api/events/*.schema.json` — `make event-schemas`.
- `docs/i18n-review-ru.md`, `docs/i18n-review-en.md` — `make i18n-review`.
- `.sqlx/` — `make sqlx-prepare`. Run it after any change to a `query!` macro. It runs
  `make migrate` first, so the note in section 1 applies: for a query on a `labs` or `ctf` table,
  run `core-api migrate` before it.

## 3. Migrations

Every module owns one PostgreSQL schema and keeps its migrations in `crates/<module>/migrations`.
Each module has its own `_sqlx_migrations` table in its own schema.

**Development**

```sh
make migrate                                        # all modules
cd crates/billing && sqlx migrate add <name>        # new migration for one module
```

After a new migration: run `make migrate`, then `make sqlx-prepare` if queries changed, then
`make openapi` if the API changed. Commit the migration together with `.sqlx`.

**Production.** `core-api serve` does not migrate. Run `core-api migrate` before the new API
starts, with the same image and environment as the API (kubesec-deploy's compose files have a
`migrate` service that runs it and exits; a production deploy runs it while the old version still
serves, and starts nothing new when it fails). It applies the pending migrations of every module in
a fixed order (`migrators()` in `bins/core-api/src/app.rs`): accounts, catalog, learning,
assessment, gamification, certificates, billing, community, classroom, live, labs, ctf,
notifications, admin.

The rules:

- Migrations only go forward. Never edit an applied migration: sqlx checks checksums, and the
  migrate run fails.
- Use expand, then contract. Add columns and tables first (nullable or with a default), deploy code
  that writes both forms, and drop the old form in a later release. The old pods keep running
  during a rollout.
- No SQL may name another module's schema. `scripts/check-boundaries.sh` enforces this.

## 4. Outbox: parked events

Modules publish events through `<schema>.outbox`. The worker polls the outbox of accounts,
learning, assessment, certificates, billing, community, classroom, live, labs and ctf
(`producer_schemas()` in `bins/worker/src/lib.rs`). It delivers each event to its consumers. A
failed delivery is retried with backoff. After 10 failed attempts the event is **parked**:
`failed_at` is set, and the error is in `last_error`.

Find parked events (example for billing):

```sql
SELECT id, type, attempts, last_error, created_at
FROM billing.outbox WHERE failed_at IS NOT NULL ORDER BY created_at;
```

Fix the cause first, then requeue the event:

```sql
UPDATE billing.outbox SET failed_at = NULL, attempts = 0, available_at = now()
WHERE id = '<event id>';
```

Requeuing is safe. Every consumer records `(consumer, event_id)` in its module's `inbox` in the
same transaction as its effect, so a consumer that already handled the event skips it.

## 5. E-mail queue

The notifications consumer writes e-mails to `notifications.emails`. The worker's `email-send` job
sends due rows every 15 seconds. After a temporary SMTP error, the job retries with backoff. After
a permanent (5xx) reply, or after 8 attempts, the row gets `failed_at`. The `email-purge` job
deletes sent and failed rows after 30 days.

```sql
SELECT id, to_address, subject, attempts, last_error FROM notifications.emails
WHERE failed_at IS NOT NULL ORDER BY created_at DESC LIMIT 50;
-- after fixing the cause:
UPDATE notifications.emails SET failed_at = NULL, attempts = 0, next_attempt_at = now(),
  last_error = NULL WHERE id = '<id>';
```

## 6. Rotating keys and secrets

All secrets come from the environment. In production they come from the secret store; locally,
from `.env`. None is in the repository. In every procedure below, change the secret at its source
first, then restart the services that read it. For a database password, add the new value first,
so the old pods keep working during the rollout.

### Keycloak signing keys (access tokens)

The API checks tokens against the realm's JWKS. Each key is cached by its `kid`:

- the cache refreshes every `KUBESEC_AUTH_JWKS_TTL_SECS` (default 600);
- a token with an unknown `kid` forces a refresh, at most once every
  `KUBESEC_AUTH_JWKS_MIN_REFRESH_SECS` (default 30).

No restart is needed. To rotate:

1. In the realm's key providers, add a new RSA key provider with a higher priority than the
   current one. Keycloak signs new tokens with it. The API loads it on the first token that names
   its `kid`.
2. Keep the old key enabled but passive. Leave it for at least the access-token lifetime (300 s in
   `realm-kubesec.json`) plus the JWKS TTL. Tokens signed with it then expire normally.
3. Disable the old key, and later remove it.

If a key leaked, disable it at once. Every token signed with it is then refused (401) after the
next JWKS refresh, and users sign in again.

### `kubesec-admin` client secret

The admin frontend uses this secret to sign in through Keycloak; the backend does not read it.

1. Generate a new secret for the `kubesec-admin` client in Keycloak.
2. Update the admin frontend's environment.
3. Restart the admin frontend.

Locally, the value in `.env` only takes effect when the realm is first imported. If the realm
already exists, run `make down`, remove the Keycloak container, and run `make up` again. Keycloak
keeps no volume in compose, so the realm is imported again.

### PostgreSQL passwords

In kubesec-deploy each service has its own role (security.md, "The database"). For one of them: change
its `KUBESEC_DB_*_PASSWORD` in `.env`, then `docker compose up -d`; the job `db-roles` sets it in
PostgreSQL and the service is recreated with it. The superuser `kubesec` and the role `keycloak` read
theirs from `.env` only on a new volume:

1. Set the new password with `ALTER ROLE ... PASSWORD`.
2. Update `POSTGRES_PASSWORD` or `KEYCLOAK_DB_PASSWORD` in `.env`.
3. `docker compose up -d`.

Elsewhere: `ALTER ROLE`, then `KUBESEC_DATABASE_URL` of the service, then a restart. Open connections
stay valid until they close.

### Redis password

1. Update `KUBESEC_REDIS_URL`.
2. If the server supports ACL users, add the new password first (`ACL SETUSER`). Otherwise use
   `CONFIG SET requirepass`.
3. Restart the services.

Redis holds only leaderboards and caches. The worker's `leaderboard-rebuild` job rebuilds the
leaderboards from the points ledger in PostgreSQL.

### Object storage keys

1. Create a new access key for the bucket.
2. Set `KUBESEC_S3_ACCESS_KEY` and `KUBESEC_S3_SECRET_KEY`.
3. Restart core-api and the worker.
4. Delete the old key.

Certificate download links are presigned with the key and are valid for 1 hour
(`DOWNLOAD_URL_TTL`). Links issued before the rotation stop working when the old key is deleted.
Users get a new link from the API.

### Payme key

`KUBESEC_PAYME_KEY` is the cash register key. Payme sends it in the Basic auth header of its
webhook calls. The backend accepts one key only, so the two sides must change together:

1. Generate a new key in the Payme merchant cabinet.
2. Update the secret.
3. Restart core-api.

Between steps 1 and 3, Payme's calls get `-32504` (insufficient privilege). Do the rotation at a
quiet hour. Use `TEST_KEY` only with the sandbox (`https://test.paycom.uz`).

### Click secret key

`KUBESEC_CLICK_SECRET_KEY` is part of every request's `sign_string`. The backend checks one key. As
with Payme: change the key in the Click merchant cabinet, then update the secret and restart
core-api. Requests signed with the old key get error `-1` ("SIGN CHECK FAILED!") in between.

### SMTP credentials

1. Update `KUBESEC_SMTP_URL`.
2. Restart the worker.

E-mails that fail in between with a temporary error are retried. Rows marked failed by a
permanent auth error can be requeued (section 5).

### `KUBESEC_CTF_FLAG_KEY`

The key of every stored flag hash and invite code (D-230) and of the dynamic flags. In kubesec-deploy
`sh scripts/ctf-key.sh rotate` makes the new key on the server and moves the one before it to
`KUBESEC_CTF_FLAG_KEYS_OLD`; elsewhere do the same by hand. Then restart core-api.

- What the keys in that list made stays valid: static flags, invite codes, the flags of running
  instances (D-264). New hashes are made with the new key only.
- After a leak, retire the old key: set every static flag again, issue new invite codes, wait until
  the running instances have ended, empty `KUBESEC_CTF_FLAG_KEYS_OLD` and restart core-api
  (kubesec-deploy `docs/deploy-production.md`, "CTF, pages and uploaded files").

### `KUBESEC_SEALER_KEY`

It cannot be rotated in place: the code reads one key and has no re-seal job. It seals the YouTube
refresh token, the lessons' stream keys and the regex flags of CTF challenges (D-100, D-230). A
sealed text names the key it was sealed with, so after a change the old texts are refused: connect
the YouTube channel again in the admin app and set the regex flags again.

## 7. The first administrator

A new installation has no administrator, and there is no default password. core-api creates the
first one at start (D-116):

In production `scripts/first-run.sh` does steps 1 to 3 (kubesec-deploy `docs/deploy-production.md`).

1. Make sure core-api can use Keycloak's Admin API (`KUBESEC_KEYCLOAK_URL`,
   `KUBESEC_KEYCLOAK_CLIENT_SECRET`), and that the realm can send e-mail (its SMTP settings).
2. Set `KUBESEC_BOOTSTRAP_ADMIN_EMAIL` on core-api to the person's address, and optionally
   `KUBESEC_BOOTSTRAP_ADMIN_NAME` ("First Last").
3. Deploy or restart core-api. Within a few seconds of the start it logs one of these lines:
   - `bootstrap administrator created; the set-password invitation was sent`. The audit log has
     `admin.bootstrap` and `user.invite`, with the nil UUID as the actor.
   - `an administrator exists, nothing to do`.
   - `an account with the e-mail … exists and is not changed`: see below.
4. The person opens the e-mail within 3 days, confirms the address and chooses a password. At the
   first sign-in they set up a one-time-code app, as all staff do.
5. You can remove the variable afterwards. It does nothing while an administrator exists.

Several core-api replicas can start at the same time: only one creates the account. If Keycloak
is not up yet, core-api tries again for about 10 minutes, while it serves requests. A value that is
not an e-mail address stops the start.

When something goes wrong:

- **The address belongs to an account already** (somebody registered it). core-api never changes
  existing accounts. Give that account the `kubesec-admin` role in the Keycloak console, or use
  another address.
- **The invitation failed** (an error in the log, `user.invite` audited `failed`). Fix the realm's
  SMTP settings. Then use "forgot password" on the sign-in page with that address. core-api does
  not send the invitation again, because the administrator exists.
- **The link expired.** Use "forgot password" on the sign-in page.
- **The last line is `gave up`.** Keycloak or the database did not answer for 10 minutes.
  Restart core-api.
- **An `admin.bootstrap` entry stays `pending` with the target `user:new`.** A start stopped while
  it waited for Keycloak. If Keycloak has an account with that address, delete it in the console
  and restart core-api.

## 8. Realm roles added after the realm was imported

Keycloak imports `infra/keycloak/realm-kubesec.json` only when the realm does not exist. A realm
imported before 2026-12-20 lacks the role `moderator` (D-117). Without it, giving the role in the
admin app fails, and nobody but the administrators can hide forum threads. Add it once, either in
the Keycloak console or with `kcadm.sh`:

1. Console: realm `kubesec` → Realm roles → Create role. Name `moderator`, description "Hides any
   forum thread, reply or comment". Save. Then Action → Add associated roles → `staff`.
2. Or `kcadm.sh` on the Keycloak host, after `kcadm.sh config credentials` for an administrator of
   the `master` realm:

   ```sh
   kcadm.sh create roles -r kubesec -s name=moderator \
     -s 'description=Hides any forum thread, reply or comment'
   kcadm.sh add-roles -r kubesec --rname moderator --rolename staff
   ```

`staff` must be in the role, because the sign-in flow asks staff for a one-time code. Check it: a
user with only `moderator` shows `staff` among the effective roles (Users → the user → Role
mapping, without "Hide inherited roles").

## 9. Realm languages added after the realm was imported

Since step 19 the realm offers Uzbek, Russian and English: `supportedLocales` is `["uz", "ru",
"en"]` and `defaultLocale` stays `uz` (D-215). As in section 8, Keycloak imports
`infra/keycloak/realm-kubesec.json` only when the realm does not exist, so a realm imported
before 2026-12-22 still offers Uzbek alone. Its sign-in pages then ignore `ui_locales=ru` and
`ui_locales=en`, show no language switcher, and send every e-mail in Uzbek.

1. Deploy the sign-in theme of step 19 first (the `kubesec-auth-theme.jar` with
   `messages_ru` and `messages_en`). With an older theme, Russian and English pages mix in
   Uzbek texts, and Russian and English e-mails come in the server's stock wording.
2. Change the realm, either in the Keycloak console or with `kcadm.sh`:
   - Console: realm `kubesec` → Realm settings → Localization. Internationalization stays on.
     Supported locales: `uz`, `ru`, `en`. Default locale: `uz`. Save.
   - Or `kcadm.sh` on the Keycloak host, after `kcadm.sh config credentials --server <URL>
     --realm master --user <admin>` (it asks for the password unless `--password` or the
     `KC_CLI_PASSWORD` variable gives it):

     ```sh
     kcadm.sh update realms/kubesec \
       -s internationalizationEnabled=true \
       -s 'supportedLocales=["uz","ru","en"]' \
       -s defaultLocale=uz
     kcadm.sh get realms/kubesec --fields internationalizationEnabled,supportedLocales,defaultLocale
     ```

     `update` reads the realm, merges the `-s` values into it and sends it back, so nothing else
     changes. A `-s` value is read as JSON, which makes the list a list; `uz` is not JSON and
     goes as text.
3. Check: open the site's sign-in in Russian (`/ru/login`). The page is in Russian, and its
   switcher shows "Oʻzbekcha", "Русский", "English". A password reset asked for there arrives
   in Russian.

Keycloak picks a language in this order: the choice on the sign-in page, the user's `locale` attribute, the app's `ui_locales`, the cookie,
`Accept-Language`, then the realm's default. A choice on the page also becomes the user's
`locale` when they sign in. E-mails use the same order, so an account without a `locale`
gets them in the page's language or in Uzbek.

Sources (Keycloak 26.8.2, read 2026-12-22): the Server Administration Guide's Admin CLI chapter,
sections "Authenticating", "Basic operations and resource URIs" and "Realm operations → Updating
a realm" (<https://www.keycloak.org/docs/latest/server_admin/index.html#admin-cli>; source
`docs/documentation/server_admin/topics/admin-cli.adoc` at tag `26.8.2`), and "Enabling
internationalization" with "User locale selection"
(<https://www.keycloak.org/docs/latest/server_admin/index.html#_user_locale_selection>; source
`topics/realms/proc-configuring-internationalization.adoc`).

## 10. When something does not work

Failures this project has met, each with where it was recorded. The stack's own failures
(`make up` in kubesec-deploy) are in that repository's README, and a lab host's in its
`docs/lab-host.md`, both under "When something does not work".

### Containers: `permission denied` on `/var/run/docker.sock`

- **Symptom.** `docker compose`, `make up` or the integration tests cannot reach a container
  engine.
- **Cause.** The Docker daemon refuses this user, or no Docker daemon runs (D-03).
- **Fix.** Use rootless Podman through its Docker-compatible API: start Podman's socket
  (`systemctl --user enable --now podman.socket`, kubesec-deploy README, "Docker or Podman") and
  point `DOCKER_HOST` at it, or give the scripts `DOCKER=podman`. `scripts/test.sh`,
  `make test-clean` and the testcontainers follow `DOCKER_HOST`. Podman's API has no BuildKit:
  build images with `DOCKER_BUILDKIT=0` (kubesec-deploy's Makefile sets it for Podman).

### Image builds: a download fails with a name-resolution error

`[TEKSHIRISH]` The step 21 brief names "DNS in builds" as a failure the project has hit, but no
decision, progress entry or deploy document records its symptom, cause or fix, so none is written
here. What the files do say: the backend `Dockerfile` downloads crates, kubesec-deploy's
`lab-images/k8s/Containerfile` downloads Alpine packages, kubectl and OpenTofu, and a build fails
when one of those hosts cannot be reached. Whoever met the failure should record it here.

### `make up` in kubesec-deploy builds images instead of pulling them

- **Symptom.** An unchanged commit is compiled locally although CI published its image.
- **Cause.** The pull failed: not logged in to `ghcr.io` (the packages are private), or CI has not
  pushed that commit. `scripts/images.sh` then builds (D-196).
- **Fix.** Log in once with a classic personal access token that has only `read:packages`, as
  kubesec-deploy's README says ("Images from CI"). With Podman, pass
  `--authfile ~/.config/containers/auth.json`: without it the login is kept under
  `$XDG_RUNTIME_DIR` and is gone after a reboot. The production server pulls with its own
  `docker login ghcr.io` (kubesec-deploy `docs/deploy-production.md`, "A new server").

### The disk fills up

- **`target/`.** Cargo removes nothing itself; one `target/` here reached 203 GB (PROGRESS.md,
  "Last interruption"). `du -sh target`, then `cargo clean` (everything) or
  `cargo clean -p <package>`. A git worktree with its own `CARGO_TARGET_DIR` holds a second copy:
  delete it with the worktree.
- **Build cache mounts.** The Dockerfiles' `RUN --mount=type=cache` directories live outside the
  images. Podman keeps them in `$TMPDIR/buildah-cache-<uid>` of the process that builds
  (`/var/tmp` by default; measured, D-194). Delete that directory while no build runs, or use
  `podman image prune --build-cache`; the next build starts cold. Docker keeps them in its
  builder's storage.
- **Images.** `scripts/images.sh` in kubesec-deploy keeps the three newest `src-<hash>` tags of
  each image (D-195). Untagged build stages stay until `podman image prune` (or
  `docker image prune`) removes them.

### Lab sessions fail after the lab services ran for days: stale tokens

- **Symptom.** The lab cluster's API server refuses the lab services' requests, and sessions
  no longer start.
- **Cause.** Outside the cluster the three lab services use ServiceAccount tokens that last
  7 days (`LAB_TOKEN_HOURS`, D-170). Nothing renewed them: the laptop's timer is not installed,
  or the machine was off for more than 7 days.
- **Fix.** In kubesec-deploy: `make lab-tokens` (with `LAB_KUBECONFIG=` for a lab host) writes
  new tokens, and running services read them within a minute without a restart.
  `make lab-tokens-timer` renews them daily. In production the server's
  `kubesec-lab-tokens.timer` does this; if the server was off for more than 7 days, run
  `production/scripts/lab-connect.sh` again (kubesec-deploy `docs/deploy-production.md`, "The lab
  host").

### Every k8s lab fails while it starts: `ImagePullBackOff` on `toolbox`

- **Symptom.** The session's `toolbox` pod reports "server gave HTTP response to HTTPS client".
- **Cause.** The lab host's containerd has no `hosts.toml` for the lab images registry
  (`10.96.100.101:5000`), so it tries HTTPS (D-226).
- **Fix.** Add the file on the lab host as kubesec-deploy `docs/lab-host.md` says ("The registry
  mirror"). It needs root there.

### Linux labs or pods fail to start on the laptop: the inotify limit

- **Symptom.** A systemd container does not start (`make test-labs-linux`), or pods fail with
  "too many open files".
- **Cause.** `fs.inotify.max_user_instances` is 128 on this machine and the kind node takes
  most of it (D-147; PROGRESS.md, step 13).
- **Fix.** Stop the lab cluster for that test, or raise the limit as kubesec-deploy's README
  says ("Lab cluster").

### Labs run on the fake driver although a lab host exists

- **Symptom.** Sessions are marked simulated.
- **Cause.** `make up` in kubesec-deploy had no `LAB_KUBECONFIG`, so `compose.lab.yaml` was not
  added; or the lab host's address changed and the kubeconfigs name the old one (PROGRESS.md,
  19d; D-220).
- **Fix.** Set `LAB_KUBECONFIG` in kubesec-deploy's `.env` and run `make lab-cluster`, then
  `make up`.

### CI published no image

- **Symptom.** A deploy stops with "These images cannot be pulled" and "manifest unknown". Nothing on
  the server has changed.
- **Cause.** The commit has no images. `ci.yml` skips a push that changes only Markdown, `docs/`,
  `crates/*/tests/` or `tests.yml`, builds only the last commit of a push, and a newer push to `main`
  stops the build before it. Or the `image` job failed (a smoke test, a CRITICAL Trivy finding).
- **Fix.** Deploy the commit of a green run (kubesec-deploy `docs/deploy-production.md`, "Which
  tags"), or push a `v*` tag, which always builds. Tests do not run there (D-225): run `make check`
  before the push.

### `migrate` says "was previously applied but is missing in the resolved migrations"

- **Symptom.** `core-api migrate` ends with this error; in production a deploy of an older backend
  stops at the migration.
- **Cause.** The database has a migration that this image does not know: the image is older than the
  one that migrated last. sqlx refuses such a database.
- **Fix.** To run the older code on the newer database, do not migrate with it: in production
  `sh scripts/release.sh rollback` keeps the newer image for `migrate` (D-281).

### Data is damaged or the server is lost

- **Symptom.** Rows or files are gone or wrong in production, or the machine does not come back.
- **Fix.** kubesec-deploy `docs/backup.md`, "Restore": `scripts/restore.sh live` over a running platform
  or on a new server. It needs the `.env` that belongs to the data. A single table comes out of a dump
  by hand ([backup-restore.md](backup-restore.md), "By hand").

### An alert of the monitor

- **Symptom.** A message "PROBLEM: …" from production.
- **Fix.** On the server `python3 -I scripts/monitor.py status` shows every check now, and
  `docker compose logs --tail=50 <service>` why. What each check means: kubesec-deploy
  `docs/monitoring.md`.
