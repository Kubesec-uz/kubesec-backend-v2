# kubesec-backend developer commands. `make help` lists them.
# Needs: Rust (rust-toolchain.toml), Docker or Podman with compose, sqlx-cli, cargo-deny, cargo-audit.

SHELL := /bin/bash
.SHELLFLAGS := -eu -o pipefail -c
CARGO ?= cargo
COMPOSE ?= docker compose
# Container CLI of the test scripts (Podman: DOCKER_HOST at its socket, or DOCKER=podman).
DOCKER ?= docker
export DOCKER
# Loads .env (git-ignored) into the environment of a recipe line.
LOAD_ENV := set -a; [ -f .env ] && . ./.env; set +a;
# In the order of `core-api migrate` (bins/core-api/src/app.rs, `migrators`).
MODULES := accounts catalog learning assessment gamification certificates billing community classroom live labs ctf notifications feedback admin
INFRA := postgres redis minio keycloak mailpit

.PHONY: help
help: ## List targets
	@grep -hE '^[a-z0-9-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-18s %s\n", $$1, $$2}'

.env:
	@echo "Create .env first: cp .env.example .env and replace every change-me value." >&2; exit 1

.PHONY: up
up: .env ## Start PostgreSQL, Redis, MinIO, Keycloak, Mailpit
	$(COMPOSE) up -d --wait $(INFRA)

.PHONY: down
down: ## Stop the stack (volumes are kept)
	$(COMPOSE) down

.PHONY: migrate
migrate: .env ## Run every module's migrations (sqlx-cli; same files as `core-api migrate`)
	@$(LOAD_ENV) for m in $(MODULES); do \
	  if [ -d crates/$$m/migrations ]; then (cd crates/$$m && sqlx migrate run --database-url "$$KUBESEC_DATABASE_URL"); fi; \
	done

.PHONY: seed
seed: .env ## Load neutral placeholder seed data (seed/dev.sql)
	$(COMPOSE) exec -T postgres psql -U kubesec -d kubesec -v ON_ERROR_STOP=1 < seed/dev.sql

.PHONY: dev
dev: up migrate seed ## Start everything: infra, migrations, seed, core-api and worker
	@$(LOAD_ENV) trap 'kill 0' EXIT; $(CARGO) run -p worker & $(CARGO) run -p core-api

.PHONY: run-api
run-api: .env ## Run core-api against the compose stack
	@$(LOAD_ENV) $(CARGO) run -p core-api

.PHONY: run-worker
run-worker: .env ## Run worker against the compose stack
	@$(LOAD_ENV) $(CARGO) run -p worker

.PHONY: fmt
fmt: ## Format the code
	$(CARGO) fmt --all

.PHONY: lint
lint: ## fmt --check, clippy -D warnings, module boundaries
	$(CARGO) fmt --all --check
	$(CARGO) clippy --workspace --all-targets --all-features -- -D warnings
	scripts/check-boundaries.sh

.PHONY: test
test: ## All tests; the test containers and their volumes are removed afterwards
	scripts/test.sh --workspace --all-features

.PHONY: test-unit
test-unit: ## Unit tests only (no containers)
	$(CARGO) test --workspace --all-features --lib --bins

.PHONY: test-integration
test-integration: ## Integration tests only (testcontainers: PostgreSQL, Redis; removed afterwards)
	scripts/test.sh --workspace --all-features --test '*'

.PHONY: test-keycloak
test-keycloak: .env ## Staff sign-in, real tokens, core-api's Admin API calls without view-realm, the bootstrap admin (needs `make up`)
	@$(LOAD_ENV) $(CARGO) test -p platform --test it keycloak_live:: -- --ignored
	@$(LOAD_ENV) $(CARGO) test -p accounts --lib real_keycloak -- --ignored
	@$(LOAD_ENV) scripts/test.sh -p core-api --test it e2e::admin_routes_work_without_view_realm -- --ignored
	@$(LOAD_ENV) scripts/test.sh -p core-api --test it e2e::bootstrap_admin_against_keycloak -- --ignored
	@$(LOAD_ENV) scripts/test.sh -p core-api --test it e2e::sign_up_with_a_code_against_keycloak -- --ignored

.PHONY: test-s3
test-s3: .env ## The object store of uploaded images against MinIO (needs `make up`)
	@$(LOAD_ENV) $(CARGO) test -p platform --test it objects_live:: -- --ignored

