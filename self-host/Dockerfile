FROM golang:1.25-alpine AS build
WORKDIR /src
COPY go.mod main.go Dockerfile compose.yaml .dockerignore transfer.sh README.md LICENSE LICENSE-APACHE NOTICE ./
RUN CGO_ENABLED=0 go build -trimpath -ldflags="-s -w" -o /nutriterm-sync . && \
    mkdir -p /diary/devices && chmod 700 /diary /diary/devices

FROM scratch
COPY --from=build /usr/local/go/LICENSE /licenses/GO-LICENSE
COPY LICENSE LICENSE-APACHE NOTICE /licenses/
COPY --from=build /nutriterm-sync /nutriterm-sync
COPY --from=build --chown=65532:65532 /diary/ /data/
ENV NUTRITERM_SYNC_DATA=/data NUTRITERM_SYNC_LISTEN=:8174
USER 65532:65532
ENTRYPOINT ["/nutriterm-sync"]
CMD ["serve"]
