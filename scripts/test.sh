#!/usr/bin/env bash
# Runs `cargo test` with the given arguments, then checks that no test database was left behind and
# removes the test containers with their volumes (platform::testing starts them; they make none,
# the data is in tmpfs, but `--volumes` also takes any that an engine made).
#
#   scripts/test.sh --workspace --all-features
#
# DOCKER: the container CLI (default `docker`; for Podman, DOCKER_HOST at its socket or
# DOCKER=podman). KUBESEC_TEST_KEEP_DB=1: a failed test keeps its database, and the containers
# stay for a look (`make test-clean` removes them). With KUBESEC_TEST_DATABASE_URL the servers are
# not ours: only the tests run.
set -uo pipefail

DOCKER=${DOCKER:-docker}
CONTAINERS=(kubesec-test-postgres kubesec-test-redis)

if [[ -n ${KUBESEC_TEST_DATABASE_URL:-} ]]; then
  exec cargo test "$@"
fi

exists() { $DOCKER container inspect "$1" >/dev/null 2>&1; }

remove_containers() {
  for container in "${CONTAINERS[@]}"; do
    if exists "$container"; then
      $DOCKER rm --force --volumes "$container" >/dev/null
    fi
  done
}

# Test databases still on the server (each test drops its own: there should be none).
leftover_databases() {
  $DOCKER exec kubesec-test-postgres psql -U postgres -tAc \
    "SELECT count(*) FROM pg_database WHERE datname LIKE 't\_%'"
}

status=1
cleanup() {
  if [[ -n ${KUBESEC_TEST_KEEP_DB:-} && $status -ne 0 ]]; then
    echo "test.sh: KUBESEC_TEST_KEEP_DB is set: the test containers stay (make test-clean)" >&2
    return
  fi
  remove_containers
  echo "test.sh: test containers and their volumes removed" >&2
}

# A container from an interrupted run may have older settings: start from none.
remove_containers
trap cleanup EXIT
trap 'exit 130' INT TERM

cargo test "$@"
status=$?

if exists kubesec-test-postgres; then
  left=$(leftover_databases) || left="?"
  echo "test.sh: test databases left: $left" >&2
  if [[ $status -eq 0 && $left != 0 ]]; then
    echo "test.sh: every test must drop its database (TestDb); failing the run" >&2
    status=1
  fi
fi
exit $status
