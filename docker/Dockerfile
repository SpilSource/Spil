# syntax=docker/dockerfile:1
FROM --platform=$BUILDPLATFORM node:26-bookworm-slim AS web
WORKDIR /src/web
COPY web/package.json web/pnpm-lock.yaml ./
RUN npm install --global "$(node -p "require('./package.json').packageManager")" \
    && pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm build

FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake pkg-config zlib1g-dev \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY xtask/ xtask/
COPY --from=web /src/web/dist/ web/dist/
# Public verification key only. ARG is in cargo's environment at compile time.
ARG SPIL_UPDATE_PUBLIC_KEY
RUN test "${#SPIL_UPDATE_PUBLIC_KEY}" = 44 \
    && printf '%s' "$SPIL_UPDATE_PUBLIC_KEY" | grep -Eq '^[A-Za-z0-9+/]{42}[AEIMQUYcgkosw048]=$' \
    && cargo build -j 4 --release --locked --features spil-hub/embed-web -p spil-hub -p spil-cli

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates openssh-client zlib1g \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 spil \
    && useradd --uid 10001 --gid spil --home-dir /var/lib/spil --no-create-home --shell /usr/sbin/nologin spil \
    && install -d -m 0700 -o spil -g spil /var/lib/spil /var/lib/spil-config
COPY --from=build /src/target/release/spil-hub /src/target/release/spil /usr/local/bin/
USER spil:spil
WORKDIR /var/lib/spil
VOLUME ["/var/lib/spil", "/var/lib/spil-config"]
ENTRYPOINT ["/usr/local/bin/spil-hub"]
CMD ["--config-dir", "/var/lib/spil-config"]
