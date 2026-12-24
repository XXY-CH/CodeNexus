# Multi-stage production Dockerfile for CodeNexus V2 Online Judge
# Builds all 5 core Rust binaries into a lean Debian runtime image.

FROM rust:1.86-bookworm AS builder
WORKDIR /build

# Cache dependencies first
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY src ./src
RUN cargo build --release --locked \
      --bin codenexus-init \
      --bin codenexus-status \
      --bin codenexus-web \
      --bin codenexus-worker \
      --bin codenexus-samples

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl docker.io \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /build/target/release/codenexus-init /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-status /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-web /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-worker /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-samples /usr/local/bin/

COPY prototype /app/prototype
COPY LICENSE /app/LICENSE
COPY mcp /app/mcp
COPY docs/openapi.yaml /app/docs/openapi.yaml

ENV CODENEXUS_WEB_STATIC_DIR=/app/prototype
EXPOSE 8080
CMD ["codenexus-web"]
