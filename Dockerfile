# syntax=docker/dockerfile:1

# Build stage ------------------------------------------------------------------
FROM rust:1.99-bookworm AS build
WORKDIR /src
# Limit parallel compile jobs on small machines: --build-arg CARGO_BUILD_JOBS=1
ARG CARGO_BUILD_JOBS=default
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS}
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p obsync \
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
