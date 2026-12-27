# syntax=docker/dockerfile:1

ARG BUILD_FROM=ghcr.io/home-assistant/base-debian:trixie

# ------------------------------------------------------------------------------
# Stage 1: Build pure-Rust tinyasr-wyoming binary
# ------------------------------------------------------------------------------
FROM rust:1-slim-trixie AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends git ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /usr/src/app

# Note: tinyasr performs runtime SIMD feature dispatch (ARM64 NEON/dotprod/i8mm,
# x86_64 AVX/AVX2/AVX-512), so we do not hardcode -C target-cpu=native.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src && printf 'fn main() {}\n' > src/main.rs \
    && cargo fetch --locked \
    && rm -rf src

COPY src ./src
RUN cargo build --release --locked \
    && strip target/release/tinyasr-wyoming || true

# ------------------------------------------------------------------------------
# Stage 2: Minimal Home Assistant runtime image with s6-overlay + bashio
# ------------------------------------------------------------------------------
FROM ${BUILD_FROM}

COPY --from=builder /usr/src/app/target/release/tinyasr-wyoming /usr/local/bin/tinyasr-wyoming
COPY rootfs /

RUN chmod a+x \
    /usr/local/bin/tinyasr-wyoming \
    /etc/s6-overlay/s6-rc.d/tinyasr/run \
    /etc/s6-overlay/s6-rc.d/tinyasr/finish \
    /etc/s6-overlay/s6-rc.d/discovery/run

HEALTHCHECK --start-period=5m --start-interval=5s --interval=30s \
    CMD /usr/local/bin/tinyasr-wyoming --healthcheck || exit 1

LABEL \
    org.opencontainers.image.title="Home Assistant App: TinyASR" \
    org.opencontainers.image.description="Fast, lightweight offline speech-to-text with Telegram TinyASR (INT4) over the Wyoming protocol" \
    org.opencontainers.image.source="https://github.com/JustACluelessKidAtSchool/TinyASR-HA" \
    org.opencontainers.image.licenses="GPL-3.0-or-later"
