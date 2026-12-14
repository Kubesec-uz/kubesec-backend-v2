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
