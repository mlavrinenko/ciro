set quiet
set shell := ["bash", "-eo", "pipefail", "-c"]

import 'tools/scripts/check/.justfile'

default: check

[doc("Check Rust formatting")]
rustfmt-check:
    cargo fmt --all -- --check

[doc("Check Nix formatting")]
nixfmt-check:
    nixfmt --check flake.nix nix/dev/shell.nix

[doc("Format Rust and Nix sources")]
fmt:
    cargo fmt --all
    nixfmt flake.nix nix/dev/shell.nix

[doc("Lint GitHub Actions workflows")]
workflow-check:
    actionlint

[doc("Lint all Rust targets")]
lint:
    chronic cargo clippy --quiet --locked --all-targets -- -D warnings

[doc("Run offline tests including schema freshness")]
test:
    chronic cargo test --quiet --locked

[doc("Require 100% line and function coverage of the CLI")]
coverage:
    # Compiler wrappers can remap source paths and break coverage filtering.
    chronic env -u RUSTC_WRAPPER cargo llvm-cov --quiet --locked --ignore-filename-regex 'src/schema\.rs$' \
        --show-missing-lines --fail-under-lines 100 --fail-under-functions 100

audit:
    cargo audit

mutants:
    mkdir -p target
    TMPDIR="$PWD/target" cargo mutants --output target --cargo-arg=--locked

[doc("Regenerate the checked-in JSON schemas")]
schemas:
    cargo test --quiet --locked --lib schema::generate -- --ignored --exact

[doc("Build the optimized binary")]
build:
    cargo build --quiet --locked --release

[doc("Build and test the Nix package, then smoke-test the installed CLI offline")]
nix-check:
    chronic nix flake check --no-write-lock-file
    chronic nix run --no-write-lock-file . -- --version
    chronic nix run --no-write-lock-file . -- --config res/config.yaml --dry hello

[doc("Run a local mock provider on a free port or PORT; prints a matching ciro command")]
mock port="0":
    #!/usr/bin/env bash
    exec cargo run --quiet --locked --example mock -- {{quote(port)}}

[doc("Send one short paid request to SubQ with SUBQ_API_KEY")]
smoke:
    cargo run --locked --quiet -- --config res/config.yaml 'Reply with just the word OK.' --stats

[doc("Send two paid SubQ questions about the same ciro source bundle and compare cache stats")]
cache-test:
    context=$(contasty --strip none src/); \
    for question in 'What does ciro do? Answer in one sentence.' 'Which hash function does ciro use? Answer with its name only.'; do \
        cargo run --locked --quiet -- --config res/config.yaml "$question" --stats <<< "$context"; \
    done
