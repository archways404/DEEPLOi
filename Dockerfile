# syntax=docker/dockerfile:1.7
FROM node:24-alpine@sha256:116b800c3754b440ee0aa3ed2f20f5bf3d99a554bfd9adeea09ea8017f6e85f5 AS frontend
WORKDIR /build/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN --mount=type=cache,id=deplj-npm,target=/root/.npm npm ci
COPY frontend/ ./
RUN npm run build

FROM rust:1.96-alpine@sha256:a41f7740f8b45d45795624eec13a8b42263cc700f19f7e4e86e04d3dda08a479 AS backend
RUN apk add --no-cache musl-dev sqlite-dev
WORKDIR /build
COPY Cargo.toml Cargo.lock rustfmt.toml ./
COPY backend/Cargo.toml backend/Cargo.toml
COPY backend/migrations backend/migrations
COPY backend/src backend/src
COPY deploy/full/k3s.service deploy/full/k3s.service
ARG DEPLJ_VERSION
# Shared target caches can hold a DEEPLOi binary from a newer checkout.
RUN --mount=type=cache,id=deplj-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=deplj-cargo-target,target=/build/target,sharing=locked \
    cargo clean --release --package deplj && \
    cargo build --locked --release --package deplj --bin deplj --bin deplj-host-helper && \
    cp /build/target/release/deplj /build/deplj && \
    cp /build/target/release/deplj-host-helper /build/deplj-host-helper

FROM scratch AS full-preview
ADD --checksum=sha256:265b3ee6a3198ef14033c63ef46cbb32370d83795199fb6d1b01f21575eddbda https://github.com/k3s-io/k3s/releases/download/v1.37.2+k3s1/k3s /artifacts/k3s-v1.37.2+k3s1-linux-amd64
ADD --checksum=sha256:08ff1663d3e1aa392785c3d8928a33b296ccb6753037e00b490ce35a9810ec3c https://github.com/k3s-io/k3s/releases/download/v1.37.3+k3s1/k3s /artifacts/upgrades/k3s-v1.37.3+k3s1-linux-amd64
ADD --checksum=sha256:c04487523e7aa7d1493f7808174c899db93d7a9cf57531420cd76b9bd415f8f4 https://dl.k8s.io/release/v1.37.2/bin/linux/amd64/kubectl /bin/kubectl
COPY --from=backend /build/deplj /bin/deplj
COPY --from=backend /build/deplj-host-helper /bin/deplj-host-helper
COPY --from=frontend /build/frontend/dist /frontend/dist
COPY deploy/full/ /deploy/full/

FROM docker:29-cli@sha256:34507eb5069d8be82c95dd3b6987d4250fd5fee49b82e2509b7d7a7030740d6d
LABEL org.opencontainers.image.title="DEEPLOi" \
      org.opencontainers.image.description="Self-hosted Kubernetes and Docker deployment control plane" \
      org.opencontainers.image.licenses="AGPL-3.0-only" \
      org.opencontainers.image.source="https://github.com/archways404/DEEPLOi"
RUN apk add --no-cache age ca-certificates curl docker-cli-compose git jq kubectl rclone tzdata
WORKDIR /opt/deplj
COPY --from=backend /build/deplj /usr/local/bin/deplj
COPY --from=frontend /build/frontend/dist /opt/deplj/frontend/dist
COPY deploy/full/pin-k3s-metrics-server.sh /opt/deplj/bin/
COPY deploy/local-k3s.sh deploy/local-k3s-image deploy/runtime-controller.sh deploy/project-k3s-backups.sh deploy/project-k3s-drill.sh deploy/project-k3s-upgrade.sh deploy/project-k3s-start.sh /opt/deplj/bin/
RUN mkdir -p /var/lib/deplj
ENV DEPLJ_BIND=0.0.0.0:8080 \
    DEPLJ_DATABASE_URL="sqlite:///var/lib/deplj/deplj.db?mode=rwc" \
    DEPLJ_DATA_DIR=/var/lib/deplj \
    DEPLJ_FRONTEND_DIST=/opt/deplj/frontend/dist \
    DEPLJ_SETUP_TOKEN_FILE=/run/secrets/deplj_setup_token \
    DEPLJ_MASTER_KEY_FILE=/run/secrets/deplj_master_key \
    RUST_LOG=deplj=info,tower_http=info
VOLUME ["/var/lib/deplj"]
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 CMD curl --fail http://127.0.0.1:8080/health/ready || exit 1
ENTRYPOINT ["/usr/local/bin/deplj"]
