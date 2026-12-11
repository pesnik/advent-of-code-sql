//! Every run is recorded in a local DuckDB database (`.aocsql/history.duckdb`), so
//! your own performance history is just another table to query with SQL:
//!
//! ```sql
//! SELECT year, day, part, engine, min(solve_ms) FROM runs GROUP BY ALL ORDER BY ALL;
//! ```

use crate::engine::QueryResult;
use crate::engine::duckdb::fmt_value;
use crate::workspace::{DayId, Workspace};
use anyhow::Result;
use duckdb::{Connection, params, types::Value};
use std::collections::HashMap;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS runs (
    ts             TIMESTAMPTZ DEFAULT current_timestamp,
    year           INTEGER,
    day            INTEGER,
    part           INTEGER,
    engine         VARCHAR,
    engine_version VARCHAR,
    input          VARCHAR,   -- 'input' | 'example N' | path
    input_sha      VARCHAR,
    answer         VARCHAR,
    verdict        VARCHAR,   -- 'pass' | 'fail' | 'unknown' | 'error'
    solve_ms       DOUBLE,
    total_ms       DOUBLE,
    sql_sha        VARCHAR,
    git_rev        VARCHAR,
    tool_version   VARCHAR,
    kind           VARCHAR    -- 'run' | 'test' | 'bench' | 'watch'
);";

#[derive(Debug, Clone, Default)]
pub struct RunRecord {
    pub day: Option<DayId>,
    pub part: u8,
    pub engine: String,
    pub engine_version: String,
    pub input: String,
    pub input_sha: String,
    pub answer: Option<String>,
    pub verdict: String,
    pub solve_ms: f64,
    pub total_ms: f64,
    pub sql_sha: String,
    pub kind: String,
}

pub struct History {
    conn: Connection,
    git_rev: Option<String>,
}

impl History {
    pub fn open(ws: &Workspace) -> Result<History> {
        let dir = ws.state_dir();
        std::fs::create_dir_all(&dir)?;
        let conn = Connection::open(dir.join("history.duckdb"))?;
        conn.execute_batch(SCHEMA)?;
        let git_rev = std::process::Command::new("git")
            .args(["rev-parse", "--short", "HEAD"])
            .current_dir(&ws.root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        Ok(History { conn, git_rev })
    }

    pub fn record(&self, r: &RunRecord) -> Result<()> {
        let (y, d) = r.day.map_or((None, None), |d| (Some(d.year as i32), Some(d.day as i32)));
        self.conn.execute(
            "INSERT INTO runs (year, day, part, engine, engine_version, input, input_sha, answer, verdict,
                               solve_ms, total_ms, sql_sha, git_rev, tool_version, kind)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                y,
                d,
                r.part as i32,
                r.engine,
                r.engine_version,
                r.input,
                r.input_sha,
                r.answer,
                r.verdict,
                r.solve_ms,
                r.total_ms,
                r.sql_sha,
                self.git_rev,
                env!("CARGO_PKG_VERSION"),
                r.kind
            ],
        )?;
        Ok(())
    }

    pub fn query(&self, sql: &str, max_rows: usize) -> Result<QueryResult> {
        let mut stmt = self.conn.prepare(sql)?;
        let mut rows = stmt.query([])?;
        let mut out = QueryResult::default();
        while let Some(row) = rows.next()? {
            if out.rows.len() >= max_rows {
                out.truncated = true;
                break;
            }
            let n = row.as_ref().column_count();
            out.rows.push((0..n).map(|i| row.get::<_, Value>(i).ok().and_then(|v| fmt_value(&v))).collect());
        }
        drop(rows);
        out.columns = stmt.column_names();
        Ok(out)
    }

    /// Best solve time (ms) on the real input per (day, part, engine) for passing runs.
    pub fn best_times(&self) -> Result<HashMap<(DayId, u8, String), f64>> {
        let r = self.query(
            "SELECT year, day, part, engine, min(solve_ms) FROM runs
             WHERE input = 'input' AND verdict IN ('pass', 'unknown') GROUP BY ALL",
            100_000,
        )?;
        let mut out = HashMap::new();
        for row in r.rows {
            let get = |i: usize| row.get(i).cloned().flatten().unwrap_or_default();
            if let (Ok(y), Ok(d), Ok(p), Ok(ms)) = (get(0).parse(), get(1).parse(), get(2).parse(), get(4).parse())
                && let Ok(day) = DayId::new(y, d)
            {
                out.insert((day, p, get(3)), ms);
            }
        }
        Ok(out)
    }
}
