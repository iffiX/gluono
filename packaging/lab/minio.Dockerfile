# The lab's S3 storage: MinIO built from its last upstream release tag.
#
# MinIO's own images and binaries stopped being served when the project was
# archived (2025), so the lab builds the server from source once and caches
# the image.
ARG MINIO_TAG=RELEASE.2025-10-15T17-29-55Z

FROM golang:1.25-trixie AS build
ARG MINIO_TAG
RUN git clone --depth 1 --branch "${MINIO_TAG}" https://github.com/minio/minio.git /src
WORKDIR /src
RUN CGO_ENABLED=0 go build -tags kqueue -trimpath -o /minio .

# curl makes the bucket and answers the readiness poll, whatever the machines'
# own curl can sign.
FROM debian:trixie-slim
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends curl ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /minio /usr/local/bin/minio
RUN useradd -m -u 1000 minio && mkdir /data && chown minio /data
USER minio
EXPOSE 9000
ENTRYPOINT ["/usr/local/bin/minio", "server", "/data", "--address", ":9000"]
