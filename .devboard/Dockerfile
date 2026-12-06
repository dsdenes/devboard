FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS release

ARG DEVBOARD_VERSION
ARG TARGETARCH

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
    curl=7.88.1-10+deb12u15 \
    jq=1.6-2.1+deb12u3 \
    xz-utils=5.4.1-1+deb12u2; \
  rm -rf /var/lib/apt/lists/*; \
  case "${TARGETARCH:-$(uname -m)}" in \
    amd64|x86_64) target=x86_64-unknown-linux-gnu ;; \
    arm64|aarch64) target=aarch64-unknown-linux-gnu ;; \
    *) printf 'unsupported architecture: %s\n' "${TARGETARCH:-$(uname -m)}" >&2; exit 1 ;; \
  esac; \
  if [ -z "${DEVBOARD_VERSION:-}" ]; then \
    printf 'DEVBOARD_VERSION is required: pass --build-arg DEVBOARD_VERSION=<x.y.z>\n' >&2; \
    exit 1; \
  fi; \
  base="https://github.com/dsdenes/devboard/releases/download/v${DEVBOARD_VERSION}"; \
  curl -fsSL "${base}/devboard-manifest.json" -o /tmp/devboard-manifest.json; \
  url=$(jq -er --arg target "${target}" '.assets[] | select(.target == $target) | .url' /tmp/devboard-manifest.json); \
  digest=$(jq -er --arg target "${target}" '.assets[] | select(.target == $target) | .sha256' /tmp/devboard-manifest.json); \
  curl -fsSL "${url}" -o /tmp/devboard.tar.xz; \
  printf '%s  %s\n' "${digest}" /tmp/devboard.tar.xz | sha256sum -c -; \
  mkdir -p /out; \
  tar -xJf /tmp/devboard.tar.xz -C /out; \
  install -m 0755 "$(find /out -mindepth 1 -maxdepth 2 -type f -name devboard | head -n 1)" /usr/local/bin/devboard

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

COPY --from=release /usr/local/bin/devboard /usr/local/bin/devboard
RUN mkdir -p /data /repo/adrs

ENV HOST=0.0.0.0
ENV PORT=8080
ENV ADRS_DIR=/repo/adrs
ENV STATE_DIR=/data

EXPOSE 8080

ENTRYPOINT ["devboard", "serve"]
