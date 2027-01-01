FROM --platform=$BUILDPLATFORM debian:bookworm-slim AS codex-cli
ARG TARGETARCH
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
RUN set -eu; \
    case "$TARGETARCH" in \
      amd64) target=x86_64-unknown-linux-musl; checksum=5e71d014a798f154f0bf569f7b3b580b6506ddc3981fadbe8c7947c9bb8ea008; host_checksum=2de8c46ca180946201e04e0ccbdadc595c859b95a4530310ae07b9e6a9636c98 ;; \
      arm64) target=aarch64-unknown-linux-musl; checksum=4ed8e88d543f90fb5d695303f739f3ec50a515cf1d8cf04f6c24e3d5c9b7409c; host_checksum=e8bf862489d767f387807ddfd3b1c2c5fd51ecfba38d9fc432a35c83b92590e8 ;; \
      *) exit 1 ;; \
    esac; \
    curl --fail --location --proto '=https' --tlsv1.2 --retry 3 \
      "https://github.com/openai/codex/releases/download/rust-v0.180.0/codex-${target}.tar.gz" -o /tmp/codex.tar.gz; \
    echo "$checksum  /tmp/codex.tar.gz" | sha256sum -c -; \
    mkdir /out; tar -xzf /tmp/codex.tar.gz -C /out; \
    mv "/out/codex-${target}" /out/codex; chmod 755 /out/codex; \
    curl --fail --location --proto '=https' --tlsv1.2 --retry 3 \
      "https://github.com/openai/codex/releases/download/rust-v0.180.0/codex-code-mode-host-${target}.tar.gz" -o /tmp/codex-host.tar.gz; \
    echo "$host_checksum  /tmp/codex-host.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/codex-host.tar.gz -C /out; \
    mv "/out/codex-code-mode-host-${target}" /out/codex-code-mode-host; chmod 755 /out/codex-code-mode-host; \
    curl --fail --location --proto '=https' --tlsv1.2 --retry 3 \
      https://raw.githubusercontent.com/openai/codex/rust-v0.180.0/LICENSE -o /out/LICENSE

FROM node:22-bookworm-slim AS frontend-build
WORKDIR /src/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build \
    && cp node_modules/@fontsource-variable/cinzel/LICENSE dist/LICENSE-cinzel.txt \
    && cp node_modules/@fontsource-variable/manrope/LICENSE dist/LICENSE-manrope.txt \
    && cp node_modules/@fontsource/dm-mono/LICENSE dist/LICENSE-dm-mono.txt

FROM rust:slim-bookworm AS backend-build
WORKDIR /src
COPY backend/ ./backend/
ARG HUBONE_VERSION=0.0.0-dev
ARG HUBONE_COMMIT=local
ARG HUBONE_OIDC_ISSUER=https://id.backend-feature-account-port-uwtdgv.laravel.cloud
RUN HUBONE_VERSION="${HUBONE_VERSION}" \
    HUBONE_COMMIT="${HUBONE_COMMIT}" \
    HUBONE_OIDC_ISSUER="${HUBONE_OIDC_ISSUER}" \
    cargo build --release --manifest-path backend/Cargo.toml

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libcap2-bin util-linux \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /var/lib/hubone --no-create-home hubone \
    && install -d -o hubone -g hubone -m 0750 /var/lib/hubone \
    && setcap cap_net_bind_service=ep /usr/bin/setpriv
WORKDIR /opt/hubone
COPY --from=codex-cli /out/codex /usr/local/bin/codex
COPY --from=codex-cli /out/codex-code-mode-host /usr/local/bin/codex-code-mode-host
COPY --from=codex-cli /out/LICENSE /usr/share/doc/codex/LICENSE
COPY --from=backend-build --chown=root:root /src/backend/target/release/hubone /usr/local/bin/hubone
COPY --from=frontend-build --chown=root:root /src/frontend/dist ./frontend/dist
ENV HUBONE_DATA_DIR=/var/lib/hubone \
    HUBONE_FRONTEND_DIR=/opt/hubone/frontend/dist
USER 10001:10001
EXPOSE 443/tcp 5353/udp
# Acquire only NET_BIND_SERVICE as UID 10001, preserve it across exec, then
# enable no_new_privs before starting HubOne. Setting it in Compose would
# suppress the file capability before this non-root launcher can acquire it.
ENTRYPOINT ["/usr/bin/setpriv", "--inh-caps=+net_bind_service", "--ambient-caps=+net_bind_service", "--no-new-privs", "/usr/local/bin/hubone"]
CMD ["serve"]
