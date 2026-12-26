# syntax=docker/dockerfile:1

# --- Stage 1: Build Web Client ---
FROM node:22-bookworm-slim AS web-builder
WORKDIR /app/web
# The web app shows the version in Cargo.toml.
COPY Cargo.toml /app/Cargo.toml
RUN corepack enable && corepack prepare pnpm@12.15.0 --activate
COPY web/package.json web/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm build

# --- Stage 2: Build Rust Server ---
# The same version as in rust-toolchain.toml.
FROM rust:1.99.1-bookworm AS rust-builder
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY .sqlx/ ./.sqlx/
COPY vendor/ ./vendor/
COPY crates/ ./crates/
COPY xtask/ ./xtask/
COPY packaging/ ./packaging/
COPY docs/ ./docs/
# The plugin repository's public key is compiled in (plugin_admin.rs).
COPY plugins/signing.pub ./plugins/signing.pub
# Also compiled in: the programs MBL runs for YouTube and SearXNG (addons/).
COPY plugins/ytdlp-extractor/mbl-plugin.toml plugins/ytdlp-extractor/server.py plugins/ytdlp-extractor/programs.json ./plugins/ytdlp-extractor/
COPY plugins/searxng/serve.py plugins/searxng/settings.yml plugins/searxng/programs.json ./plugins/searxng/
COPY --from=web-builder /app/web/dist ./web/dist
ENV SQLX_OFFLINE=true
RUN cargo build --release -p mbl-server

# --- Stage 3: Runtime Environment ---
FROM ubuntu:24.04 AS runtime

LABEL org.opencontainers.image.title="MBL Media Server" \
      org.opencontainers.image.description="Fast, lightweight personal media server for Raspberry Pi 5 and home servers" \
      org.opencontainers.image.authors="MBL Contributors <dev@mbl.media>" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later"

ENV DEBIAN_FRONTEND=noninteractive \
    PUID=1000 \
    PGID=1000 \
    MBL_PATHS__DATA_DIR=/var/lib/mbl \
    MBL_SERVER__BIND=0.0.0.0 \
    MBL_SERVER__PORT=8420

RUN apt-get update && apt-get install -y --no-install-recommends \
    ffmpeg \
    ca-certificates \
    gosu \
    tini \
    tzdata \
    curl \
    && rm -rf /var/lib/apt/lists/*

RUN mkdir -p /var/lib/mbl /etc/mbl /media

COPY packaging/docker/entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod +x /usr/local/bin/entrypoint.sh

COPY --from=rust-builder /app/target/release/mbl-server /usr/bin/mbl-server
RUN chmod 755 /usr/bin/mbl-server

EXPOSE 8420
VOLUME ["/var/lib/mbl", "/etc/mbl", "/media"]

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/entrypoint.sh"]
CMD ["/usr/bin/mbl-server", "--config", "/etc/mbl/mbl.toml"]
