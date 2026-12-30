# Builds the checkout this file belongs to, so build from the repository root:
#   docker build -f docker/Dockerfile -t power2all/torrust-actix .
# (docker/build.bat, docker/build.sh and docker-compose.yml already do.)

FROM rust:1.99-alpine3.24 AS builder
# curl: utoipa-swagger-ui downloads the Swagger UI bundle at build time. No OpenSSL: TLS is rustls.
RUN apk add --no-cache musl-dev curl
WORKDIR /src
COPY . .
RUN cargo build --release --locked

# The runtime image carries only the binary: no toolchain, sources or build tree.
FROM alpine:3.24
# python3 runs the healthcheck (it reads the binds from config.toml with tomllib).
RUN apk add --no-cache python3 && adduser -D -h /app/torrust-actix tracker
WORKDIR /app/torrust-actix
# The programs are root's, so the tracker user cannot rewrite them. Only target/release, where
# init.sh writes config.toml and the tracker its sqlite database, is the tracker's; the path is
# kept from older images so existing mounts of config.toml still work.
COPY --from=builder /src/target/release/torrust-actix /usr/local/bin/torrust-actix
COPY --from=builder /src/target/release/torrust-actix-top /usr/local/bin/torrust-actix-top
COPY docker/init.sh /usr/local/bin/init.sh
COPY docker/healthcheck.py /usr/local/bin/healthcheck
RUN chmod 755 /usr/local/bin/torrust-actix /usr/local/bin/torrust-actix-top /usr/local/bin/init.sh /usr/local/bin/healthcheck \
    && mkdir -p target/release && chown tracker:tracker target/release
USER tracker
EXPOSE 8080/tcp
EXPOSE 6969/tcp
EXPOSE 6969/udp
# The DHT bootstrap node, when a [[dht_server]] block is enabled, and its peer hint (TCP).
EXPOSE 6881/udp
EXPOSE 6881/tcp
CMD ["/usr/local/bin/init.sh"]
HEALTHCHECK CMD /usr/local/bin/healthcheck || exit 1