FROM --platform=linux/arm/v7 debian:bookworm

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        clang \
        curl \
        file \
        libclang-dev \
        libgtk-4-dev \
        libwebkitgtk-6.0-dev \
        openjdk-17-jdk-headless \
        perl \
        pkg-config \
        python3 \
    && rm -rf /var/lib/apt/lists/*

ARG RUST_VERSION=stable
RUN curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs \
    | sh -s -- -y --profile minimal --default-toolchain "$RUST_VERSION" \
    && "$HOME/.cargo/bin/rustup" target add armv7-unknown-linux-gnueabihf

ENV PATH="/usr/local/cargo/bin:/usr/local/rustup/bin:${PATH}"
ENV RUSTUP_HOME=/usr/local/rustup
ENV CARGO_HOME=/usr/local/cargo
