# Contributing

Thanks for helping make SQL a first-class puzzle language.

## Setup

```bash
mise install          # pinned just, duckdb CLI, sqruff (or use .devcontainer / Dockerfile)
just check            # fmt + clippy -D warnings + unit and end-to-end tests
just test-all         # also against the embedded PostgreSQL (downloads a pinned build once)
```

## Ground rules

* **Never commit Advent of Code content**: puzzle text, inputs, examples or answers. Tests use made-up puzzles (see `crates/aocsql/tests/e2e.rs`). `inputs/` is gitignored for this reason.
* **Answers must not depend on the machine.** New engine features go through the `Engine`/`Session` traits; don't shell out to whatever is installed for anything that produces answers.
* **The lexer stays dialect-agnostic.** If you need more structure, add it to `cte.rs` on top of tokens, and add tests with odd syntax (dollar quotes, nested comments, `USING KEY`, lambdas).
* Keep front-ends thin: logic that a future GUI or the MCP server would also need belongs in `aocsql-core`.

## Solutions

Portable solutions (`part1.sql` that runs on every engine in `day.toml`) are preferred. Use `part1.<engine>.sql` when an engine-specific feature makes the solution much better, and say why in a comment. Run `aocsql test --paranoid` before opening a PR.
