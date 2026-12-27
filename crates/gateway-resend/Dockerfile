# syntax=docker/dockerfile:1
FROM gcr.io/distroless/static-debian12:nonroot
ARG TARGETARCH
COPY dist/${TARGETARCH}/metis-gateway-resend /usr/local/bin/gateway
COPY dist/THIRD_PARTY_LICENSES.txt /licenses/
WORKDIR /data
VOLUME /data
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/gateway"]
