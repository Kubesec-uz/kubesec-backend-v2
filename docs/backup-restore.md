# Backup and restore

**Production has scripts for this**, in kubesec-deploy: `scripts/backup.sh` (every night, encrypted, sent off
the server), `scripts/restore.sh drill` and `scripts/restore.sh live`. How to turn them on, what to keep,
how to restore, and the restore that was run with its time: kubesec-deploy `docs/backup.md`. Until a target
is set there, nothing is backed up. The reasons are D-285 to D-287.

This page says what holds state, for whoever changes it, and has the commands for a single part by hand.

## What holds state

For the production setup of kubesec-deploy (`production/compose.yaml`, in `/opt/kubesec` on the
server):

| What | Where | If it is lost |
|---|---|---|
| PostgreSQL, database `kubesec` (owned by the role `kubesec_owner`) | volume `postgres-data` | Everything the platform knows: profiles, content and its revisions, progress, points, orders, classes, labs, CTF, the audit log |
| PostgreSQL, database `keycloak` (same server, role `keycloak`) | volume `postgres-data` | Every account, password hash, one-time-code secret, role, and the realm's settings (SMTP, languages) |
| The bucket `kubesec-certificates` in MinIO | volume `minio-data` | Certificate PDFs (`certificates/`), uploaded images (`media/`), CTF attachments (`ctf/`). Their rows are in PostgreSQL |
| `.env` | `/opt/kubesec/.env`, mode 600 | Every password and key. Two cannot be replaced: without `KUBESEC_SEALER_KEY` the sealed secrets cannot be opened, and without `KUBESEC_CTF_FLAG_KEY` (and `KUBESEC_CTF_FLAG_KEYS_OLD`, if it is set) no stored flag hash or invite code matches ([runbook.md](runbook.md), section 6). The random service labels are also only there |
| `secrets/cloudflare.ini` | `/opt/kubesec/secrets/` | The DNS token for certificate renewal. The owner can make a new one |

Does not need a backup:

- **Redis** (volume `redis-data`): leaderboards are rebuilt from the points ledger by the
  worker's `leaderboard-rebuild` job; the rest is caches, limits and short-lived tickets.
- **TLS certificates** (volume `letsencrypt`): `scripts/certs.sh issue` gets new ones.
- **The lab services' kubeconfigs, tokens and keys** (`/opt/kubesec/lab`):
  `production/scripts/lab-connect.sh` writes them again from the laptop.
- **Lab sessions on the lab host**: they are short-lived by design. The lab images are in the
  lab host's own registry and can be rebuilt (`make lab-images` in kubesec-deploy).
- **Recordings of live lessons**: they are at the provider; the platform stores a URL.

On a developer's machine (`make up` in either repository) the same volumes exist under the
compose project's name. The backend's own `compose.yaml` runs Keycloak in development mode with
no volume: its accounts are gone when the container is removed, and the realm is imported again.

## Rules

- **Back up the two databases and the bucket together.** A row in `catalog.media`,
  `ctf.attachments` or `certificates.certificates` names an object; a database from Monday with
  a bucket from Friday has rows without objects or objects without rows.
- **Keep `.env` with the backup, and apart from it.** A database dump without the sealer key
  and the flag key restores, but the sealed secrets and the flag hashes are useless. A dump and
  the keys in one place give a thief everything.
- **A restore needs the same Keycloak hostname** or the sessions end: the issuer is part of
  every token (kubesec-deploy `docs/deploy-production.md`, "Hostnames").

## When you add something that holds state

- A new schema or table is in the dump by itself. A new **bucket** or a second volume is not: add it to
  kubesec-deploy's `backup.sh` and `restore.sh`.
- A new column that names an **object** belongs in the query of `restore.sh` that looks for rows without
  their file (today `catalog.media`, `ctf.attachments` and `certificates.certificates`).
- Write the object first and its row after it, as the three do now, and never change an object under its
  name: the backup copies the bucket after the database and relies on it.
- Do not rely on an object's content type: a restore guesses it from the name. Keep it in the row.
- A new **key** in `.env` that data is made with belongs in `data_keys` (kubesec-deploy
  `backup-lib.sh`), so that a restore under another key is noticed.

## By hand

For one part, or when the scripts cannot be used. The tools are inside the stack's images. Run from
`/opt/kubesec` on the server. These files are not encrypted: delete them afterwards.

```sh
docker compose exec -T postgres pg_dump -U kubesec -Fc kubesec  > kubesec.dump
docker compose exec -T postgres pg_dump -U kubesec -Fc keycloak > keycloak.dump
```

Look into a dump, or take one table's rows out of it, without touching the database:

```sh
docker compose exec -T postgres sh -c 'cat > /tmp/d && pg_restore --list /tmp/d; rm /tmp/d' < kubesec.dump
docker compose exec -T postgres pg_restore -f - --data-only -n catalog -t lessons < kubesec.dump > lessons.sql
```

Bring a whole database back into the existing one, with everything that writes stopped:

```sh
docker compose stop core-api worker lab-orchestrator lab-checker terminal-gateway keycloak web admin
docker compose up -d db-roles
docker compose exec -T postgres pg_restore -U kubesec -d kubesec --clean --if-exists < kubesec.dump
docker compose up -d
```

- Dumps and restores use the superuser `kubesec`, which no service does. `db-roles` creates the roles
  that a dump names as owners and in its grants (D-261); the last `up` runs it again and so also gives
  a dump from before the roles to `kubesec_owner`.
- `--clean` drops only what the dump has: a table that a newer migration made stays. `restore.sh` loads
  into a new database instead.
- A dump holds the schema as it was. With newer images the `migrate` service adds what is missing at the
  next `up`. Older images refuse a newer database: set `KUBESEC_BACKEND_TAG`, `KUBESEC_FRONTEND_TAG`
  and `KUBESEC_MIGRATE_TAG` to the versions of the dump first (kubesec-deploy
  `docs/deploy-production.md`).

Checked on 2026-12-24 in throw-away containers of these images: dump, drop a table, restore, read it back.
On 2026-12-27 the scripts did the same with a whole stack.

## What is missing

- Point-in-time recovery: what happened after the last backup is lost, up to a day.
- A drill on the production server, with its real amount of data and its time.