# The development lab cluster: kubesec-deploy's `make lab-cluster` writes its kubeconfigs here.
LAB_CLUSTER ?= $(abspath ../.work/lab-cluster)
LABS_REGISTRY ?= 10.96.100.100:5000
# A separate lab host (D-166; kubesec-deploy docs/lab-host.md): there,
# `make lab-cluster LAB_KUBECONFIG=<the host's admin kubeconfig>` writes each service's kubeconfig
# and the SSH keys here. Each driver uses its own service's identity, as in production.
LAB_REMOTE ?= $(abspath ../.work/lab-remote)

# make test-labs LAB_KUBECONFIG=<the host's admin kubeconfig>: the k8s and vcluster suites on that
# lab host instead of the local kind cluster (D-171).
LAB_KUBECONFIG ?=
ifneq ($(LAB_KUBECONFIG),)
LAB_ADMIN_KUBECONFIG = $(abspath $(LAB_KUBECONFIG))
LAB_ORCHESTRATOR_KUBECONFIG = $(LAB_REMOTE)/lab-orchestrator/kubeconfig
else
LAB_ADMIN_KUBECONFIG = $(LAB_CLUSTER)/kubeconfig
LAB_ORCHESTRATOR_KUBECONFIG = $(LAB_CLUSTER)/lab-orchestrator/kubeconfig
endif

# One target per suite, so that `make -k test-labs` runs all three even when one fails.
.PHONY: test-labs test-labs-k8s test-labs-linux test-labs-vcluster
test-labs: test-labs-k8s test-labs-linux test-labs-vcluster ## The labs on the development lab cluster, or on a lab host with LAB_KUBECONFIG=... (kubesec-deploy: make lab-cluster; podman for the linux lab)

test-labs-k8s:
	KUBESEC_LAB_KUBECONFIG=$(LAB_ADMIN_KUBECONFIG) KUBESEC_LABS_REGISTRY=$(LABS_REGISTRY) \
	  $(CARGO) test -p lab-checker --test real -- --ignored --nocapture --test-threads 1

test-labs-linux:
	$(CARGO) test -p lab-checker --test real_linux -- --ignored --nocapture

test-labs-vcluster:
	KUBESEC_LAB_KUBECONFIG=$(LAB_ADMIN_KUBECONFIG) \
	KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG=$(LAB_ORCHESTRATOR_KUBECONFIG) KUBESEC_LABS_REGISTRY=$(LABS_REGISTRY) \
	  $(CARGO) test -p lab-drivers --test vcluster_real -- --ignored --nocapture --test-threads 1

# The KubeVirt driver on the lab host.
LAB_REMOTE_ENV = \
	KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG=$(LAB_REMOTE)/lab-orchestrator/kubeconfig \
	KUBESEC_LAB_CHECKER_KUBECONFIG=$(LAB_REMOTE)/lab-checker/kubeconfig \
	KUBESEC_LAB_GATEWAY_KUBECONFIG=$(LAB_REMOTE)/terminal-gateway/kubeconfig \
	KUBESEC_LABS_LINUX_CHECKER_KEY=$(LAB_REMOTE)/keys/lab-checker \
	KUBESEC_LABS_LINUX_LEARNER_KEY=$(LAB_REMOTE)/keys/lab-learner \
	KUBESEC_LABS_LINUX_LEARNER_PUBLIC_KEY=$(LAB_REMOTE)/keys/lab-learner.pub

.PHONY: test-labs-kubevirt
test-labs-kubevirt: ## The KubeVirt driver and the linux seed lab on the remote lab host (kubesec-deploy: make lab-cluster LAB_KUBECONFIG=...)
	$(LAB_REMOTE_ENV) $(CARGO) test -p lab-drivers --test kubevirt_real -- --ignored --nocapture --test-threads 1
	$(LAB_REMOTE_ENV) $(CARGO) test -p lab-checker --test real_kubevirt -- --ignored --nocapture --test-threads 1

