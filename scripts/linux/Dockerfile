# An older Linux with every tool pinned, for downloads that run on it and on
# anything newer. run.sh starts it.
FROM buildpack-deps:22.04-curl@sha256:7ffb201b4d17c94f131d020656f5d1fba684a9f9eb3f63d92ebc7ff173d9ea91
ARG UBUNTU=20261220T000000Z RUSTUP=1.29.4 RUST=1.101.0 GO=1.26.12 NODE=22.24.0
RUN set -eu; \
    for suite in jammy jammy-updates jammy-security; do \
        echo "deb https://snapshot.ubuntu.com/ubuntu/$UBUNTU $suite main universe"; \
    done > /etc/apt/sources.list; \
    apt-get update -q; \
    DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends \
        binutils file g++ gcc libc6-dev libgtk-3-dev librsvg2-dev libsoup-3.0-dev \
        libwebkit2gtk-4.1-dev make pkg-config python3.11 xz-utils; \
    ln -s /usr/bin/python3.11 /usr/local/bin/python3; \
    rm -rf /var/lib/apt/lists/*
RUN set -eu; cd /tmp; \
    curl -fsSLO "https://static.rust-lang.org/rustup/archive/$RUSTUP/x86_64-unknown-linux-gnu/rustup-init"; \
    curl -fsSLO "https://go.dev/dl/go$GO.linux-amd64.tar.gz"; \
    curl -fsSLO "https://nodejs.org/dist/v$NODE/node-v$NODE-linux-x64.tar.xz"; \
    { echo "dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13  rustup-init"; \
      echo "625e6b3f7170876645a980a9c5813c1bba8b3182ba2d06f002b8dcbb599b9f1f  go$GO.linux-amd64.tar.gz"; \
      echo "d97f6cf3dcda8aac8401ffc168b0e6b6debb387a10816752e40e4bc88de33fa2  node-v$NODE-linux-x64.tar.xz"; \
    } | sha256sum -c -; \
    chmod +x rustup-init; \
    RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo ./rustup-init -y -q --no-modify-path \
        --profile minimal --component rust-docs --default-toolchain "$RUST"; \
    tar -xzf "go$GO.linux-amd64.tar.gz" -C /opt; \
    tar -xJf "node-v$NODE-linux-x64.tar.xz" -C /usr/local --strip-components=1 --no-same-owner; \
    rm -f rustup-init go*.tar.gz node-*.tar.xz
ENV RUSTUP_HOME=/opt/rustup GOTOOLCHAIN=local \
    PATH=/opt/cargo/bin:/opt/go/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
