//! # aocsql-core
//!
//! Engine-agnostic core for solving Advent of Code in SQL. Front-ends (the `aocsql`
//! CLI, its MCP server, a future GPU-native studio) are thin layers over this crate.
//!
//! * [`workspace`] — `aoc.toml`, path conventions, day ids
//! * [`engine`]    — DuckDB / SQLite (embedded), PostgreSQL (embedded server or external),
//!   and CLI-driven external engines behind one trait
//! * [`runner`]    — run solutions, determinism checks, CTE pipeline inspection,
//!   recursive-CTE stepping
//! * [`cte`], [`lexer`], [`sql`] — dialect-agnostic SQL structure
//! * [`viz`]       — results that are grids, rendered as grids
//! * [`aoc`]       — adventofcode.com client (polite, cached, guarded)
//! * [`browser`]   — sign in with the adventofcode.com session your browser already has
//! * [`examples`]  — example inputs with expected answers (scraped or your own)
//! * [`meta`]      — public `day.toml`, private `meta.toml`, the submission guard
//! * [`history`]   — every run recorded in DuckDB, queryable with SQL
//! * [`export`]    — standalone `.sql` and zero-install HTML (DuckDB-Wasm)
//! * [`git`]       — provenance commits, change-aware hooks, bisect support

pub mod aoc;
#[cfg(feature = "browser-login")]
pub mod browser;
pub mod cte;
pub mod engine;
pub mod examples;
pub mod export;
pub mod flow;
pub mod git;
#[cfg(feature = "duckdb")]
pub mod history;
pub mod lexer;
pub mod meta;
pub mod runner;
pub mod scaffold;
pub mod sql;
pub mod viz;
pub mod workspace;

pub use workspace::{DayId, Workspace};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
