# Advent of Code in SQL

Pure-SQL solutions to [Advent of Code](https://adventofcode.com/), plus **`aocsql`**, the Rust toolchain built to make SQL a first-class puzzle language. It runs your queries on pinned, embedded engines; shows you every CTE of a pipeline; steps through recursive CTEs one iteration at a time; catches row-order bugs; and records every star in git as verifiable provenance.

```text
$ aocsql inspect 2024 10 --steps walk --grid       # watch a recursive CTE search a grid
     0           9     5.64 ms                      # iteration · rows · time
..0.0...
........
....0...
     1          15    11.79 ms
...1.1..
..1.1...
...
converged walk · 10 iterations · 163 rows total · UNION
```

## `aocsql ui`

```bash
aocsql ui          # opens http://127.0.0.1:7878 — local only, nothing to install
aocsql ui --init   # in an empty folder: create the workspace first
```

A local web UI built into the binary. Once it is open you only write SQL; everything else
happens in the page, and works offline except where it talks to adventofcode.com.

* **Sign in:** one click. AoC has no API sign-in; the site keeps you logged in with a
  `session` cookie. On macOS and Linux, *Log in to adventofcode.com* opens the login page in
  a separate window of your Chrome, Brave, Edge, Vivaldi, Chromium or Firefox; once you have
  logged in, aocsql takes that one cookie, closes the window and deletes its temporary
  profile (`aocsql login --window` in the terminal). Your password never passes through
  aocsql, and macOS asks nothing. *Use my browser's sign-in* uses the cookie your browser
  already has: Firefox-based browsers
  everywhere, Chrome/Arc/Brave/Edge/Vivaldi/Opera on macOS and Linux (macOS asks whether
  `security` may use the browser's *Safe Storage* key: choose *Allow*, not *Always Allow*). Not logged in yet? The dialog sends you to the login page
  and picks the sign-in up when you come back. It reads only the adventofcode.com cookie,
  checks it with the site, and saves it to `~/.config/aocsql/session` (mode 0600), shared
  with the CLI. Recent macOS keeps other apps out of browser data unless you grant Full Disk
  Access; aocsql says so; log in in the window instead, or paste the cookie (`aocsql login --paste` in the
  terminal). Pasting is the way for Chrome on Windows, which
  has no login window yet.
* **Calendar:** every day of the event with stars, a countdown to the next unlock, and
  one-click *Start*: scaffold, download the input, read the puzzle, extract the examples.
  Arm the next day and it starts by itself at unlock while the page is open. Events have
  had 12 days since 2025 and 25 before; if a day past that unlocks, aocsql reads the event's
  calendar page once to learn the real length.
* **Puzzle:** your copy of the puzzle text, in the current theme. Part 2 appears after part 1.
* **Notes:** what you learned, per day, in Markdown: the trick, the SQL that did the work, what
  tripped you up, what made it fast. Public notes live beside the SQL
  (`solutions/<y>/<dd>/notes.md`) and are committed with it; private ones sit beside your
  input for anything that quotes the puzzle. Write or preview, saved as you type
  (`aocsql notes` in the terminal; AI agents add to them through the MCP server).
* **Techniques:** each day shows the SQL techniques its solution uses: detected from the SQL
  (recursive CTEs, window functions, `USING KEY`, regex, lambdas, the grid helpers, …) plus the
  algorithms you tag (BFS, shortest paths, dynamic programming, cycle detection, …). The
  *Cookbook* lists every technique with the days that use it, your own SQL reference built
  from solved puzzles (`aocsql techniques`, `aocsql techniques --write` for TECHNIQUES.md,
  `aocsql tag bfs`).
* **Board:** a whiteboard per day ([Excalidraw](https://github.com/excalidraw/excalidraw), built in,
  no CDN), saved as `solutions/<y>/<dd>/board.excalidraw`, which excalidraw.com and
  [Quiet](https://github.com/s1dashu/quiet-md) also open. *Add pipeline* draws the part's CTEs
  with their row counts and what reads what; *Add grid* drops the last grid result on it.
* **On a phone:** the calendar slides in from ☰, and the editor and the output take turns
  (SQL | Output); the browser edition works the same way.
* **Tests:** each part's status at a glance: *solved* (with the answer AoC accepted), *wrong*,
  *not submitted*, or *not started* while the part is still the starter query. Below it,
  the examples: the one taken from the puzzle page and any you add (paste an input, give
  the expected answer for part 1, part 2 or both); edit or remove them in place
  (`aocsql example` in the terminal). Switch which engines the tests run on.
* **Submit:** on the real input, from the result card. It saves, re-checks every example with
  a known answer, and the same guard as `aocsql submit` refuses answers that were already
  rejected or are ruled out by "too high"/"too low". A correct answer earns the star, fetches
  part 2, and can commit with provenance (or turn on *commit on a correct answer* in Settings,
  and install the pre-commit hook there).

* **Editor:** SQL highlighting and a live run as you type, against an example or the real
  input, on any engine. Errors mark the exact line the engine reported.
* **Result:** the answer checked against the expected one, a timing breakdown
  (load/lib/setup/solve), and grids drawn as maps.
* **Pipeline:** every CTE with its row count, time and sample.
* **Steps:** a recursive CTE iteration by iteration, with a rows-per-iteration chart, a
  scrubber, play/pause, and the grid frontier drawn over its trail.
* **Plan and Tests:** the engine's `EXPLAIN ANALYZE`, and every input × part × declared engine.
* **Themes:** aocsql, PaperColor, GitHub and Gruvbox (each light and dark), Rosé Pine (Dawn,
  main, Moon), Catppuccin (Latte, Frappé, Macchiato, Mocha) and 0x7A69 dark, or *Auto*, which
  follows the OS. Pick one in the status bar, or set a repo default with `[ui] theme` in `aoc.toml`.

It also follows your own editor: save in vim and the UI re-runs. The server binds
127.0.0.1 only, needs a per-launch token, rejects foreign `Host` headers, and writes only
`part1/part2/setup[.engine].sql`.

## Why this exists

Writing AoC in SQL is a great way to think in sets. The tooling around it was missing:

| Problem | What `aocsql` does |
|---|---|
| "Works on my machine": answers depend on which DuckDB/Postgres you happen to have | **Engines are pinned by `Cargo.lock`.** DuckDB and SQLite are compiled into the binary. PostgreSQL is a pinned server that aocsql downloads, runs in a throw-away cluster and stops. `aocsql doctor` prints the exact fingerprint. |
| A 12-CTE query fails and you comment things out one by one | **`aocsql inspect`** runs every CTE as its own query: row counts, cumulative timings, samples. |
| Recursive CTEs are a black box | **`aocsql inspect --steps <cte>`** re-executes a recursive CTE *one iteration at a time*. Each iteration is materialized; you see rows, samples, and grid frames, or an animation with `--animate`. As far as we know, no other SQL tool does this. |
| Results are coordinate rows, but the puzzle is a map | Any result with `(r, c[, ch])` columns renders **as a grid**. |
| Passes the example, fails the real input | **`aocsql test --paranoid`** re-runs with shuffled/reversed physical row order and one thread. If the answer changes, you are relying on unspecified order. |
| Wrong answers cost minutes of lockout | **`aocsql submit`** refuses answers that fail a known example, were already rejected, or are ruled out by an earlier "too high"/"too low". |
| Which engine is right? | **`aocsql matrix`** runs every solution on every engine and flags disagreements. |
| Sharing a solution means "install X first" | **`aocsql export --html`** writes one self-contained page that runs the solution in any browser (DuckDB-Wasm). Paste your input and get your answers. |
| Git is an afterthought | **Native git**: provenance commits with trailers, change-aware pre-commit hook, `git bisect run` support. |
| AI assistants guess at SQL bugs | **`aocsql mcp`** is a Model Context Protocol server: agents can run, test, inspect and step solutions, and debug with evidence. |

## In your browser

**[pesnik.github.io/advent-of-code-sql](https://pesnik.github.io/advent-of-code-sql/)**: the same editor, live results, tests, CTE pipeline and recursive-query stepper, on DuckDB compiled to WebAssembly. Nothing to install, and nothing is uploaded: your solutions and inputs stay in your browser (export them from Settings). Paste your input from adventofcode.com and submit there; aocsql copies the answer and remembers what was right or wrong. For sign-in, automatic inputs, submitting from the app, git, SQLite and PostgreSQL, install the app below.

## Install

One self-contained binary (DuckDB and SQLite are built in; PostgreSQL is downloaded on first use). No Rust needed.

```bash
# macOS, Linux
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/pesnik/advent-of-code-sql/releases/latest/download/aocsql-installer.sh | sh
# Windows (PowerShell)
powershell -ExecutionPolicy Bypass -c "irm https://github.com/pesnik/advent-of-code-sql/releases/latest/download/aocsql-installer.ps1 | iex"
```

Or download an archive for your platform from [Releases](https://github.com/pesnik/advent-of-code-sql/releases) (macOS arm64/x64, Linux arm64/x64, Windows x64). Every archive has a SHA-256 checksum and signed build provenance you can check: `gh attestation verify aocsql-*.tar.xz --repo pesnik/advent-of-code-sql`. From source: `cargo install --path crates/aocsql --locked`.

## Quick start

```bash
aocsql ui                                       # sign in, start a day, write SQL; or, in the terminal:
aocsql login                                    # your browser's adventofcode.com sign-in, or a login window

aocsql new 2025 1        # scaffold + download input + extract examples and expected answers from the page
aocsql watch 2025 1      # re-runs examples and the real input on every save
aocsql submit 2025 1     # guarded submit; on success, part 2's examples are fetched
```

Starting your own repo for the community? `aocsql init my-aoc-sql` creates a fresh workspace. Every command also infers the day from the current directory, or from today's date in December.

## The SQL contract

Each run gets a fresh database with:

| Table | Content |
|---|---|
| `input(lineno, line)` | one row per line, `lineno` starts at 1 |
| `input_raw(content)` | the whole input (trailing newlines trimmed) |

Then `lib/<engine>/*.sql` (helpers), then `setup.sql` (optional, shared by both parts), then `partN.sql`. **The answer is the first column of the first row of the last statement.** Engine-specific variants sit next to the portable file and win when present: `part1.postgres.sql`, `setup.duckdb.sql`.

Helpers (same names on DuckDB, PostgreSQL and SQLite):

| Helper | |
|---|---|
| `grid(r, c, ch)` | one row per character, 0-based |
| `block_lines(block, lineno, line)` · `blocks(block, text)` | blank-line separated sections |
| `dirs4(d, dr, dc, arrow)` · `dirs8(d, dr, dc)` | neighbour offsets |
| `ints(text)` | all integers in a string (array; JSON array on SQLite) |
| `pmod(a, b)` | non-negative modulo |

## Commands

```text
aocsql init [DIR]                 new workspace
aocsql new | fetch [Y D] [--wait] scaffold / download (waits for unlock with a countdown)
aocsql run [Y D] [-p P] [-e ENGINE] [-x N | -i FILE] [--show] [--grid] [--explain]
aocsql test [Y [D]] [-e ENGINE…] [--paranoid] [--changed [--staged]] [--bisect]
aocsql techniques [--all] [--write]   SQL techniques and the days that use them (TECHNIQUES.md)
aocsql tag TAG… [-d Y/D] [--remove]   tag a day with algorithms the SQL doesn't show
aocsql notes [Y D] [--private] [--print] [--add TEXT [--section NAME]]   your learnings (Markdown)
aocsql example list|add|set|rm [Y D] [-x N] [--part1 A] [--part2 A] [-f FILE]   your own test cases
aocsql watch [Y D]                live loop
aocsql inspect [Y D] [-p P] [--steps CTE] [--grid] [--animate]
aocsql query [Y D] "SQL" [--grid] ad-hoc SQL on the input + helpers
aocsql ui [--port N] [--init]     local web UI: AoC account, calendar, puzzle, editor, submit, git
aocsql login [--window|--paste]   sign in with your browser's adventofcode.com session, or log in in a window · logout
aocsql repl [Y D]                 interactive shell on the pinned engine (.ctes, .steps, .grid, .part N)
aocsql shell [Y D]                the system duckdb/sqlite3 CLI with the input preloaded
aocsql submit [Y D] [-p P] [-a ANSWER] [--commit]
aocsql commit [Y D]               verify against the known answer, commit with provenance
aocsql matrix [Y]                 days × engines, timings, disagreement detector
aocsql bench [Y D] [-n N]         median/min/max, compared with your best
aocsql history [--sql SQL]        your run history is a DuckDB table: query it
aocsql progress [--write]         stars / engines / best times table (updates this README)
aocsql ledger                     stars recorded in git trailers
aocsql hooks install              pre-commit: test only the days you touched
aocsql export [Y D] [--html] [--with-input]
aocsql doctor [--json]            exact engine versions, tools, configuration
aocsql lint | fmt                 SQL lint/format via sqruff
aocsql mcp                        MCP server for AI agents
aocsql completions <shell>
```

## Reproducibility model

* **Engines**: DuckDB 2.0.1 and SQLite 3.55 are compiled in. PostgreSQL 18 runs embedded: a pinned build, a temporary cluster per process, every session in a rolled-back transaction in its own schema. Bump them deliberately in `Cargo.lock` / `aoc.toml`. Any other engine plugs in through its CLI (`[engines.<name>]` in `aoc.toml`).
* **Tools**: `rust-toolchain.toml` pins Rust. `mise.toml` pins `just`, the `duckdb` CLI (same version as the embedded engine) and `sqruff`. `.devcontainer/` and the `Dockerfile` give a one-command environment.
* **Evidence**: every run is recorded in `.aocsql/history.duckdb` (engine version, git rev, SQL hash, input hash, timings). Every accepted star can be committed with trailers:

```text
solve(2024/10): part 2 — Hoof It

Aocsql-Engine-Version: SQLite 3.55.0
Aocsql-Solve-Ms: 14.566
Aocsql-Answer-Sha256: 8b8b2039da03dec4      ← hashed: answers derive from private inputs
Aocsql-Sql-Sha256: 5a4a139e6f94d462
```

## Native git

* `git.auto_commit = true` (or `submit --commit`) commits the solution when AoC accepts it. `aocsql commit` does the same for stars earned earlier, after re-verifying them.
* `aocsql hooks install`: each commit runs `aocsql test --changed --staged`, so only the days you touched (all days if `lib/` changed) are tested, on every engine they declare.
* `git bisect run aocsql test 2024 10 --bisect` finds the commit that broke a day (exit 0/1/125).
* Private inputs as a submodule at `inputs/` + an `INPUTS_TOKEN` secret → CI verifies real answers (`.github/workflows/ci.yml`) without publishing them.

## Layout

```text
solutions/<year>/<dd>/   day.toml · setup.sql · part1.sql · part2.sql · notes.md · board.excalidraw   (public)
inputs/<year>/<dd>/      input.txt · examples/ · meta.toml · puzzle.html · notes.md (private, gitignored)
lib/<engine>/            helper macros/views loaded before every run
templates/               scaffolding templates (part.sql, day.toml, notes.md)
crates/aocsql-core/      engine-agnostic library: engines, runner, inspector, stepper, git, AoC client
crates/aocsql/           CLI, REPL, MCP server, web UI (ui/index.html, embedded)
docs/                    ARCHITECTURE.md · ROADMAP.md
```

Puzzle text and inputs belong to Advent of Code and [must not be redistributed](https://adventofcode.com/about). They stay in `inputs/`, which is gitignored. The tool's own tests use made-up puzzles.

## Releasing

The Board's files (`crates/aocsql/ui/board/`) are built from `web/board/` and committed, so building aocsql never needs Node: after upgrading Excalidraw, run `npm --prefix web ci && node web/board/build.mjs`.

The browser edition deploys to GitHub Pages from `main` (`.github/workflows/pages.yml`); build it locally with `just web` or `just web-serve`.

`git tag v0.2.0 && git push --tags` (after bumping `version` in Cargo.toml). The release workflow, generated by [dist](https://github.com/axodotdev/cargo-dist) from `dist-workspace.toml`, builds every platform natively, attaches checksums and provenance, and publishes the GitHub release with the install scripts. Change the config there, then run `dist generate`; don't edit `release.yml` by hand.

## Development

```bash
just check        # fmt + clippy -D warnings + tests (unit + end-to-end)
just test-all     # also against embedded PostgreSQL
just matrix       # every solution × every engine
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/ROADMAP.md](docs/ROADMAP.md) (language-agnostic core, a GPUI desktop studio, a TUI). Contributions welcome: see [CONTRIBUTING.md](CONTRIBUTING.md).

## Progress

<!-- aocsql:progress:start -->
**5 ⭐** · generated by `aocsql progress --write`

### 2026

| Day | Puzzle | Stars | Engines | Part 1 | Part 2 |
|---:|---|:---:|---|---:|---:|
| [1](https://adventofcode.com/2026/day/1) | [Dusty Shed](solutions/2026/01) | ⭐ | duckdb | 0.3 ms | 0.3 ms |

