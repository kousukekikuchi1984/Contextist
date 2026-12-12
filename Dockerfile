FROM rust:1.90-bookworm AS builder
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked --features service --bins

FROM builder AS tests
COPY tests/service.rs ./tests/service.rs
RUN cargo test --release --locked --features service --test service

FROM debian:bookworm-slim
RUN mkdir /data && chown 10001:10001 /data
COPY --from=builder /build/target/release/contextist /usr/local/bin/contextist
COPY --from=builder /build/target/release/contextist-service /usr/local/bin/contextist-service
USER 10001:10001
EXPOSE 8000
ENTRYPOINT ["/usr/local/bin/contextist-service", "--bind", "0.0.0.0:8000"]
CMD ["--rdf", "/data/contextist.nq"]
