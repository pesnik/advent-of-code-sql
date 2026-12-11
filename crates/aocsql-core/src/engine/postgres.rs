//! PostgreSQL, either embedded (a pinned server aocsql downloads, initializes in a
//! throw-away data directory, and stops on exit) or external (`DATABASE_URL`).
//!
//! Every session runs inside a transaction that is rolled back at the end, in its
//! own schema, so runs never leave anything behind and can run concurrently.

use super::{Engine, Input, LoadOrder, QueryResult, Session};
use crate::workspace::{PostgresConfig, Workspace};
use anyhow::{Context, Result, anyhow, bail};
use postgres::{Client, NoTls, SimpleQueryMessage};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct PostgresEngine {
    cfg: PostgresConfig,
    /// Started server / URL, or the startup error (cached so a broken setup fails fast).
    running: Mutex<Option<Result<Running, String>>>,
}

struct Running {
    url: String,
    #[cfg(feature = "postgres-embedded")]
    _server: Option<postgresql_embedded::blocking::PostgreSQL>,
}

#[cfg(feature = "postgres-embedded")]
const HINT: &str = "hint: retry when online (the build is cached in ~/.theseus afterwards), raise AOCSQL_PG_SETUP_TIMEOUT, \
or use an existing server: DATABASE_URL=postgresql://user@localhost/db (postgres.mode = \"external\")";

/// The pinned build is listed through GitHub's API, which allows 60 anonymous requests an
/// hour per network address; on shared networks (offices, carriers) that runs out.
#[cfg(feature = "postgres-embedded")]
const RATE_LIMIT_HINT: &str = "hint: GitHub turned the download away (403): it allows 60 anonymous requests an hour per \
network address, and shared networks run out. Sign the download in with a GitHub token: \
`export GITHUB_TOKEN=$(gh auth token)` (or any token; no scopes needed), then run it again. \
Only the first run downloads; the build is cached in ~/.theseus";

#[cfg(feature = "postgres-embedded")]
fn rate_limited(msg: &str) -> bool {
    msg.contains("403") || msg.to_ascii_lowercase().contains("rate limit")
}

impl PostgresEngine {
    pub fn new(ws: &Workspace) -> Result<Self> {
        Ok(Self { cfg: ws.config.postgres.clone(), running: Mutex::new(None) })
    }

    fn url(&self) -> Result<String> {
        let mut guard = self.running.lock().map_err(|_| anyhow!("postgres engine lock poisoned"))?;
        if guard.is_none() {
            *guard = Some(self.start().map_err(|e| format!("{e:#}")));
        }
        match guard.as_ref().expect("set above") {
            Ok(r) => Ok(r.url.clone()),
            Err(e) => Err(anyhow!("{e}")),
        }
    }

    fn start(&self) -> Result<Running> {
        if let Ok(url) = std::env::var("DATABASE_URL") {
            return Ok(Running {
                url,
                #[cfg(feature = "postgres-embedded")]
                _server: None,
            });
        }
        match self.cfg.mode.as_str() {
            "external" => {
                let url =
                    self.cfg.url.clone().context("postgres.mode = \"external\" needs postgres.url or DATABASE_URL")?;
                Ok(Running {
                    url,
                    #[cfg(feature = "postgres-embedded")]
                    _server: None,
                })
            }
            "embedded" => self.start_embedded(),
            other => bail!("unknown postgres.mode {other:?} (expected \"embedded\" or \"external\")"),
        }
    }

    #[cfg(feature = "postgres-embedded")]
    fn start_embedded(&self) -> Result<Running> {
        use postgresql_embedded::{Settings, VersionReq, blocking::PostgreSQL};
        let mut settings = Settings::new();
        settings.version = VersionReq::parse(&self.cfg.version)
            .with_context(|| format!("invalid postgres.version {:?}", self.cfg.version))?;
        settings.temporary = true;
        settings.timeout = Some(std::time::Duration::from_secs(60));
        for (k, v) in [("fsync", "off"), ("synchronous_commit", "off"), ("full_page_writes", "off")] {
            settings.configuration.insert(k.into(), v.into());
        }
        // The first run downloads a pinned build. postgresql_embedded has no network
        // timeout, so bound the whole setup: a hung download must not hang aocsql.
        let limit = std::env::var("AOCSQL_PG_SETUP_TIMEOUT").ok().and_then(|s| s.parse().ok()).unwrap_or(180u64);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> Result<(String, PostgreSQL)> {
                let mut server = PostgreSQL::new(settings);
                server
                    .setup()
                    .context("setting up embedded PostgreSQL (first run downloads a pinned build from GitHub)")?;
                server.start().context("starting embedded PostgreSQL")?;
                if !server.database_exists("aocsql")? {
                    server.create_database("aocsql")?;
                }
                Ok((server.settings().url("aocsql"), server))
            })();
            let _ = tx.send(result);
        });
        match rx.recv_timeout(std::time::Duration::from_secs(limit)) {
            Ok(Ok((url, server))) => Ok(Running { url, _server: Some(server) }),
            Ok(Err(e)) if rate_limited(&format!("{e:#}")) => Err(e.context(RATE_LIMIT_HINT)),
            Ok(Err(e)) => Err(e.context(HINT)),
            Err(_) => {
                bail!("embedded PostgreSQL setup did not finish within {limit}s (is github.com reachable?)\n{HINT}")
            }
        }
    }

    #[cfg(not(feature = "postgres-embedded"))]
    fn start_embedded(&self) -> Result<Running> {
        bail!("this build has no embedded PostgreSQL; set postgres.mode = \"external\" and DATABASE_URL")
    }
}

