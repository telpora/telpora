# syntax=docker/dockerfile:1.12
# Telpora Self-Hosted Single-Binary Server (`ghcr.io/telpora/server`)
#
# Build from `selfhosted/` root:
#   docker build -f apps/server/Dockerfile --build-arg VERSION=0.0.1 -t ghcr.io/telpora/server:v0.0.1 .

ARG NODE_IMAGE=node:22.14-bookworm-slim
ARG RUST_IMAGE=rust:1.99-bookworm
ARG RUNTIME_IMAGE=debian:bookworm-slim
ARG VERSION=0.0.1

# Stage 1: Build embedded server web panel
FROM ${NODE_IMAGE} AS web
RUN npm install -g pnpm@12.26.0
WORKDIR /workspace
COPY package.json pnpm-workspace.yaml pnpm-lock.yaml ./
COPY packages ./packages
COPY apps/server/web/package.json ./apps/server/web/
COPY apps/inspector/package.json ./apps/inspector/
COPY apps/desktop/package.json ./apps/desktop/
RUN --mount=type=cache,id=pnpm-store,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile
COPY apps/server/web ./apps/server/web
RUN pnpm --dir apps/server/web run build

# Stage 2: Build telpora-server Rust binary
FROM ${RUST_IMAGE} AS builder
ARG VERSION=0.0.1
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps/server ./apps/server
COPY apps/cli/Cargo.toml ./apps/cli/Cargo.toml
RUN mkdir -p apps/cli/src && echo 'fn main() {}' > apps/cli/src/main.rs
COPY --from=web /workspace/apps/server/web/dist ./apps/server/web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    TELPORA_BUILD_VERSION="${VERSION}" cargo build --release --locked --bin telpora-server \
    && cp /src/target/release/telpora-server /usr/local/bin/telpora-server \
    && strip /usr/local/bin/telpora-server

# Stage 3: Minimal non-root runtime
FROM ${RUNTIME_IMAGE} AS runtime
ARG VERSION=0.0.1

LABEL org.opencontainers.image.title="Telpora Server" \
      org.opencontainers.image.description="Single-binary AGPL-3.0 personal tunnel server with embedded SQLite and automatic ACME TLS" \
      org.opencontainers.image.source="https://github.com/telpora/telpora" \
      org.opencontainers.image.url="https://telpora.com" \
      org.opencontainers.image.licenses="AGPL-3.0-only" \
      org.opencontainers.image.version="${VERSION}"

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates tzdata libcap2-bin \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 telpora \
    && useradd --no-create-home --no-log-init --uid 10001 --gid telpora --home-dir /data --shell /usr/sbin/nologin telpora \
    && mkdir -p /data \
    && chown -R telpora:telpora /data

COPY --from=builder /usr/local/bin/telpora-server /usr/local/bin/telpora-server
RUN chmod 0555 /usr/local/bin/telpora-server \
    && setcap 'cap_net_bind_service=+ep' /usr/local/bin/telpora-server

VOLUME ["/data"]
EXPOSE 80 443 8080

USER telpora:telpora
WORKDIR /data
ENTRYPOINT ["/usr/local/bin/telpora-server"]
