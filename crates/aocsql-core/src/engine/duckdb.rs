use super::{Engine, Input, LoadOrder, QueryResult, Session};
use anyhow::{Context, Result};
use duckdb::types::Value;
use duckdb::{Connection, params};

/// DuckDB compiled into the binary (version pinned by Cargo.lock).
pub struct DuckDbEngine;

impl Engine for DuckDbEngine {
    fn name(&self) -> &str {
        "duckdb"
    }

    fn version(&self) -> Result<String> {
        let conn = Connection::open_in_memory()?;
        Ok(format!("DuckDB {}", conn.query_row("SELECT version()", [], |r| r.get::<_, String>(0))?))
    }

    fn open(&self) -> Result<Box<dyn Session + '_>> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("SET enable_progress_bar = false;")?;
        Ok(Box::new(DuckDbSession { conn }))
    }
}

pub struct DuckDbSession {
    conn: Connection,
}

impl DuckDbSession {
    pub fn connection(&self) -> &Connection {
        &self.conn
    }
}

impl Session for DuckDbSession {
    fn load_input(&mut self, input: &Input, order: LoadOrder) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE input (lineno INTEGER, line VARCHAR);\nCREATE TABLE input_raw (content VARCHAR);",
        )?;
        {
            let mut app = self.conn.appender("input")?;
            for i in input.order(order) {
                app.append_row(params![(i + 1) as i32, input.lines[i].as_str()])?;
            }
            app.flush()?;
        }
        self.conn.execute("INSERT INTO input_raw VALUES (?)", params![input.raw.as_str()])?;
        Ok(())
    }

    fn execute(&mut self, sql: &str) -> Result<()> {
        self.conn.execute_batch(sql).map_err(duck_err)
    }

    fn query(&mut self, sql: &str, max_rows: usize) -> Result<QueryResult> {
        let mut stmt = self.conn.prepare(sql).map_err(duck_err)?;
        let mut rows = stmt.query([]).map_err(duck_err)?;
        let mut out = QueryResult::default();
        while let Some(row) = rows.next().map_err(duck_err)? {
            if out.rows.len() >= max_rows {
                out.truncated = true;
                break;
            }
            let stmt = row.as_ref();
            let n = stmt.column_count();
            let mut values = Vec::with_capacity(n);
            for i in 0..n {
                let v: Value = row.get(i)?;
                values.push(fmt_value(&v));
            }
            out.rows.push(values);
        }
        drop(rows);
        out.columns = stmt.column_names();
        Ok(out)
    }

    fn explain(&mut self, sql: &str) -> Result<String> {
        let res = self.query(&format!("EXPLAIN ANALYZE {sql}"), 10_000).context("EXPLAIN ANALYZE failed")?;
        Ok(res.rows.iter().filter_map(|r| r.get(1).cloned().flatten()).collect::<Vec<_>>().join("\n"))
    }

    fn set_threads(&mut self, threads: usize) -> Result<bool> {
        self.conn.execute_batch(&format!("SET threads = {threads};"))?;
        Ok(true)
    }
}

pub fn fmt_value(v: &Value) -> Option<String> {
    Some(match v {
        Value::Null => return None,
        Value::Boolean(b) => b.to_string(),
        Value::TinyInt(x) => x.to_string(),
        Value::SmallInt(x) => x.to_string(),
        Value::Int(x) => x.to_string(),
        Value::BigInt(x) => x.to_string(),
        Value::HugeInt(x) => x.to_string(),
        Value::UHugeInt(x) => x.to_string(),
        Value::UTinyInt(x) => x.to_string(),
        Value::USmallInt(x) => x.to_string(),
        Value::UInt(x) => x.to_string(),
        Value::UBigInt(x) => x.to_string(),
        Value::Float(x) => x.to_string(),
        Value::Double(x) => x.to_string(),
        Value::Decimal(d) => d.to_string(),
        Value::Text(s) | Value::Enum(s) => s.clone(),
        Value::Blob(b) => format!("\\x{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
        Value::List(items) | Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(|x| fmt_value(x).unwrap_or_else(|| "NULL".into())).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Struct(fields) => {
            let inner: Vec<String> = fields
                .iter()
                .map(|(k, x)| format!("'{k}': {}", fmt_value(x).unwrap_or_else(|| "NULL".into())))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
        Value::Date32(days) => jiff::civil::date(1970, 1, 1)
            .checked_add(jiff::Span::new().days(*days as i64))
            .map(|d| d.to_string())
            .unwrap_or_else(|_| days.to_string()),
        other => format!("{other:?}"),
    })
}

/// duckdb-rs appends "Error code 1: Unknown error code" to engine messages; keep the message.
fn duck_err(e: duckdb::Error) -> anyhow::Error {
    match e {
        duckdb::Error::DuckDBFailure(_, Some(msg)) => anyhow::anyhow!(msg),
        other => anyhow::anyhow!(other),
    }
}
