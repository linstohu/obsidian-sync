# syntax=docker/dockerfile:1

# Console stage ----------------------------------------------------------------
FROM node:26-bookworm-slim AS web
WORKDIR /web
RUN npm install --global pnpm@12.29.0
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm build

# Build stage ------------------------------------------------------------------
FROM rust:1.99-bookworm AS build
WORKDIR /src
# Limit parallel compile jobs on small machines: --build-arg CARGO_BUILD_JOBS=1
ARG CARGO_BUILD_JOBS=default
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS}
# Embeds the crate list in the binary, so that the image SBOM lists the
# Rust dependencies (docs/08 §2.5). Before COPY so the layer stays cached.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo install cargo-auditable --version 0.7.8 --locked
COPY . .
# Embedded into the binary by rust-embed.
COPY --from=web /web/dist web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo auditable build --release --locked -p obsync \
 && install -D -m 0755 target/release/obsync /out/obsync \
 && install -d -m 0700 /out/volumes/data /out/volumes/secrets

# Runtime stage ----------------------------------------------------------------
# No shell, no package manager; runs as uid/gid 65532.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/obsync /usr/local/bin/obsync
# Volume mount points owned by the runtime user, so that named volumes start
# with the right owner and mode.
# (copying the parent keeps the directories' own mode)
COPY --from=build --chown=65532:65532 /out/volumes/ /
ENV OBSYNC_CONFIG=/etc/obsync/config.toml
EXPOSE 8080 8081
ENTRYPOINT ["/usr/local/bin/obsync"]
CMD ["serve"]
