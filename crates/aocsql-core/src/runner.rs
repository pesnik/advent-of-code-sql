//! Running solutions: input → helper library → setup → part, with per-phase timing.

use crate::cte::{STEP_ALL, WithQuery};
use crate::engine::{Engine, Input, LoadOrder, QueryResult, Session};
use crate::meta::{DataMeta, sha256_hex};
use crate::sql::{Statement, split_statements};
use crate::workspace::{DayId, Workspace};
use anyhow::{Context, Result, anyhow, bail};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct SqlFile {
    pub path: PathBuf,
    pub source: String,
    pub statements: Vec<Statement>,
}

impl SqlFile {
    pub fn load(path: &Path) -> Result<SqlFile> {
        let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Ok(SqlFile::from_source(path, source))
    }

    /// A file from in-memory text (e.g. an unsaved editor buffer); `path` is for messages.
    pub fn from_source(path: &Path, source: String) -> SqlFile {
        let statements = split_statements(&source);
        SqlFile { path: path.to_path_buf(), source, statements }
    }

    fn line_of(&self, offset: usize) -> usize {
        self.source[..offset.min(self.source.len())].matches('\n').count() + 1
    }

    fn run_all(&self, session: &mut dyn Session, ws: &Workspace) -> Result<()> {
        for s in &self.statements {
            session.execute(&s.text).map_err(|e| self.located(ws, s, e))?;
        }
        Ok(())
    }

    /// Prefix an engine error with `file:line` of the statement that caused it.
    pub fn located(&self, ws: &Workspace, s: &Statement, e: anyhow::Error) -> anyhow::Error {
        let rel = self.path.strip_prefix(&ws.root).unwrap_or(&self.path);
        let msg = format!("{e:#}");
        anyhow!("{}:{}: {msg}", rel.display(), self.error_line(s, &msg))
    }

    /// The engine's own position when it reports one (DuckDB/Postgres `LINE n:` counts
    /// from the start of the statement text), else the statement's first line.
    fn error_line(&self, s: &Statement, msg: &str) -> usize {
        msg.split("LINE ")
            .skip(1)
            .find_map(|rest| rest.split_once(':').and_then(|(n, _)| n.trim().parse::<usize>().ok()))
            .filter(|&n| n >= 1)
            .map(|n| self.line_of(s.text_offset) + n - 1)
            .filter(|&l| l <= self.source.lines().count().max(1))
            .unwrap_or_else(|| self.line_of(s.offset))
    }
}

/// A part's solution resolved for one engine.
#[derive(Debug, Clone)]
pub struct Solution {
    pub day: DayId,
    pub part: u8,
    pub engine: String,
    pub setup: Option<SqlFile>,
    pub part_file: SqlFile,
}

impl Solution {
    pub fn load(ws: &Workspace, day: DayId, part: u8, engine: &str) -> Result<Solution> {
        let path = ws.part_file(day, part, engine).with_context(|| {
            format!("no part{part}.sql (or part{part}.{engine}.sql) in {}", ws.day_dir(day).display())
        })?;
        let part_file = SqlFile::load(&path)?;
        if part_file.statements.is_empty() {
            bail!("{} contains no statements", path.display());
        }
        let setup = ws.setup_file(day, engine).map(|p| SqlFile::load(&p)).transpose()?;
        Ok(Solution { day, part, engine: engine.to_string(), setup, part_file })
    }

    /// Like [`Solution::load`] but with the part's SQL given as text (unsaved buffers).
    pub fn from_part_source(ws: &Workspace, day: DayId, part: u8, engine: &str, source: String) -> Result<Solution> {
        let path = ws.part_file(day, part, engine).unwrap_or_else(|| ws.day_dir(day).join(format!("part{part}.sql")));
        let part_file = SqlFile::from_source(&path, source);
        if part_file.statements.is_empty() {
            bail!("the editor contains no statements");
        }
        let setup = ws.setup_file(day, engine).map(|p| SqlFile::load(&p)).transpose()?;
        Ok(Solution { day, part, engine: engine.to_string(), setup, part_file })
    }

