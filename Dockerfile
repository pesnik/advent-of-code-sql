# Reproducible aocsql: same engines, same answers, any machine.
#   docker build -t aocsql .
#   docker run --rm -v "$PWD:/work" aocsql test
FROM rust:1.97.1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p aocsql

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates git \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m aoc
COPY --from=build /src/target/release/aocsql /usr/local/bin/aocsql
USER aoc
WORKDIR /work
ENTRYPOINT ["aocsql"]
CMD ["--help"]
