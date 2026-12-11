# Roadmap

Shipped: the CLI, the REPL, the MCP server, and `aocsql ui`, a local web UI that also handles AoC
(account, calendar, puzzle text, fetch, guarded submit, git). Next come three plans: the
language-neutral seam, a GPU-native desktop studio, and a terminal UI. They share one rule:
**front-ends stay thin; every workflow lives once in the core** (`aocsql_core::flow`), so the
CLI and every UI behave the same.

## 0. Language-agnostic architecture (SQL today; Rust, Zig, … later)

SQL ships first. The seam that lets other languages arrive already exists in the UI
protocol; the core refactor waits until a second language is real.

**Already in place**

* `aocsql ui` speaks a small JSON API. `GET /api/meta` declares the active language and its
  **capabilities** (`run test inspect steps explain grid`); the UI only shows views a language
  supports.
* Language-neutral concepts live in their own modules: day ids and unlock times, the calendar,
  inputs and examples, expected answers and the submit guard, the AoC client and session,
  run history, provenance commits.

**The split (when a second language lands)**

```text
aocsql-kernel      days · calendar · inputs · answers · guard · AoC client · history · git
aocsql-lang        trait Language { files(day), run(day, part, input) -> Answer + Timing,
                                    test(...), capabilities() }
                   optional traits: Inspect (pipeline stages), Step (iterations), Explain, Grid
aocsql-lang-sql    today's engines, runner, CTE inspector, recursive stepper
aocsql-lang-rust   cargo build of solutions/<y>/<dd>/partN.rs; stages = tracing spans
aocsql-lang-zig    zig build; same contract
front-ends         CLI · web UI · studio · TUI · MCP, all over the same API
```

The general rule: a **stage** is whatever a language can observe between input and answer.
For SQL that is a CTE; for Rust or Zig it can be a function reported through a tiny helper
(`aoc::stage("parse", &grid)`). An **iteration** is a loop step reported the same way. With
that, Pipeline, Steps and Grid work in every language.

## 1. aocsql studio: GPU-native desktop app (GPUI). Plan

[GPUI](https://gpui.rs) (Zed's framework, `gpui` + `gpui_platform` 0.3 on crates.io) renders the
whole UI on the GPU at display refresh rate. That pays off for animated recursive-CTE
frontiers, 140×140 grids with every iteration, and live plans as you type.

**Shape.** A separate workspace member, `studio/`, depending on `aocsql-core` **in-process**:
no HTTP, no serialization. Engines run on a background executor and results flow into GPUI
entities.

**Milestones**

1. **Shell:** window, calendar sidebar, tabs, status bar. Theme tokens are shared with the
   web UI: one `themes.toml` generates both the CSS and the GPUI `Theme`.
2. **Editor:** a GPUI text view with tree-sitter-sql highlighting; error squiggles at engine
   positions; runs on change, debounced, on a cancellable background task.
3. **Pipeline canvas:** CTEs as a node graph with edges from real references (the lexer
   already finds them). Nodes expand to virtualized tables.
4. **Stepper timeline:** a scrubber over materialized iterations. The GPU draws grid frames
   with trails and a visit-count heat map at 60–120 fps; any two iterations can be diffed.
5. **Engine split:** one buffer on DuckDB, Postgres and SQLite side by side, with diffs
   highlighted.
6. **Plan heatmap:** `EXPLAIN ANALYZE` operators mapped to source spans and tinted in the
   editor.

**Risks.** GPUI is pre-1.0: pin it exactly, and keep the studio out of the CLI's build. Linux
and Windows trail macOS, so the web UI remains the cross-platform baseline.

## 2. TUI (`aocsql tui`). Plan

For SSH sessions and keyboard-only work: [ratatui](https://ratatui.rs) + crossterm, in-process.

* **Layout:** calendar | editor (`$EDITOR` on `e`, or a minimal built-in one) | results.
  Results tabs mirror the web UI: Puzzle · Result · Pipeline · Steps · Plan · Tests.
* **Steps:** grid frames drawn as half-block characters (`▀`, two cells per character) in
  truecolor, so 140×140 fits in 140×70; `space` plays, `←/→` step.
* **Milestones:** (1) read-only views over the runner; (2) live mode with a file watcher and
  `$EDITOR`; (3) the same `themes.toml` in truecolor, falling back to 256 colours.

## 3. Cross-engine portability

* Auto-port: transpile a DuckDB solution to Postgres or SQLite (sqlglot-rust or polyglot),
  validated by the matrix.
* Portability lint: flag engine-specific functions in files that declare several engines.

## 4. More engines

DataFusion, Turso, Polars SQL, CedarDB/Umbra, ClickHouse (chDB). Built-in engines need a
`Session` impl; the rest work today via `[engines.<name>]`.

## 5. Community and distribution

* Prebuilt binaries (cargo-dist: Homebrew tap, installers), so trying it needs no Rust
  toolchain.
* A browser playground: the HTML export generalized, with an editor and the stepper on
  DuckDB-Wasm.
* Shareable "solution cards": SQL, pipeline stats and engine fingerprint, never inputs.
* An LSP with schema-aware completion for `input`, the helper library and CTE columns.
