//! SQL engines behind one small trait.
//!
//! Built-in engines are *embedded and pinned* — DuckDB and SQLite are compiled into
//! the binary, PostgreSQL is a pinned server that aocsql downloads and manages — so a
//! solution's result depends on `Cargo.lock`, not on whatever happens to be installed.
//! Any other engine can be plugged in through `[engines.<name>]` (a CLI that reads a
//! script on stdin), e.g. clickhouse-local, a different duckdb build, sqlite3, psql.

use crate::workspace::Workspace;
use anyhow::{Result, bail};

#[cfg(feature = "duckdb")]
pub mod duckdb;
pub mod external;
#[cfg(feature = "postgres")]
pub mod postgres;
#[cfg(feature = "sqlite")]
pub mod sqlite;

pub const BUILTIN: &[&str] = &["duckdb", "postgres", "sqlite"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueryResult {
    pub columns: Vec<String>,
    /// Text rendering of each value; None is SQL NULL.
    pub rows: Vec<Vec<Option<String>>>,
    /// True when more rows existed than were fetched.
    pub truncated: bool,
}

impl QueryResult {
    pub fn scalar(&self) -> Option<&str> {
        self.rows.first().and_then(|r| r.first()).and_then(|v| v.as_deref())
    }
}

/// The puzzle input as seen by SQL: `input(lineno, line)` and `input_raw(content)`.
#[derive(Debug, Clone)]
pub struct Input {
    /// Whole input with trailing newlines removed and CRLF normalized.
    pub raw: String,
    pub lines: Vec<String>,
}

impl Input {
    pub fn new(text: &str) -> Input {
        let normalized = text.replace("\r\n", "\n");
        let raw = normalized.trim_end_matches('\n').to_string();
        let lines = if raw.is_empty() { Vec::new() } else { raw.split('\n').map(str::to_string).collect() };
        Input { raw, lines }
    }

    /// Physical insertion order of the lines; `lineno` is always the true line number.
    /// Changing the order flushes out solutions relying on implicit row order.
    pub fn order(&self, order: LoadOrder) -> Vec<usize> {
        let mut idx: Vec<usize> = (0..self.lines.len()).collect();
        match order {
            LoadOrder::Natural => {}
            LoadOrder::Reversed => idx.reverse(),
            LoadOrder::Shuffled(seed) => {
                // xorshift64* Fisher–Yates: deterministic, dependency-free.
                let mut s = seed | 1;
                for i in (1..idx.len()).rev() {
                    s ^= s >> 12;
                    s ^= s << 25;
                    s ^= s >> 27;
                    let r = s.wrapping_mul(0x2545_F491_4F6C_DD1D);
                    idx.swap(i, (r % (i as u64 + 1)) as usize);
                }
            }
        }
        idx
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoadOrder {
    #[default]
    Natural,
    Reversed,
    Shuffled(u64),
}

pub trait Session {
    /// Create and fill `input` / `input_raw`.
    fn load_input(&mut self, input: &Input, order: LoadOrder) -> Result<()>;
    /// Execute one or more statements, discarding results.
    fn execute(&mut self, sql: &str) -> Result<()>;
    /// Run a single query and fetch up to `max_rows` rows.
    fn query(&mut self, sql: &str, max_rows: usize) -> Result<QueryResult>;
    /// Execution profile / plan of a query, as text.
    fn explain(&mut self, sql: &str) -> Result<String>;
    /// Limit parallelism, if the engine supports it (used by the determinism check).
    fn set_threads(&mut self, _threads: usize) -> Result<bool> {
        Ok(false)
    }
}

pub trait Engine {
    fn name(&self) -> &str;
    fn version(&self) -> Result<String>;
    fn open(&self) -> Result<Box<dyn Session + '_>>;
}

/// Names of all engines usable in this workspace (built-ins compiled in + configured).
pub fn available(ws: &Workspace) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    #[cfg(feature = "duckdb")]
    out.push("duckdb".into());
    #[cfg(feature = "postgres")]
    out.push("postgres".into());
    #[cfg(feature = "sqlite")]
    out.push("sqlite".into());
    out.extend(ws.config.engines.keys().cloned());
    out
}

pub fn open(ws: &Workspace, name: &str) -> Result<Box<dyn Engine>> {
    if let Some(cfg) = ws.config.engines.get(name) {
        return Ok(Box::new(external::ExternalEngine::new(name, cfg.clone())));
    }
    match name {
        #[cfg(feature = "duckdb")]
        "duckdb" => Ok(Box::new(duckdb::DuckDbEngine)),
        #[cfg(feature = "sqlite")]
        "sqlite" => Ok(Box::new(sqlite::SqliteEngine)),
        #[cfg(feature = "postgres")]
        "postgres" => Ok(Box::new(postgres::PostgresEngine::new(ws)?)),
        other if BUILTIN.contains(&other) => bail!("engine {other:?} was not compiled into this build"),
        other => bail!("unknown engine {other:?}; built-ins: {BUILTIN:?}; or configure [engines.{other}] in aoc.toml"),
    }
}

/// Portable SQL script creating and filling the input tables. Used by external
/// engines, `aocsql shell` and `aocsql export`.
pub fn input_script(input: &Input, ddl: &str) -> String {
    use crate::sql::quote_literal;
    let mut s = String::with_capacity(input.raw.len() * 2 + 256);
    s.push_str(ddl.trim_end());
    s.push('\n');
    for chunk in input.lines.chunks(500).enumerate() {
        let (c, lines) = chunk;
        s.push_str("INSERT INTO input VALUES\n");
        let rows: Vec<String> =
            lines.iter().enumerate().map(|(i, l)| format!("({}, {})", c * 500 + i + 1, quote_literal(l))).collect();
        s.push_str(&rows.join(",\n"));
        s.push_str(";\n");
    }
    s.push_str(&format!("INSERT INTO input_raw VALUES ({});\n", quote_literal(&input.raw)));
    s
}

pub const PORTABLE_INPUT_DDL: &str =
    "CREATE TABLE input (lineno INTEGER, line VARCHAR);\nCREATE TABLE input_raw (content VARCHAR);";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_normalization() {
        let i = Input::new("a\r\nb\n\nc\n\n");
        assert_eq!(i.raw, "a\nb\n\nc");
        assert_eq!(i.lines, vec!["a", "b", "", "c"]);
        assert!(Input::new("").lines.is_empty());
    }

    #[test]
    fn orders_are_permutations() {
        let i = Input::new("1\n2\n3\n4\n5\n6\n7");
        for o in [LoadOrder::Natural, LoadOrder::Reversed, LoadOrder::Shuffled(42)] {
            let mut v = i.order(o);
            v.sort();
            assert_eq!(v, (0..7).collect::<Vec<_>>());
        }
        assert_ne!(i.order(LoadOrder::Shuffled(42)), i.order(LoadOrder::Natural));
    }

    #[test]
    fn script_escapes() {
        let s = input_script(&Input::new("it's\nok"), PORTABLE_INPUT_DDL);
        assert!(s.contains("(1, 'it''s')"));
        assert!(s.contains("INSERT INTO input_raw VALUES ('it''s\nok')"));
    }
}
