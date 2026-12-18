FROM rust:1.100-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY public/ public/
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/* \
    && groupadd -g 10001 signdoc && useradd --no-log-init -u 10001 -g signdoc -s /usr/sbin/nologin signdoc \
    && mkdir -p /data && chown 10001:10001 /data
COPY --from=build /app/target/release/trevia-signdoc /usr/local/bin/trevia-signdoc
USER 10001:10001
ENV SIGNDOC_DB=/data/signdoc.sqlite SIGNDOC_BIND=0.0.0.0:8080
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=4s --start-period=15s CMD curl -fsS http://127.0.0.1:8080/healthz || exit 1
ENTRYPOINT ["/usr/local/bin/trevia-signdoc"]
