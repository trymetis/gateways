# syntax=docker/dockerfile:1
FROM rust:1.100.1-bookworm AS build
ARG DB=sqlite
ARG BLOB=local
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=resend-target-${DB}-${BLOB} \
    cargo build --release --locked -p metis-gateway-resend \
        --no-default-features --features db-${DB},blob-${BLOB} \
    && cp target/release/metis-gateway-resend /gateway \
    && mkdir -p /data

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /gateway /usr/local/bin/gateway
COPY --from=build --chown=65532:65532 /data /data
VOLUME /data
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/gateway"]
