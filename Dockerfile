# Pinned, reproducible benchcoding evaluation environment for fastSort.
# Guarantees identical compiler version, CPU target, and zero-noise Callgrind counts.
FROM rust:1.85-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
    valgrind \
    python3 \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /workspace
COPY . .

ENV RUSTFLAGS="-C target-cpu=generic"
RUN cargo build --release --bin harness

ENTRYPOINT ["./scripts/eval_callgrind.sh"]
