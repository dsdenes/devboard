# The Devboard harness runs as one native binary. The client is embedded at
# compile time, so the build stage needs only the Rust toolchain and the image
# carries no Node, Bun, or npm.
FROM rust:1.88-bookworm@sha256:af306cfa71d987911a781c37b59d7d67d934f49684058f96cf72079c3626bfe0 AS build

WORKDIR /src

COPY rust-toolchain.toml ./
COPY Cargo.toml Cargo.lock ./
COPY crates/devboard/Cargo.toml crates/devboard/Cargo.toml
COPY crates/devboard-contract/Cargo.toml crates/devboard-contract/Cargo.toml
RUN mkdir -p crates/devboard/src crates/devboard-contract/src \
  && printf 'fn main() {}\n' > crates/devboard/src/main.rs \
  && touch crates/devboard/src/lib.rs crates/devboard-contract/src/lib.rs \
  && cargo build --release -p devboard

COPY crates ./crates
COPY omp ./omp
COPY prompts ./prompts
COPY templates ./templates
RUN cargo clean -p devboard --release \
  && cargo build --release -p devboard

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e

# The dashboard runs every git-backed action — a flow checkpoint, a goal
# commit, the commit gate, publish — by spawning `git` by name, so the runtime
# stage ships it. The agent CLI stays the operator's: mount it and name it in
# AGENT_COMMAND (default `omp acp`), because `serve` refuses to start, naming
# the program, when the image cannot resolve an executable it could spawn.
# The container runs as root while the documented `-v "$PWD:/repo"` mount is
# owned by the host user, and git refuses a repository owned by another user, so
# the image trusts the mounted repository; without this every git-backed action
# fails with "dubious ownership".
RUN set -eux; \
  printf '%s\n' \
    'Types: deb' \
    'URIs: http://snapshot.debian.org/archive/debian/20261123T000000Z' \
    'Suites: bookworm bookworm-updates' \
    'Components: main' \
    'Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg' \
    'Check-Valid-Until: no' \
    > /etc/apt/sources.list.d/debian.sources; \
  printf '%s\n' \
    'Types: deb' \
    'URIs: http://snapshot.debian.org/archive/debian-security/20261123T000000Z' \
    'Suites: bookworm-security' \
    'Components: main' \
    'Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg' \
    'Check-Valid-Until: no' \
    > /etc/apt/sources.list.d/debian-security.sources; \
  apt-get update; \
  apt-get install -y --no-install-recommends \
    ca-certificates=20250419~deb12u2 \
    git=1:2.39.5-0+deb12u3; \
  git config --system --add safe.directory '*'; \
  rm -rf /var/lib/apt/lists/*

COPY --from=build /src/target/release/devboard /usr/local/bin/devboard
RUN mkdir -p /data /repo/adrs

ENV HOST=0.0.0.0
ENV PORT=8080
ENV ADRS_DIR=/repo/adrs
ENV STATE_DIR=/data

EXPOSE 8080

ENTRYPOINT ["devboard", "serve"]
