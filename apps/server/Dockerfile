# syntax=docker/dockerfile:1.12
# Telpora Self-Hosted Single-Binary Server (`ghcr.io/telpora/server`)
#
# Build from `selfhosted/` root:
#   docker build -f apps/server/Dockerfile -t ghcr.io/telpora/server:v0.1.0-alpha.1 .

ARG NODE_IMAGE=node:22.14-bookworm-slim
ARG RUST_IMAGE=rust:1.99-bookworm
ARG RUNTIME_IMAGE=debian:bookworm-slim

# Stage 1: Build embedded server web panel
FROM ${NODE_IMAGE} AS web
RUN corepack enable && corepack prepare pnpm@12.26.0 --activate
WORKDIR /workspace
COPY package.json pnpm-workspace.yaml pnpm-lock.yaml ./
COPY packages ./packages
COPY apps/server/web/package.json ./apps/server/web/
COPY apps/inspector/package.json ./apps/inspector/
COPY apps/desktop/package.json ./apps/desktop/
RUN --mount=type=cache,id=pnpm-store,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile --filter @telpora/server-web...
COPY apps/server/web ./apps/server/web
RUN pnpm --dir apps/server/web run build

# Stage 2: Build telpora-server Rust binary
FROM ${RUST_IMAGE} AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps/server ./apps/server
COPY apps/cli/Cargo.toml ./apps/cli/Cargo.toml
RUN mkdir -p apps/cli/src && echo 'fn main() {}' > apps/cli/src/main.rs
COPY --from=web /workspace/apps/server/web/dist ./apps/server/web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bin telpora-server \
    && cp /src/target/release/telpora-server /usr/local/bin/telpora-server \
    && strip /usr/local/bin/telpora-server

# Stage 3: Minimal non-root runtime
FROM ${RUNTIME_IMAGE} AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 telpora \
    && useradd --system --uid 10001 --gid telpora --home-dir /data --shell /usr/sbin/nologin telpora \
    && mkdir -p /data \
    && chown -R telpora:telpora /data

COPY --from=builder /usr/local/bin/telpora-server /usr/local/bin/telpora-server
RUN chmod 0555 /usr/local/bin/telpora-server

VOLUME ["/data"]
EXPOSE 80 443 8080

USER telpora:telpora
WORKDIR /data
ENTRYPOINT ["/usr/local/bin/telpora-server"]
