FROM node:22-bookworm-slim AS renderer
WORKDIR /src/renderer
COPY renderer/package.json renderer/package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY renderer/ ./
COPY desktop/sync.js ../desktop/sync.js
RUN npm run build

FROM rust:1.96-bookworm AS backend
WORKDIR /src
ARG BUILD_JOBS=2
RUN apt-get update && apt-get install -y --no-install-recommends python3 && rustup component add rust-docs
COPY Cargo.lock Cargo.toml LICENSE ./
COPY src/ src/
COPY data/ data/
COPY web/ web/
COPY scripts/package.py scripts/gen_third_party_notices.py scripts/web_notices.py scripts/
COPY self-host/package-linux/build.py self-host/package-linux/
RUN cargo build --manifest-path web/Cargo.toml --locked --release --jobs "${BUILD_JOBS}" \
    && strip web/target/release/nutriterm-web \
    && python3 -B scripts/web_notices.py --output /web-licenses

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=backend /src/web/target/release/nutriterm-web /app/nutriterm-web
COPY --from=renderer --chown=65532:65532 /src/renderer/local-desktop/dist /app/assets
COPY LICENSE LICENSE-APACHE LICENSING.md BUILDING.md CONTRIBUTING.md NOTICE CREDITS.md /app/
COPY --from=backend /web-licenses/ /app/
RUN mkdir -m 700 /data && chown 65532:65532 /data
USER 65532:65532
ENTRYPOINT ["/app/nutriterm-web"]
