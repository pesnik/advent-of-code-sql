# aocsql development tasks. `just` lists them.
default:
    @just --list

# Install pinned dev tools (just, duckdb CLI, sqruff) and the aocsql binary.
setup:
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
