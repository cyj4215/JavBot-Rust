# syntax=docker/dockerfile:1

FROM rust:1.89-bookworm AS builder
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && apt-get clean \
    && rm -rf /var/lib/apt/lists/*

ENV SQLITE_PATH=/app/data/javbot.db \
    CALLBACK_DB_PATH=/app/data/callbacks.json \
    COVER_CACHE_DIR=/app/data/covers \
    HEALTHCHECK_HEARTBEAT=/app/data/heartbeat \
    LOG_LEVEL=INFO

WORKDIR /app
COPY --from=builder /build/target/release/javbot /usr/local/bin/javbot

RUN groupadd -g 10001 javbot \
    && useradd -u 10001 -g javbot -d /app -s /sbin/nologin javbot \
    && mkdir -p /app/data \
    && chown -R javbot:javbot /app

USER javbot
VOLUME ["/app/data"]
HEALTHCHECK --interval=30s --timeout=10s --start-period=30s --retries=3 \
    CMD ["javbot", "healthcheck"]

ENTRYPOINT ["javbot"]
CMD ["serve"]
