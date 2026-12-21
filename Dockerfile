# syntax=docker/dockerfile:1
# One Dockerfile for the five binaries:
#   docker build --build-arg BIN=core-api -t kubesec-core-api .
#   BIN: core-api, worker, lab-orchestrator, lab-checker, terminal-gateway
#
# The builder stage compiles all five binaries in one cargo run and does not depend on BIN, so the
# second to fifth image take it from the layer cache: building the five images compiles once.
# Cargo's home (registry and git checkouts) and the target directory are cache mounts, kept by the
# builder between builds: a changed line recompiles its crate and the crates that use it (D-194).
# CARGO_PROFILE is `release` for CI and production images (the default) and `fast` for the local
# stack (kubesec-deploy; the profile is in Cargo.toml). The binaries are static musl builds; the
# final image is distroless static (no shell, no package manager) running as the non-root user 65532.
# sqlx queries are checked against the committed .sqlx data (SQLX_OFFLINE), so no database is needed.

FROM docker.io/library/rust:1.100.1-alpine3.25 AS builder
# mold links the binaries (D-194).
RUN apk add --no-cache musl-dev build-base cmake perl mold
WORKDIR /app
# The toolchain's components (rust-toolchain.toml) in a layer of their own: otherwise rustup downloads
# them in every build, and a rebuild needs the network.
COPY rust-toolchain.toml ./
RUN rustup toolchain install --no-self-update
COPY . .
ARG CARGO_PROFILE=release
ENV SQLX_OFFLINE=true \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C link-arg=-fuse-ld=mold"
# One CARGO_HOME for every build, so concurrent builds share Cargo's cache lock (Docker's Rust
# example). The rustup toolchain stays in the image (RUSTUP_HOME).
RUN --mount=type=cache,id=kubesec-cargo-home,target=/var/cache/cargo \
    --mount=type=cache,id=kubesec-backend-target,target=/app/target \
    CARGO_HOME=/var/cache/cargo cargo build --locked --profile "${CARGO_PROFILE}" \
      --bin core-api --bin worker --bin lab-orchestrator --bin lab-checker --bin terminal-gateway \
 && mkdir /out \
 && for bin in core-api worker lab-orchestrator lab-checker terminal-gateway; do \
      cp "target/${CARGO_PROFILE}/${bin}" "/out/${bin}"; \
    done

# gcr.io/distroless/static-debian13:nonroot, pinned by digest (Dependabot updates it).
FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5
ARG BIN=core-api
LABEL org.opencontainers.image.source="https://github.com/Kubesec-uz/kubesec-backend" \
      org.opencontainers.image.title="kubesec-${BIN}"
COPY --from=builder /out/${BIN} /usr/local/bin/service
# Font licenses for the fonts compiled in for certificate PDFs (SIL OFL needs the notice).
COPY licenses/ /usr/share/licenses/kubesec/
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/service"]