    /// Replace the setup with in-memory text (`Some("")` removes it).
    pub fn with_setup_source(mut self, ws: &Workspace, source: Option<String>) -> Solution {
        if let Some(src) = source {
            let path = ws.setup_file(self.day, &self.engine).unwrap_or_else(|| ws.day_dir(self.day).join("setup.sql"));
            let f = SqlFile::from_source(&path, src);
            self.setup = (!f.statements.is_empty()).then_some(f);
        }
        self
    }

    pub fn exists(ws: &Workspace, day: DayId, part: u8, engine: &str) -> bool {
        ws.part_file(day, part, engine).is_some()
    }

    /// The statement whose first row/column is the answer.
    pub fn final_sql(&self) -> &str {
        &self.part_file.statements.last().expect("non-empty").text
    }

    /// Hash of everything that determines the result (lib is hashed separately by callers).
    pub fn fingerprint(&self) -> String {
        let mut s = String::new();
        if let Some(st) = &self.setup {
            s.push_str(&st.source);
        }
        s.push_str(&self.part_file.source);
        sha256_hex(s.as_bytes())[..16].to_string()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Timing {
    pub load: Duration,
    pub lib: Duration,
    pub setup: Duration,
    pub solve: Duration,
}

impl Timing {
    pub fn total(&self) -> Duration {
        self.load + self.lib + self.setup + self.solve
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RunOptions {
    pub order: LoadOrder,
    pub threads: Option<usize>,
    pub max_rows: usize,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self { order: LoadOrder::Natural, threads: None, max_rows: 50 }
    }
}

#[derive(Debug, Clone)]
pub struct RunResult {
    pub answer: Option<String>,
    pub result: QueryResult,
    pub timing: Timing,
}

/// A session with input, helper library and the day's setup already loaded.
pub struct Prepared<'e> {
    pub session: Box<dyn Session + 'e>,
    pub timing: Timing,
}

/// Fresh session with input, helper library and the day's setup (read from disk) loaded.
pub fn prepare<'e>(
    ws: &Workspace,
    engine: &'e dyn Engine,
    day: DayId,
    input: &Input,
    opts: &RunOptions,
) -> Result<Prepared<'e>> {
    let setup = ws.setup_file(day, engine.name()).map(|p| SqlFile::load(&p)).transpose()?;
    prepare_with(ws, engine, setup.as_ref(), input, opts)
}

/// Like [`prepare`] with an explicit setup file (e.g. an unsaved editor buffer).
pub fn prepare_with<'e>(
    ws: &Workspace,
    engine: &'e dyn Engine,
    setup: Option<&SqlFile>,
    input: &Input,
    opts: &RunOptions,
) -> Result<Prepared<'e>> {
    let mut session = engine.open()?;
    let mut timing = Timing::default();
    if let Some(t) = opts.threads {
        session.set_threads(t)?;
    }

    let t = Instant::now();
    session.load_input(input, opts.order).context("loading input")?;
    timing.load = t.elapsed();

    let t = Instant::now();
    for f in ws.lib_files(engine.name()) {
        SqlFile::load(&f)?.run_all(session.as_mut(), ws)?;
    }
    timing.lib = t.elapsed();

    let t = Instant::now();
    if let Some(f) = setup {
        f.run_all(session.as_mut(), ws)?;
    }
    timing.setup = t.elapsed();

    Ok(Prepared { session, timing })
}

pub fn run(ws: &Workspace, engine: &dyn Engine, sol: &Solution, input: &Input, opts: &RunOptions) -> Result<RunResult> {
    let Prepared { mut session, mut timing } = prepare_with(ws, engine, sol.setup.as_ref(), input, opts)?;
    let (last, prefix) = sol.part_file.statements.split_last().expect("non-empty");
    let t = Instant::now();
    for s in prefix {
        session.execute(&s.text).map_err(|e| sol.part_file.located(ws, s, e))?;
    }
    let result = session.query(&last.text, opts.max_rows).map_err(|e| sol.part_file.located(ws, last, e))?;
    timing.solve = t.elapsed();
    let answer = result.scalar().map(|s| s.trim().to_string());
    Ok(RunResult { answer, result, timing })
}

