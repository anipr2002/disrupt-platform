# syntax=docker/dockerfile:1
# The platform's server, `disrupt-platform`, built from this repository.
# Build context: the repository's root (`scripts/platform/compose.yaml` says so); only what
# Cargo needs is sent (`Dockerfile.dockerignore`).
FROM rust:1.100.1-slim-trixie AS build
WORKDIR /src
COPY . .
# Two jobs, as on the owner's laptop; the registry and the build kept between builds.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    CARGO_BUILD_JOBS=2 cargo build --release --locked -p disrupt-platform-server --bin disrupt-platform \
 && cp target/release/disrupt-platform /disrupt-platform

FROM debian:trixie-20261123-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 4890 --home-dir /data --create-home disrupt
COPY --from=build /disrupt-platform /usr/local/bin/disrupt-platform
USER disrupt
VOLUME /data
ENV DISRUPT_PLATFORM_DATA=/data
ENTRYPOINT ["/usr/local/bin/disrupt-platform"]
CMD ["serve"]
