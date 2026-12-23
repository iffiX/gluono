# The build machine of the Linux desktop packages: Ubuntu 22.04, the oldest
# system Gluono supports, so the programs start there and on every newer
# one. It holds the web view's development files, the Rust toolchain that
# rust-toolchain.toml names, and the Tauri command line (tauri_cli.sh).
#
#   docker build -f linux.Dockerfile --build-arg RUST_VERSION=<channel> -t <tag> packaging/build
FROM ubuntu:22.04
ARG RUST_VERSION
ARG RUSTUP_VERSION=1.29.4
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        build-essential pkg-config ca-certificates curl file git \
        libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
RUN set -e; \
    : "${RUST_VERSION:?set the build argument RUST_VERSION}"; \
    base="https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/x86_64-unknown-linux-gnu"; \
    cd /tmp; \
    curl -fsSLO "${base}/rustup-init"; \
    echo "$(curl -fsSL "${base}/rustup-init.sha256" | cut -d' ' -f1)  rustup-init" | sha256sum -c -; \
    chmod 755 rustup-init; \
    ./rustup-init -y --no-modify-path --profile minimal --default-toolchain "${RUST_VERSION}"; \
    rm rustup-init; \
    chmod -R a+rX "$RUSTUP_HOME" "$CARGO_HOME"
COPY tauri_cli.sh /usr/local/bin/tauri_cli.sh
RUN tauri_cli.sh && rm -rf "$CARGO_HOME/registry" "$CARGO_HOME/git" && chmod -R a+rX "$CARGO_HOME"
