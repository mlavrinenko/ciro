set quiet

[doc("List available recipes")]
default:
    @just --list

[doc("Check the fast stage before starting the slow stage")]
check: fast && slow

[doc("Check formatting in parallel")]
[parallel]
fast: rustfmt-check nixfmt-check workflow-check

[doc("Lint GitHub Actions workflows")]
workflow-check:
    actionlint

[doc("Run lint, offline tests and the Nix build in parallel")]
[parallel]
slow: lint test nix-check

[doc("Check Rust formatting")]
rustfmt-check:
    cargo fmt --all -- --check

[doc("Check Nix formatting")]
nixfmt-check:
    nixfmt --check flake.nix

[doc("Format Rust and Nix sources")]
fmt:
    cargo fmt --all
    nixfmt flake.nix

[doc("Lint all Rust targets")]
lint:
    cargo clippy --locked --all-targets -- -D warnings

[doc("Run offline tests including schema freshness")]
test:
    cargo test --locked

[doc("Regenerate the checked-in JSON schemas")]
schemas:
    cargo test --locked --bin ciro schema::generate -- --ignored --exact

[doc("Build the optimized binary")]
build:
    cargo build --locked --release

[doc("Build and test the Nix package, then smoke-test the installed CLI offline")]
nix-check:
    nix flake check --no-write-lock-file
    nix run --no-write-lock-file . -- --version
    nix run --no-write-lock-file . -- --config examples/subq.yaml --check-config

[doc("Send one short paid request to SubQ with SUBQ_API_KEY")]
smoke:
    cargo run --locked --quiet -- --config examples/subq.yaml --stats brief 'Reply with just the word OK.'

[doc("Send two paid SubQ questions about the same ciro source bundle and compare cache stats")]
[script("bash")]
cache-test:
    set -euo pipefail
    context=$(contasty --strip none src/)
    for question in 'What does ciro do? Answer in one sentence.' 'Which hash function does ciro use? Answer with its name only.'; do
        cargo run --locked --quiet -- --config examples/subq.yaml --stats brief "$question" <<< "$context"
        echo
    done
