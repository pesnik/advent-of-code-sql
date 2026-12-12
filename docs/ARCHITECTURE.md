# Architecture

```text
            ┌────────────── front-ends (thin) ──────────────┐
            │ CLI · REPL · MCP · web UI · (studio · TUI)      │
            └───────────────────────┬────────────────────────┘
                                    │
┌───────────────────────────── aocsql-core ─────────────────────────────┐
│ workspace   aoc.toml, path conventions, DayId, unlock times           │
│ runner      input → lib → setup → part; timing; determinism check;    │
│             CTE pipeline inspection; recursive-CTE stepping           │
│ engine      trait Engine/Session · duckdb · sqlite · postgres · external│
│ meta        day.toml (public) · meta.toml (private) · submit guard    │
│ aoc         adventofcode.com client: cached, throttled, identified    │
│ history     every run in DuckDB                                       │
│ git         provenance commits, change detection, hooks               │
│ export      standalone .sql, zero-install HTML (DuckDB-Wasm)          │
└───────────────────────────────────┬───────────────────────────────────┘
                                    │
┌───────────────── aocsql-sql (no dependencies) ────────────────────────┐
│ lexer/sql/cte   dialect-agnostic SQL structure (no full parser),      │
│                 error lines, CTE probes, recursive-CTE step plans     │
│ viz             results-as-grids                                      │
└───────────────────────────────────┬───────────────────────────────────┘
                                    │ also compiled to WebAssembly
                         aocsql-web → web/ (browser edition, GitHub Pages)
```

## Design decisions

**Rust, not Go.** The SQL tooling ecosystem lives in Rust: official DuckDB bindings that bundle the engine, `rusqlite` bundled, a pure-Rust Postgres client, embedded-Postgres management, sqruff (linting), sqlparser-rs, DataFusion, Turso and GPUI for a native front-end. A single static binary with the engines inside is what removes "works on my machine". In Go, the same needs cgo for DuckDB and SQLite and has no embedded-Postgres story of the same quality.

**A lexer instead of a parser.** Splitting statements, finding CTEs and rewriting a recursive term only needs to know where strings, quoted identifiers, comments and parentheses are. A full parser lags behind the engines (DuckDB 2.0's PEG parser accepts runtime grammar extensions such as pipe syntax). The lexer handles every dialect we target, plus syntax that doesn't exist yet.

**Recursive-CTE stepping.** For `WITH RECURSIVE r AS (anchor UNION [ALL] term)`:

1. `__aocsql_w0 := anchor` (deduplicated for `UNION`); `__aocsql_all := w0`
2. repeat: `w(i) := term[r → w(i-1)]`, minus `__aocsql_all` for `UNION`; stop when empty
3. each iteration's row count, time and sample are reported

This is exactly the SQL-standard working-table semantics, so the iteration counts sum to the CTE's row count. The tests check this on all three engines. DuckDB's `USING KEY` (replace-by-key) is detected and reported as not emulated.

**Isolation.** DuckDB/SQLite: a fresh in-memory database per run. PostgreSQL: one temporary cluster per process; each session is `BEGIN; CREATE SCHEMA aocsql_run_<pid>_<n>; SET LOCAL search_path …`, and every statement runs under a savepoint so one error doesn't poison the session. Everything is rolled back at the end.

**The determinism check** loads the same input in different *physical* orders (natural, reversed, seeded shuffle) and with 1 vs N threads, while `lineno` stays the true line number. Correct SQL can't tell the difference. SQL that relies on unspecified order (`string_agg` without `ORDER BY`, `LIMIT` without `ORDER BY`, `row_number() OVER ()`) can.

**Privacy.** Inputs, puzzle text, examples and answers live in `inputs/` (private). Committed artifacts carry only hashes of answers. The AoC client sends a User-Agent with the repo URL, caches the input forever, refuses locked days and keeps ≥5 s between requests.

## Adding an engine

Built-in: implement `Engine` (`name`, `version`, `open`) and `Session` (`load_input`, `execute`, `query`, `explain`, optional `set_threads`), then register it in `engine::open`. Zero-code: declare a CLI in `aoc.toml`:

```toml
[engines.clickhouse]
command = ["clickhouse", "local", "--multiquery", "--format", "TSV"]
input_ddl = "CREATE TABLE input (lineno Int64, line String) ENGINE = Memory; CREATE TABLE input_raw (content String) ENGINE = Memory;"
```

## Web UI

`aocsql ui` serves one embedded HTML file (no build step, no CDN) and a JSON API from the
same process, so it uses the same pinned engines as the CLI. The API is language-neutral, and
SQL-only views are declared as capabilities (see ROADMAP §0). Styling runs on design tokens:
spacing, control height, radii, type scale, and a semantic colour set (surfaces, text,
accent, status, syntax). A theme is one block of colour tokens; tints are derived with
`color-mix()`, and the canvas (grids, charts) reads the same tokens.

The UI and the CLI share one workflow layer, `aocsql_core::flow`: fetch a day, refresh the
puzzle, record a submission in `meta.toml`, verify and commit with provenance, build the
calendar, and render the puzzle text (scripts, forms and event handlers stripped). A command
and a button therefore behave the same. Requests to adventofcode.com run on worker threads,
one at a time, at least 5 s apart, with the configured User-Agent; the rest of the UI stays
responsive meanwhile. Signing in reads the adventofcode.com `session` cookie from a local
browser profile (`aocsql_core::browser`: a copy of the cookie database in a private temporary
directory; Chromium values decrypted with the key from the macOS Keychain or the Linux secret
service), tries the sessions newest first, and saves the first the site accepts. Or the user
logs in in a window aocsql opens (`aocsql_core::login_window`, macOS and Linux): their own
browser with a throwaway profile, not remote-controlled while they log in. When the cookie
appears in the profile the window is closed; a Chromium profile is then opened once more
without a window to ask the browser for the value over its DevTools pipe, because the
encryption on disk changes between versions. A small supervisor process quits the browser and
deletes the profile even if aocsql is killed. The session
cookie goes in only: no endpoint returns it, and status
says only where it came from (`env` or `file`). Tests point the client at a local mock with
`AOCSQL_AOC_BASE`; only then can the 5 s gap be shortened.

## Browser edition

`web/` publishes the same `index.html` to GitHub Pages with its API answered in the page
(`web/src/main.js`) instead of by `aocsql ui`. The page sets `WEB` and routes `api()` there;
the few things a web page can't do have their own branches in the UI (paste the input,
submit on adventofcode.com and record the verdict, export/import instead of git).

* **What SQL to run** comes from Rust: `aocsql-sql` compiled to WebAssembly as `aocsql-web`,
  a C ABI with JSON in and out (no binding generator). Statement splitting, error lines, CTE
  probes and recursive-CTE step plans are therefore identical to the native tool.
* **Running it** is DuckDB-Wasm, pinned in `web/package-lock.json` and served from the site
  itself (no CDN). The loops (input → lib → setup → part, inspect, step) mirror
  `aocsql_core::runner`; values are rendered as the native runner renders them.
* **Data** lives in IndexedDB on the user's device. Nothing is uploaded, which also keeps
  inputs private as AoC asks.
* **Security**: a Content-Security-Policy limits network access to the site and DuckDB's
  extension host, so SQL can't read local files or send data elsewhere.
* adventofcode.com can't be called from another site (no CORS; its session cookie is its
  own), and relaying everyone's session through a server would be a liability, so there is
  no sign-in in the browser edition.
