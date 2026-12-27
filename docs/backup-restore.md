# Backup and restore

**There is no backup tooling today.** No script, Makefile target, timer or container in
kubesec-backend or kubesec-deploy makes a backup, and nothing tests a restore. kubesec-deploy's
`docs/production.md` only says to back up PostgreSQL and the bucket together. This page says
what holds state and gives the commands the stack's own tools provide. Each command says how far
it was checked.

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
  every token (kubesec-deploy `docs/production.md`, "Hostnames").

## Commands

The commands use tools that are inside the stack's images: `pg_dump`, `pg_restore` and `psql`
18.7 in `postgres:18.7-alpine`, and `mc` in the MinIO image
(`/opt/bitnami/minio-client/bin/mc`).

**Checked on 2026-12-24** in two throw-away containers of exactly these images: dump both
databases, drop a table in each, restore, read the rows back (table ownership by the `keycloak`
role kept); mirror a bucket with objects under `media/` and `ctf/` to a directory, empty the
bucket, mirror back, read an object. **Not checked:** the same through `docker compose exec` on
the production server, with production data sizes, or a restore into a running platform. Run a
restore drill on a copy before relying on any of this.

Run from `/opt/kubesec` on the server.

### PostgreSQL

Back up (custom format, one file per database):

```sh
docker compose exec -T postgres pg_dump -U kubesec -Fc kubesec  > kubesec.dump
docker compose exec -T postgres pg_dump -U kubesec -Fc keycloak > keycloak.dump
```

`pg_dump` takes a consistent snapshot of one database while the platform runs. The two dumps are
two snapshots, moments apart.

Restore into the existing databases. Stop what writes first, so nothing changes rows during
the restore:

```sh
docker compose stop core-api worker lab-orchestrator lab-checker terminal-gateway keycloak web admin
docker compose up -d db-roles
docker compose exec -T postgres pg_restore -U kubesec -d kubesec  --clean --if-exists < kubesec.dump
docker compose exec -T postgres pg_restore -U kubesec -d keycloak --clean --if-exists < keycloak.dump
docker compose up -d
```

- `--clean --if-exists` drops each object before it recreates it.
- Dumps and restores use the superuser `kubesec`, which no service does. `db-roles` creates the
  roles that a dump names as owners and in its grants (D-261); without them `pg_restore` reports
  errors. The last `docker compose up -d` runs it again and so also gives a dump from before the
  roles to `kubesec_owner`.
- On a new server PostgreSQL's first start creates the role and the empty database `keycloak`
  (`postgres/keycloak-database.sh`), so the restore has somewhere to go. The password of the
  role comes from `.env` (`KEYCLOAK_DB_PASSWORD`): restore `.env` first.
- A dump holds the schema as it was. If the images are newer than the dump, the `migrate`
  service applies the missing migrations at the next `docker compose up -d`. If the images are
  older than the dump, pin the matching image with `KUBESEC_IMAGE_TAG` first: migrations only
  go forward.

### The bucket

Inside the MinIO container, `mc` needs an alias once per container:

```sh
docker compose exec -T minio sh -c \
  'mc alias set local http://127.0.0.1:9000 "$MINIO_ROOT_USER" "$MINIO_ROOT_PASSWORD"'
```

Back up to a directory in the container, then copy it out:

```sh
docker compose exec -T minio mc mirror local/kubesec-certificates /tmp/backup
docker compose cp minio:/tmp/backup ./minio-backup       # not checked
```

Restore:

```sh
docker compose cp ./minio-backup minio:/tmp/backup       # not checked
docker compose exec -T minio mc mirror /tmp/backup local/kubesec-certificates
```

`mc mirror` copies what is missing on the target. It does not delete objects the source lacks
unless `--remove` is given, and does not replace a differing object unless `--overwrite` is.

### `.env`

Copy `/opt/kubesec/.env` over SSH to a place only the owner reads. It is the one file that
cannot be regenerated: `scripts/sync-env.sh` would make new random values, which do not match
the data.

## What is missing

- A scheduled backup and a place to keep it off the server.
- A restore that has been run on a copy of production, with its time measured.
- Point-in-time recovery: `pg_dump` gives the moment of the dump, nothing between two dumps.
- A decision on how long backups are kept.
