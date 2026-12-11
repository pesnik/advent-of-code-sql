//! Engines driven through their CLI: aocsql writes one script to stdin and reads the
//! result from stdout. Lets anyone race ClickHouse, CedarDB, a newer DuckDB, Spark
//! SQL, ... against the built-ins with zero code:
//!
//! ```toml
//! [engines.clickhouse]
//! command = ["clickhouse", "local", "--multiquery", "--format", "TSV"]
//! version_command = ["clickhouse", "local", "--version"]
//! input_ddl = """
//! CREATE TABLE input (lineno Int64, line String) ENGINE = Memory;
//! CREATE TABLE input_raw (content String) ENGINE = Memory;
//! """
//! ```

use super::{Engine, Input, LoadOrder, QueryResult, Session, input_script};
use crate::workspace::ExternalEngineConfig;
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::process::{Command, Stdio};

const MARKER: &str = "__aocsql_result__";

pub struct ExternalEngine {
    name: String,
    cfg: ExternalEngineConfig,
}

impl ExternalEngine {
    pub fn new(name: &str, cfg: ExternalEngineConfig) -> Self {
        Self { name: name.to_string(), cfg }
    }

    fn run(&self, script: &str) -> Result<String> {
        let (prog, args) = self.cfg.command.split_first().context("engine command is empty")?;
        let mut child = Command::new(prog)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting {prog:?} for engine {}", self.name))?;
        child.stdin.take().context("no stdin")?.write_all(script.as_bytes())?;
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!("{} failed ({}):\n{}", self.name, out.status, String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

impl Engine for ExternalEngine {
    fn name(&self) -> &str {
        &self.name
    }

    fn version(&self) -> Result<String> {
        let Some(cmd) = &self.cfg.version_command else { return Ok(format!("{} (unknown version)", self.name)) };
        let (prog, args) = cmd.split_first().context("empty version_command")?;
        let out = Command::new(prog).args(args).output()?;
        Ok(String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").trim().to_string())
    }

    fn open(&self) -> Result<Box<dyn Session + '_>> {
        Ok(Box::new(ExternalSession { engine: self, script: String::new() }))
    }
}

pub struct ExternalSession<'a> {
    engine: &'a ExternalEngine,
    script: String,
}

impl Session for ExternalSession<'_> {
    fn load_input(&mut self, input: &Input, order: LoadOrder) -> Result<()> {
        let _ = order; // physical order is not controllable through a script
        self.script.push_str(&input_script(input, &self.engine.cfg.input_ddl));
        Ok(())
    }

    fn execute(&mut self, sql: &str) -> Result<()> {
        self.script.push_str(sql.trim_end().trim_end_matches(';'));
        self.script.push_str(";\n");
        Ok(())
    }

    fn query(&mut self, sql: &str, max_rows: usize) -> Result<QueryResult> {
        let script = format!("{}SELECT '{MARKER}';\n{};\n", self.script, sql.trim_end().trim_end_matches(';'));
        let stdout = self.engine.run(&script)?;
        let mut lines = stdout.lines().skip_while(|l| l.trim() != MARKER).skip(1);
        let sep = self.engine.cfg.separator.as_str();
        let mut out = QueryResult::default();
        if self.engine.cfg.header {
            out.columns = lines.next().map(|h| h.split(sep).map(str::to_string).collect()).unwrap_or_default();
        }
        for line in lines {
            if out.rows.len() >= max_rows {
                out.truncated = true;
                break;
            }
            out.rows.push(line.split(sep).map(|v| Some(v.to_string())).collect());
        }
        if out.columns.is_empty() {
            let n = out.rows.first().map_or(1, Vec::len);
            out.columns = (1..=n).map(|i| format!("col{i}")).collect();
        }
        Ok(out)
    }

    fn explain(&mut self, sql: &str) -> Result<String> {
        let r = self.query(&format!("EXPLAIN {sql}"), 100_000)?;
        Ok(r.rows
            .iter()
            .map(|r| r.iter().flatten().cloned().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
            .join("\n"))
    }
}
