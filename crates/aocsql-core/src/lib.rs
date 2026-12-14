//! # aocsql-core
//!
//! Engine-agnostic core for solving Advent of Code in SQL. Front-ends (the `aocsql`
//! CLI, its MCP server, a future GPU-native studio) are thin layers over this crate.
//!
//! * [`workspace`] — `aoc.toml`, path conventions, day ids
//! * [`event`]     — how many puzzles an event has (expected, then read from the site)
//! * [`engine`]    — DuckDB / SQLite (embedded), PostgreSQL (embedded server or external),
//!   and CLI-driven external engines behind one trait
//! * [`runner`]    — run solutions, determinism checks, CTE pipeline inspection,
//!   recursive-CTE stepping
//! * [`cte`], [`lexer`], [`sql`], [`viz`] — dialect-agnostic SQL structure and grid
//!   rendering, from the dependency-free `aocsql-sql` crate (shared with the browser)
//! * [`aoc`]       — adventofcode.com client (polite, cached, guarded)
//! * [`browser`]   — sign in with the adventofcode.com session your browser already has
//! * [`login_window`] — sign in through a browser window aocsql opens (macOS, Linux)
//! * [`examples`]  — example inputs with expected answers (scraped or your own)
//! * [`cookbook`]  — every SQL technique and the days that use it (detected + tagged)
//! * [`board`]     — a whiteboard per day (`board.excalidraw`)
//! * [`notes`]     — per-day learnings in Markdown (public with the SQL, or private)
//! * [`meta`]      — public `day.toml`, private `meta.toml`, the submission guard
//! * [`history`]   — every run recorded in DuckDB, queryable with SQL
//! * [`export`]    — standalone `.sql` and zero-install HTML (DuckDB-Wasm)
//! * [`git`]       — provenance commits, change-aware hooks, bisect support

pub mod aoc;
pub mod board;
#[cfg(feature = "browser-login")]
pub mod browser;
pub mod cookbook;
pub mod engine;
pub mod event;
pub mod examples;
pub mod export;
pub mod flow;
pub mod git;
#[cfg(feature = "duckdb")]
pub mod history;
#[cfg(all(unix, feature = "browser-login"))]
pub mod login_window;
pub mod meta;
pub mod notes;
pub mod runner;
pub mod scaffold;
pub mod workspace;

pub use aocsql_sql::{cte, lexer, sql, techniques, viz};
pub use workspace::{DayId, Workspace};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
