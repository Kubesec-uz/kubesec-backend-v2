# syntax=docker/dockerfile:1
# One Dockerfile for both binaries:
#   docker build --build-arg BIN=core-api -t kubesec-core-api .
#   docker build --build-arg BIN=worker   -t kubesec-worker .
#
# Stages: cargo-chef caches dependency builds; the binary is a static musl build; the final image is
# distroless static (no shell, no package manager) running as the non-root user 65532.
# sqlx queries are checked against the committed .sqlx data (SQLX_OFFLINE), so no database is needed.

FROM docker.io/library/rust:1.100.1-alpine3.25 AS chef
RUN apk add --no-cache musl-dev build-base cmake perl
RUN cargo install --locked cargo-chef --version 0.1.78
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
ARG BIN=core-api
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json --bin "${BIN}"
COPY . .
ENV SQLX_OFFLINE=true
RUN cargo build --release --locked --bin "${BIN}" \
 && cp "target/release/${BIN}" /app/service

# gcr.io/distroless/static-debian13:nonroot, pinned by digest (Dependabot updates it).
FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5
ARG BIN=core-api
LABEL org.opencontainers.image.source="https://github.com/Kubesec-uz/kubesec-backend" \
      org.opencontainers.image.title="kubesec-${BIN}"
COPY --from=builder /app/service /usr/local/bin/service
# Font licenses for the fonts compiled in for certificate PDFs (SIL OFL needs the notice).
COPY licenses/ /usr/share/licenses/kubesec/
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/service"]
