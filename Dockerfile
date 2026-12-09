# syntax=docker/dockerfile:1
FROM rust:1.94.0-slim-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock README.md LICENSE ./
COPY src ./src
# Cache mounts keep downloaded crates and compiled dependencies between local
# builds. The binary is copied out because the target mount is not in the layer.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/build/target,sharing=locked \
    cargo build --release --locked --bin sleepapi \
    && cp target/release/sleepapi /usr/local/bin/sleepapi

FROM debian:bookworm-slim AS runtime
LABEL org.opencontainers.image.title="SleepAPI"
LABEL org.opencontainers.image.source="https://github.com/givtaj/sleepapi"
LABEL org.opencontainers.image.description="Configurable HTTP latency and failure simulation API"
LABEL org.opencontainers.image.licenses="MIT"
COPY --from=build /usr/local/bin/sleepapi /usr/local/bin/sleepapi
USER 65532:65532
ENV SLEEPAPI_ADDR=0.0.0.0:3000
EXPOSE 3000
STOPSIGNAL SIGTERM
# The first probes run one second apart (Docker Engine 25 or newer), so
# `depends_on: condition: service_healthy` and CI service containers wait only
# until the server answers.
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s --start-interval=1s --retries=3 \
    CMD ["/usr/local/bin/sleepapi", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/sleepapi"]
