# syntax=docker/dockerfile:1.29.0@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
FROM rust:slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e

RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates clang cmake lld llvm nasm ninja-build \
    && rm -rf /var/lib/apt/lists/*

ARG RUST_VERSION
RUN rustup toolchain install "$RUST_VERSION" --profile minimal --component clippy,rustfmt,llvm-tools \
        --target x86_64-pc-windows-msvc \
    && rustup default "$RUST_VERSION" \
    && cargo install cargo-xwin --locked --version 0.25.0

ENV XWIN_VERSION=18 \
    XWIN_SDK_VERSION=10.0.28000 \
    XWIN_CRT_VERSION=14.52
# cargo-xwin checks the cached architectures but does not check the versions.
ENV XWIN_CACHE_DIR=/cache/xwin/${XWIN_VERSION}-${XWIN_SDK_VERSION}-${XWIN_CRT_VERSION} \
    XWIN_ACCEPT_LICENSE=true
