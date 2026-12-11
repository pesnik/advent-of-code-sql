# aocsql development tasks. `just` lists them.
default:
    @just --list

# Install pinned dev tools (just, duckdb CLI, sqruff) and the aocsql binary.
# Downloads go through GitHub's API, which allows only 60 anonymous requests an hour per
# network address (shared networks run out): your `gh` login is used when you have one.
setup:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -z "${GITHUB_TOKEN:-}" ] && command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
        export GITHUB_TOKEN="$(gh auth token)"
    fi
    mise install
    cargo install --path crates/aocsql --locked

# Build, lint, test: what CI runs.
check: fmt-check lint test

fmt:
    cargo fmt

fmt-check:
    cargo fmt --check

lint:
    cargo clippy --all-targets --locked -- -D warnings

# Unit + end-to-end tests (DuckDB, SQLite; set AOCSQL_TEST_POSTGRES=1 for Postgres).
test:
    cargo test --locked

test-all:
    AOCSQL_TEST_POSTGRES=1 cargo test --locked

# Verify every solution against examples and known answers on its declared engines.
verify:
    cargo run -q --release -- test

# Engine × day compatibility and timing.
matrix:
    cargo run -q --release -- matrix

# Lint / format the SQL itself.
sql-lint:
    sqruff lint solutions lib/duckdb

sql-fmt:
    sqruff fix solutions lib/duckdb

# Update the progress table in README.md.
progress:
    cargo run -q --release -- progress --write

install:
    cargo install --path crates/aocsql --locked

# The browser edition (GitHub Pages) into dist/web.
web:
    rustup target add wasm32-unknown-unknown
    cargo build --locked -p aocsql-web --target wasm32-unknown-unknown --profile wasm
    npm ci --prefix web --no-audit --no-fund
    node web/build.mjs

# Build, then serve the browser edition at http://127.0.0.1:8000
web-serve: web
    python3 -m http.server 8000 --bind 127.0.0.1 --directory dist/web
