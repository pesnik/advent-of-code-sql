use super::{Engine, Input, LoadOrder, QueryResult, Session};
use anyhow::Result;
use rusqlite::{Connection, params, types::ValueRef};

/// SQLite compiled into the binary (version pinned by Cargo.lock).
pub struct SqliteEngine;

impl Engine for SqliteEngine {
    fn name(&self) -> &str {
        "sqlite"
    }

    fn version(&self) -> Result<String> {
        Ok(format!("SQLite {}", rusqlite::version()))
    }

    fn open(&self) -> Result<Box<dyn Session + '_>> {
        let conn = Connection::open_in_memory()?;
        register_helpers(&conn)?;
        Ok(Box::new(SqliteSession { conn }))
    }
}

/// SQLite has no SQL-level CREATE FUNCTION; provide the helper-library functions natively.
fn register_helpers(conn: &Connection) -> Result<()> {
    use rusqlite::functions::FunctionFlags;
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    conn.create_scalar_function("pmod", 2, flags, |ctx| {
        let (a, b): (i64, i64) = (ctx.get(0)?, ctx.get(1)?);
        if b == 0 {
            return Err(rusqlite::Error::UserFunctionError("pmod: division by zero".into()));
        }
        Ok(a.rem_euclid(b))
    })?;
    conn.create_scalar_function("ints", 1, flags, |ctx| {
        let s: String = ctx.get(0)?;
        let mut out = Vec::new();
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let neg = bytes[i] == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
            if bytes[i].is_ascii_digit() || neg {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                out.push(&s[start..i]);
            } else {
                i += 1;
            }
        }
        Ok(format!("[{}]", out.join(",")))
    })?;
    Ok(())
}

pub struct SqliteSession {
    conn: Connection,
}

impl Session for SqliteSession {
    fn load_input(&mut self, input: &Input, order: LoadOrder) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute_batch("CREATE TABLE input (lineno INTEGER, line TEXT);\nCREATE TABLE input_raw (content TEXT);")?;
        {
            let mut stmt = tx.prepare("INSERT INTO input VALUES (?1, ?2)")?;
            for i in input.order(order) {
                stmt.execute(params![(i + 1) as i64, input.lines[i]])?;
            }
        }
        tx.execute("INSERT INTO input_raw VALUES (?1)", params![input.raw])?;
        tx.commit()?;
        Ok(())
    }

    fn execute(&mut self, sql: &str) -> Result<()> {
        self.conn.execute_batch(sql)?;
        Ok(())
    }

    fn query(&mut self, sql: &str, max_rows: usize) -> Result<QueryResult> {
        let mut stmt = self.conn.prepare(sql)?;
        let columns: Vec<String> = stmt.column_names().map(String::from).collect();
        let n = columns.len();
        let mut rows = stmt.query([])?;
        let mut out = QueryResult { columns, ..Default::default() };
        while let Some(row) = rows.next()? {
            if out.rows.len() >= max_rows {
                out.truncated = true;
                break;
            }
            let mut values = Vec::with_capacity(n);
            for i in 0..n {
                values.push(match row.get_ref(i)? {
                    ValueRef::Null => None,
                    ValueRef::Integer(x) => Some(x.to_string()),
                    ValueRef::Real(x) => Some(x.to_string()),
                    ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
                    ValueRef::Blob(b) => {
                        Some(format!("x'{}'", b.iter().map(|x| format!("{x:02x}")).collect::<String>()))
                    }
                });
            }
            out.rows.push(values);
        }
        Ok(out)
    }

    fn explain(&mut self, sql: &str) -> Result<String> {
        let res = self.query(&format!("EXPLAIN QUERY PLAN {sql}"), 10_000)?;
        // columns: id, parent, notused, detail
        let mut depth: std::collections::HashMap<String, usize> = Default::default();
        let mut out = String::new();
        for r in &res.rows {
            let id = r.first().cloned().flatten().unwrap_or_default();
            let parent = r.get(1).cloned().flatten().unwrap_or_default();
            let d = depth.get(&parent).map_or(0, |d| d + 1);
            depth.insert(id, d);
            out.push_str(&format!("{}{}\n", "  ".repeat(d), r.get(3).cloned().flatten().unwrap_or_default()));
        }
        Ok(out)
    }
}
