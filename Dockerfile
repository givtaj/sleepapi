# syntax=docker/dockerfile:1
# The line above selects the current Dockerfile syntax, so that builders older
# than Docker Engine 25 also accept the health check's --start-interval.
FROM rust:1.94.0-slim-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock README.md LICENSE ./
COPY src ./src
RUN cargo build --release --locked --bin sleepapi

FROM debian:bookworm-slim AS runtime
LABEL org.opencontainers.image.title="SleepAPI"
LABEL org.opencontainers.image.source="https://github.com/givtaj/sleepapi"
LABEL org.opencontainers.image.description="Test how your email or SMS worker handles provider retries and lost acknowledgements, locally. Works with the Resend and Twilio SDKs."
LABEL org.opencontainers.image.licenses="MIT"
COPY --from=build /build/target/release/sleepapi /usr/local/bin/sleepapi
USER 65532:65532
ENV SLEEPAPI_ADDR=0.0.0.0:3000
EXPOSE 3000
STOPSIGNAL SIGTERM
# Docker Engine 25 and newer probe once a second until the server first
# answers, so Compose `service_healthy` and CI service containers do not wait
# for a full interval. Older engines run the first probe after ten seconds.
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s --start-interval=1s --retries=3 \
    CMD ["/usr/local/bin/sleepapi", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/sleepapi"]
