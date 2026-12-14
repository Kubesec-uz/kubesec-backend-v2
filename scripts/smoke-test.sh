#!/usr/bin/env bash
# Container smoke test: start PostgreSQL and Redis, run migrations, start the image, check probes.
#   scripts/smoke-test.sh <core-api|worker> <image>
set -euo pipefail
bin="$1"
image="$2"
net="kubesec-smoke-$$"
pg_password="smoke-$(date +%s%N)"
cleanup() {
  docker logs smoke-app 2>&1 | tail -n 50 || true
  docker rm --force smoke-app smoke-pg smoke-redis >/dev/null 2>&1 || true
  docker network rm "$net" >/dev/null 2>&1 || true
}
trap cleanup EXIT
docker network create "$net" >/dev/null
docker run --detach --name smoke-pg --network "$net" -e POSTGRES_PASSWORD="$pg_password" \
  docker.io/library/postgres:18.7-alpine >/dev/null
docker run --detach --name smoke-redis --network "$net" docker.io/library/redis:8.6.10-alpine >/dev/null
for _ in $(seq 1 60); do
  docker exec smoke-pg pg_isready -U postgres >/dev/null 2>&1 && break
  sleep 1
done
db="postgres://postgres:${pg_password}@smoke-pg:5432/postgres"
common=(--network "$net" -e KUBESEC_DATABASE_URL="$db" -e KUBESEC_REDIS_URL=redis://smoke-redis:6379
        -e KUBESEC_AUTH_ISSUER=http://keycloak.invalid/realms/kubesec -e KUBESEC_LOG_FORMAT=json)
if [ "$bin" = "core-api" ]; then
  docker run --rm "${common[@]}" "$image" migrate
  docker run --detach --name smoke-app "${common[@]}" --publish 127.0.0.1:18080:8080 "$image" serve >/dev/null
  url=http://127.0.0.1:18080
else
  # The worker has no migrate command; readiness only needs PostgreSQL and Redis to answer.
  docker run --detach --name smoke-app "${common[@]}" --publish 127.0.0.1:18080:8081 "$image" >/dev/null
  url=http://127.0.0.1:18080
fi
for _ in $(seq 1 60); do
  if curl --silent --fail "$url/readyz" >/dev/null; then
    curl --silent --fail "$url/healthz"
    echo
    echo "smoke test passed: $bin"
    exit 0
  fi
  sleep 1
done
echo "smoke test failed: $bin did not become ready" >&2
exit 1
