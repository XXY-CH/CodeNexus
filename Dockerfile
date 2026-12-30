# Multi-stage production Dockerfile for CodeNexus V2 Online Judge
# Build the services and the optional analysis worker.

FROM public.ecr.aws/docker/library/docker:29-cli AS cli
FROM node:22-alpine AS frontend
WORKDIR /web
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY prototype ./prototype
RUN npm run build

FROM rust:1.90.0-bookworm AS builder
WORKDIR /build

COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
RUN mkdir src && touch src/lib.rs && cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')" && rm src/lib.rs
COPY docs/core-overview.md ./docs/core-overview.md
COPY src ./src
RUN cargo build --workspace --release --locked \
      --bin codenexus-ai \
      --bin codenexus-analysis \
      --bin codenexus-community \
      --bin codenexus-events \
      --bin codenexus-init \
      --bin codenexus-learning \
      --bin codenexus-samples \
      --bin codenexus-status \
      --bin codenexus-teaching \
      --bin codenexus-web \
      --bin codenexus-worker

FROM debian:bookworm-slim AS runtime
COPY --from=cli /usr/local/bin/docker /usr/local/bin/docker
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /build/target/release/codenexus-ai /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-analysis /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-community /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-events /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-init /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-learning /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-samples /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-status /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-teaching /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-web /usr/local/bin/
COPY --from=builder /build/target/release/codenexus-worker /usr/local/bin/

COPY --from=frontend /web/dist/web /app/prototype
COPY LICENSE /app/LICENSE
COPY mcp /app/mcp
COPY docs/openapi.yaml /app/docs/openapi.yaml

ENV CODENEXUS_WEB_STATIC_DIR=/app/prototype
EXPOSE 8080
CMD ["codenexus-web"]