# KUBESEC_CAPACITY_STEPS (default 1,2,4,6) and KUBESEC_CAPACITY_MIX (<k8s>:<linux>, default 2:2) pass
# through; CAPACITY_TEST picks one test (k8s_environments_at_once, linux_machines_at_once,
# both_kinds_at_once). The drivers' own limits are lifted so that the host is what gives.
CAPACITY_TEST ?=
.PHONY: test-labs-capacity
test-labs-capacity: ## How many labs the lab host runs at once before provisioning slows down (LAB_KUBECONFIG=...; minutes per round)
	@test -n "$(LAB_KUBECONFIG)" || { echo "LAB_KUBECONFIG=<the lab host's admin kubeconfig> is required"; exit 2; }
	$(LAB_REMOTE_ENV) KUBESEC_LAB_KUBECONFIG=$(LAB_ADMIN_KUBECONFIG) KUBESEC_LABS_REGISTRY=$(LABS_REGISTRY) \
	KUBESEC_LABS_K8S_CAPACITY=99 KUBESEC_LABS_LINUX_CAPACITY=99 \
	  $(CARGO) test -p lab-drivers --test capacity_real -- --ignored --nocapture --test-threads 1 $(CAPACITY_TEST)

# The lab catalogue end to end (D-181): every lab with a spec in bins/lab-checker/tests/catalogue/,
# solved two ways and once wrongly, each in a fresh session. CATALOGUE=id,id picks labs;
# CATALOGUE_SESSIONS (default 3) sessions run at once; CATALOGUE_REPORT=<file> writes a TSV.
# LAB_SHELL_IMAGE: the track image by digest (default: kubesec-deploy's lab-images/images.lock). Stop any
# lab-orchestrator using the same host first: its reaper removes environments it does not hold.
LAB_SHELL_IMAGE ?= $(shell awk '$$1 == "k8s" {print $$2}' ../kubesec-deploy/lab-images/images.lock 2>/dev/null)
.PHONY: test-labs-catalogue
test-labs-catalogue: ## The catalogue's labs end to end on the lab host (LAB_KUBECONFIG=... LAB_SHELL_IMAGE=...)
	@test -n "$(LAB_KUBECONFIG)" || { echo "LAB_KUBECONFIG=<the lab host's admin kubeconfig> is required"; exit 2; }
	@test -n "$(LAB_SHELL_IMAGE)" || { echo "LAB_SHELL_IMAGE=<the k8s track image by digest> is required"; exit 2; }
	$(LAB_REMOTE_ENV) KUBESEC_LAB_KUBECONFIG=$(LAB_ADMIN_KUBECONFIG) KUBESEC_LABS_REGISTRY=$(LABS_REGISTRY) \
	KUBESEC_LABS_SHELL_IMAGE=$(LAB_SHELL_IMAGE) KUBESEC_LABS_K8S_CAPACITY=99 \
	  $(CARGO) test -p lab-checker --test catalogue_real -- --ignored --nocapture --test-threads 1

.PHONY: test-clean
test-clean: ## Remove the test containers and their volumes (after a plain `cargo test`)
	-$(DOCKER) rm --force --volumes kubesec-test-postgres kubesec-test-redis

.PHONY: openapi
openapi: ## Regenerate api/openapi.json
	UPDATE_OPENAPI=1 $(CARGO) test -p core-api --test it openapi::committed_openapi_is_current

.PHONY: i18n-review
i18n-review: ## Regenerate docs/i18n-review-{ru,en}.md (the backend's texts for proofreaders)
	UPDATE_I18N_REVIEW=1 $(CARGO) test -p core-api --test it i18n::committed_review_files_are_current

.PHONY: event-schemas
event-schemas: ## Regenerate api/events/*.schema.json (event contracts)
	UPDATE_EVENT_SCHEMAS=1 $(CARGO) test -p worker --test it event_schemas::committed_event_schemas_are_current

.PHONY: sqlx-prepare
sqlx-prepare: migrate ## Refresh .sqlx query data from the compose database
	@$(LOAD_ENV) $(CARGO) sqlx prepare --workspace --database-url "$$KUBESEC_DATABASE_URL" -- --all-targets --all-features

.PHONY: deny
deny: ## cargo deny (licenses, bans, advisories, sources)
	$(CARGO) deny check

.PHONY: audit
audit: ## cargo audit (RustSec)
	$(CARGO) audit

.PHONY: images
images: ## Build the five container images, one at a time
	for bin in core-api worker lab-orchestrator lab-checker terminal-gateway; do \
	  docker build --build-arg BIN=$$bin -t kubesec-$$bin:dev . || exit 1; \
	done

.PHONY: check
check: lint test deny audit ## Everything to run before a push (CI runs no tests; D-225)
