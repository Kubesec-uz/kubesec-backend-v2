#!/usr/bin/env bash
# Container smoke test: start PostgreSQL and Redis, run migrations, start the image, check probes.
#   scripts/smoke-test.sh <bin> <image> [<core-api image>]
# bin: core-api, worker, lab-orchestrator, lab-checker or terminal-gateway. The others than core-api
# have no migrate command: give the core-api image of the same commit, and it migrates first.
set -euo pipefail
bin="$1"
image="$2"
migrate_image="${3:-}"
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
# The address each binary serves its probes on, inside the container.
case "$bin" in
  core-api) port=8080 ;;
  worker) port=8081 ;;
  lab-orchestrator) port=8091 common+=(-e KUBESEC_LAB_ORCHESTRATOR_HEALTH_ADDR=0.0.0.0:8091) ;;
  lab-checker) port=8092 common+=(-e KUBESEC_LAB_CHECKER_HEALTH_ADDR=0.0.0.0:8092) ;;
  terminal-gateway) port=8090 common+=(-e KUBESEC_TERMINAL_ADDR=0.0.0.0:8090) ;;
  *) echo "unknown binary: $bin" >&2; exit 2 ;;
esac
if [ "$bin" = "core-api" ]; then
  docker run --rm "${common[@]}" "$image" migrate
elif [ -n "$migrate_image" ]; then
  docker run --rm "${common[@]}" "$migrate_image" migrate
fi
docker run --detach --name smoke-app "${common[@]}" --publish "127.0.0.1:18080:$port" "$image" >/dev/null
url=http://127.0.0.1:18080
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
