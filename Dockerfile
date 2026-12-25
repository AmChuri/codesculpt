# Multi-stage minimal headless CodeSculpt HTTP microservice (about 10 MB final scratch image)
FROM rust:1.83-alpine AS builder
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY grammar ./grammar
# the CLI carries the WebAssembly engine for customizer pages (.html of a script with param())
COPY wasm/codesculpt.wasm ./wasm/codesculpt.wasm
RUN RUSTFLAGS="--remap-path-prefix=/root=/home -C target-feature=+crt-static" \
    cargo build --locked --profile static-release -p codesculpt-server -p codesculpt-cli

FROM scratch
COPY --from=builder /src/target/static-release/codesculpt-server /codesculpt-server
COPY --from=builder /src/target/static-release/codesculpt /codesculpt
ENV CODESCULPT_BIND=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/codesculpt-server"]