impl Engine for PostgresEngine {
    fn name(&self) -> &str {
        "postgres"
    }

    fn version(&self) -> Result<String> {
        let mut s = self.open()?;
        let r = s.query("SELECT version()", 1)?;
        Ok(r.scalar().unwrap_or("?").split(" on ").next().unwrap_or("?").to_string())
    }

    fn open(&self) -> Result<Box<dyn Session + '_>> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let url = self.url()?;
        let mut client = Client::connect(&url, NoTls).map_err(pg_err).context("connecting to PostgreSQL")?;
        let schema = format!("aocsql_run_{}_{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        client
            .batch_execute(&format!(
                "BEGIN; CREATE SCHEMA {schema}; SET LOCAL search_path TO {schema}, public; SET LOCAL client_min_messages = warning;"
            ))
            .map_err(pg_err)?;
        Ok(Box::new(PgSession { client }))
    }
}

pub struct PgSession {
    client: Client,
}

impl PgSession {
    /// Run `f` inside a savepoint so one failing statement doesn't poison the session.
    fn guarded<T>(&mut self, f: impl FnOnce(&mut Client) -> Result<T>) -> Result<T> {
        self.client.batch_execute("SAVEPOINT aocsql_sp").map_err(pg_err)?;
        match f(&mut self.client) {
            Ok(v) => {
                self.client.batch_execute("RELEASE SAVEPOINT aocsql_sp").map_err(pg_err)?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.client.batch_execute("ROLLBACK TO SAVEPOINT aocsql_sp");
                Err(e)
            }
        }
    }
}

impl Drop for PgSession {
    fn drop(&mut self) {
        let _ = self.client.batch_execute("ROLLBACK");
    }
}

impl Session for PgSession {
    fn load_input(&mut self, input: &Input, order: LoadOrder) -> Result<()> {
        let idx = input.order(order);
        let nos: Vec<i32> = idx.iter().map(|&i| (i + 1) as i32).collect();
        let lines: Vec<&str> = idx.iter().map(|&i| input.lines[i].as_str()).collect();
        self.guarded(|c| {
            c.batch_execute("CREATE TABLE input (lineno integer, line text); CREATE TABLE input_raw (content text);")
                .map_err(pg_err)?;
            c.execute("INSERT INTO input SELECT * FROM unnest($1::int[], $2::text[])", &[&nos, &lines])
                .map_err(pg_err)?;
            c.execute("INSERT INTO input_raw VALUES ($1)", &[&input.raw]).map_err(pg_err)?;
            Ok(())
        })
    }

    fn execute(&mut self, sql: &str) -> Result<()> {
        self.guarded(|c| c.batch_execute(sql).map_err(pg_err))
    }

    fn query(&mut self, sql: &str, max_rows: usize) -> Result<QueryResult> {
        self.guarded(|c| {
            let msgs = c.simple_query(sql).map_err(pg_err)?;
            let mut out = QueryResult::default();
            for m in msgs {
                match m {
                    SimpleQueryMessage::RowDescription(cols) => {
                        out = QueryResult {
                            columns: cols.iter().map(|c| c.name().to_string()).collect(),
                            ..Default::default()
                        };
                    }
                    SimpleQueryMessage::Row(row) => {
                        if out.columns.is_empty() {
                            out.columns = row.columns().iter().map(|c| c.name().to_string()).collect();
                        }
                        if out.rows.len() >= max_rows {
                            out.truncated = true;
                            continue;
                        }
                        out.rows.push((0..row.len()).map(|i| row.get(i).map(str::to_string)).collect());
                    }
                    _ => {}
                }
            }
            Ok(out)
        })
    }

    fn explain(&mut self, sql: &str) -> Result<String> {
        let r = self.query(&format!("EXPLAIN (ANALYZE, BUFFERS) {sql}"), 100_000)?;
        Ok(r.rows.iter().filter_map(|r| r.first().cloned().flatten()).collect::<Vec<_>>().join("\n"))
    }

    fn set_threads(&mut self, threads: usize) -> Result<bool> {
        let workers = threads.saturating_sub(1);
        self.execute(&format!("SET LOCAL max_parallel_workers_per_gather = {workers}"))?;
        Ok(true)
    }
}

/// postgres::Error's Display is just "db error"; surface the server's message.
fn pg_err(e: postgres::Error) -> anyhow::Error {
    match e.as_db_error() {
        Some(db) => {
            let mut msg = format!("{}: {}", db.severity(), db.message());
            if let Some(d) = db.detail() {
                msg.push_str(&format!("\nDETAIL: {d}"));
            }
            if let Some(h) = db.hint() {
                msg.push_str(&format!("\nHINT: {h}"));
            }
            if let Some(postgres::error::ErrorPosition::Original(p)) = db.position() {
                msg.push_str(&format!("\n(at character {p})"));
            }
            anyhow!(msg)
        }
        None => anyhow!(e),
    }
}