/// One input with its expected answers.
#[derive(Debug, Clone)]
pub struct Case {
    /// `input` or `example 1`, ...
    pub label: String,
    pub input: Input,
    pub expected: [Option<String>; 2],
    pub is_real: bool,
}

impl Case {
    pub fn expected(&self, part: u8) -> Option<&str> {
        self.expected.get(part as usize - 1).and_then(|e| e.as_deref())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputSel {
    Real,
    Example(usize),
    File(PathBuf),
}

pub fn case(ws: &Workspace, day: DayId, sel: &InputSel) -> Result<Case> {
    let meta = DataMeta::load(&ws.meta_path(day))?;
    match sel {
        InputSel::Real => {
            let path = ws.input_path(day);
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("no input at {} (fetch it with `aocsql fetch {day}`)", path.display()))?;
            Ok(Case {
                label: "input".into(),
                input: Input::new(&text),
                expected: [meta.answers.part1.clone(), meta.answers.part2.clone()],
                is_real: true,
            })
        }
        InputSel::Example(n) => {
            let ex = meta
                .examples
                .get(n.saturating_sub(1))
                .with_context(|| format!("no example {n} in {}", ws.meta_path(day).display()))?;
            let path = ws.day_data_dir(day).join(&ex.file);
            let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
            Ok(Case {
                label: format!("example {n}"),
                input: Input::new(&text),
                expected: [ex.part1.clone(), ex.part2.clone()],
                is_real: false,
            })
        }
        InputSel::File(path) => {
            let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            Ok(Case {
                label: path.display().to_string(),
                input: Input::new(&text),
                expected: [None, None],
                is_real: false,
            })
        }
    }
}

/// Every example plus the real input (when present).
pub fn cases(ws: &Workspace, day: DayId) -> Result<Vec<Case>> {
    let meta = DataMeta::load(&ws.meta_path(day))?;
    let mut out = Vec::new();
    for n in 1..=meta.examples.len() {
        out.push(case(ws, day, &InputSel::Example(n))?);
    }
    if ws.input_path(day).is_file() {
        out.push(case(ws, day, &InputSel::Real)?);
    }
    Ok(out)
}

/// A determinism-check variant: its label and the answer (or error) it produced.
pub type Variant = (String, Result<Option<String>, String>);

/// Run the same solution with different physical input orders and thread counts.
/// Disagreement means the solution relies on unspecified row order — a classic
/// SQL bug that passes the example and fails (or flakes) on the real input.
pub fn determinism_check(ws: &Workspace, engine: &dyn Engine, sol: &Solution, input: &Input) -> Result<Vec<Variant>> {
    let variants = [
        ("natural order", RunOptions::default()),
        ("reversed, 1 thread", RunOptions { order: LoadOrder::Reversed, threads: Some(1), ..Default::default() }),
        ("shuffled", RunOptions { order: LoadOrder::Shuffled(0x5EED_A0C0), ..Default::default() }),
        (
            "shuffled, 1 thread",
            RunOptions { order: LoadOrder::Shuffled(0xC0FF_EE11), threads: Some(1), ..Default::default() },
        ),
    ];
    Ok(variants
        .into_iter()
        .map(|(label, opts)| {
            (label.to_string(), run(ws, engine, sol, input, &opts).map(|r| r.answer).map_err(|e| format!("{e:#}")))
        })
        .collect())
}

// ---------------------------------------------------------------------------
// Pipeline inspection

#[derive(Debug, Clone)]
pub struct CteReport {
    pub name: String,
    pub rows: Option<u64>,
    /// Time to compute this CTE including everything it depends on.
    pub cumulative: Duration,
    pub sample: QueryResult,
    pub recursive: bool,
    pub error: Option<String>,
}

pub fn inspect(session: &mut dyn Session, sql: &str, sample_rows: usize) -> Result<Vec<CteReport>> {
    let wq = WithQuery::parse(sql).context("the statement has no WITH clause to inspect")?;
    let mut out = Vec::new();
    for (i, cte) in wq.ctes.iter().enumerate() {
        let t = Instant::now();
        let count = session.query(&wq.probe(i, "SELECT count(*) FROM {cte}"), 1);
        let cumulative = t.elapsed();
        let (rows, error) = match count {
            Ok(r) => (r.scalar().and_then(|s| s.parse().ok()), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        let sample = if error.is_none() {
            session
                .query(&wq.probe(i, &format!("SELECT * FROM {{cte}} LIMIT {sample_rows}")), sample_rows)
                .unwrap_or_default()
        } else {
            QueryResult::default()
        };
        out.push(CteReport {
            name: cte.name.clone(),
            rows,
            cumulative,
            sample,
            recursive: wq.step_plan(i).is_some(),
            error,
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Recursive CTE stepping

#[derive(Debug, Clone)]
pub struct Iteration {
    pub n: usize,
    pub rows: u64,
    pub elapsed: Duration,
    pub sample: QueryResult,
}

#[derive(Debug, Clone)]
pub struct StepReport {
    pub cte: String,
    pub iterations: Vec<Iteration>,
    pub total_rows: u64,
    pub converged: bool,
    pub using_key: bool,
    pub distinct: bool,
}

/// Execute recursive CTE `cte` of `sql` one iteration at a time. `on_iter` sees each
/// iteration as it is produced (return false to stop early).
pub fn step(
    session: &mut dyn Session,
    sql: &str,
    cte: &str,
    max_iterations: usize,
    sample_rows: usize,
    mut on_iter: impl FnMut(&Iteration) -> bool,
) -> Result<StepReport> {
    let wq = WithQuery::parse(sql).context("the statement has no WITH clause")?;
    let idx = wq.find(cte).with_context(|| {
        let names: Vec<_> = wq.ctes.iter().map(|c| c.name.as_str()).collect();
        format!("no CTE named {cte:?}; available: {names:?}")
    })?;
    let plan = wq
        .step_plan(idx)
        .with_context(|| format!("{cte} is not recursive (expected `anchor UNION [ALL] term` referencing itself)"))?;

    let tables = ["__aocsql_w0", "__aocsql_w1"];
    let mut iterations = Vec::new();
    let mut converged = false;

    let observe = |session: &mut dyn Session, table: &str, n: usize, t: Instant| -> Result<Iteration> {
        let elapsed = t.elapsed();
        let rows = session
            .query(&format!("SELECT count(*) FROM {table}"), 1)?
            .scalar()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let sample = session.query(&format!("SELECT * FROM {table} LIMIT {sample_rows}"), sample_rows)?;
        Ok(Iteration { n, rows, elapsed, sample })
    };

    let t = Instant::now();
    session.execute(&plan.anchor_sql(tables[0])).context("running the anchor term")?;
    let it = observe(session, tables[0], 0, t)?;
    let keep_going = on_iter(&it);
    iterations.push(it);

    if keep_going {
        for n in 1..=max_iterations {
            let (prev, into) = (tables[(n - 1) % 2], tables[n % 2]);
            let t = Instant::now();
            session.execute(&plan.step_sql(prev, into)).with_context(|| format!("running iteration {n}"))?;
            let it = observe(session, into, n, t)?;
            if it.rows == 0 {
                converged = true;
                break;
            }
            session.execute(&plan.accumulate_sql(into))?;
            let go = on_iter(&it);
            iterations.push(it);
            if !go {
                break;
            }
        }
    }
    let total_rows = session
        .query(&format!("SELECT count(*) FROM {STEP_ALL}"), 1)?
        .scalar()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    Ok(StepReport {
        cte: wq.ctes[idx].name.clone(),
        iterations,
        total_rows,
        converged,
        using_key: plan.using_key,
        distinct: plan.distinct,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_line_prefers_engine_position() {
        let src = "-- header\n\nWITH a AS (\n  SELECT 1\n)\nSELECT nope\nFROM a;\n";
        let f = SqlFile::from_source(Path::new("part1.sql"), src.to_string());
        let s = &f.statements[0];
        // Text starts at the header comment (line 1); DuckDB counts from there.
        assert_eq!(f.error_line(s, "Binder Error: ...\n\nLINE 6: SELECT nope"), 6);
        // No engine position: the statement's first real line.
        assert_eq!(f.error_line(s, "syntax error"), 3);
        // Nonsense positions fall back too.
        assert_eq!(f.error_line(s, "LINE 99: x"), 3);
    }
}
