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
