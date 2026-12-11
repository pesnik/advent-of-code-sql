//! Shareable artifacts that need *nothing* installed.
//!
//! * [`standalone_sql`] — one script (input DDL + optional data + helper lib + setup +
//!   part) runnable with any engine CLI: `duckdb < day01-part1.sql`.
//! * [`html`] — one self-contained page that runs the solution in the browser with a
//!   pinned DuckDB-Wasm. Paste your own input, get your answers.

use crate::engine::{Input, PORTABLE_INPUT_DDL, input_script};
use crate::meta::DayInfo;
use crate::runner::SqlFile;
use crate::workspace::{DayId, Workspace};
use anyhow::{Context, Result};

/// Pinned DuckDB-Wasm used by HTML exports (npm `@duckdb/duckdb-wasm`).
pub const DUCKDB_WASM_VERSION: &str = "1.33.1-dev57.0";

/// (helper-library statements, setup statements, [part1, part2] files)
type DaySql = (Vec<String>, Vec<String>, Vec<Option<SqlFile>>);

fn parts_sql(ws: &Workspace, day: DayId, engine: &str) -> Result<DaySql> {
    let mut lib = Vec::new();
    for f in ws.lib_files(engine) {
        lib.extend(SqlFile::load(&f)?.statements.into_iter().map(|s| s.text));
    }
    let setup = match ws.setup_file(day, engine) {
        Some(p) => SqlFile::load(&p)?.statements.into_iter().map(|s| s.text).collect(),
        None => Vec::new(),
    };
    let parts = [1u8, 2]
        .iter()
        .map(|&p| ws.part_file(day, p, engine).map(|f| SqlFile::load(&f)).transpose())
        .collect::<Result<_>>()?;
    Ok((lib, setup, parts))
}

pub fn standalone_sql(ws: &Workspace, day: DayId, part: u8, engine: &str, input: Option<&Input>) -> Result<String> {
    let (lib, setup, parts) = parts_sql(ws, day, engine)?;
    let sol = parts[part as usize - 1].as_ref().with_context(|| format!("no part {part} solution for {day}"))?;
    let mut s = format!(
        "-- Advent of Code {day} part {part} — exported by aocsql {} for engine {engine}\n\
         -- Tables: input(lineno, line), input_raw(content). The final statement prints the answer.\n\n",
        env!("CARGO_PKG_VERSION")
    );
    match input {
        Some(i) => s.push_str(&input_script(i, PORTABLE_INPUT_DDL)),
        None => s.push_str(
            "-- Load your input first, e.g. in DuckDB:\n\
             -- CREATE TABLE input_raw AS SELECT rtrim(content, chr(10)) AS content FROM read_text('input.txt');\n\
             -- CREATE TABLE input AS SELECT generate_subscripts(l, 1)::INTEGER AS lineno, unnest(l) AS line\n\
             --   FROM (SELECT string_split(content, chr(10)) AS l FROM input_raw);\n\n",
        ),
    }
    for (title, stmts) in [("helper library", lib), ("setup", setup)] {
        if !stmts.is_empty() {
            s.push_str(&format!("\n-- ---- {title} ----\n"));
            for st in stmts {
                s.push_str(&st);
                s.push_str(";\n");
            }
        }
    }
    s.push_str(&format!("\n-- ---- part {part} ----\n"));
    for st in &sol.statements {
        s.push_str(&st.text);
        s.push_str(";\n");
    }
    Ok(s)
}

pub fn html(ws: &Workspace, day: DayId) -> Result<String> {
    let (lib, setup, parts) = parts_sql(ws, day, "duckdb")?;
    let info = DayInfo::load(&ws.day_dir(day).join("day.toml"))?;
    let title = info.title.unwrap_or_default();
    let part_stmts: Vec<Vec<String>> = parts
        .iter()
        .map(|p| p.as_ref().map(|f| f.statements.iter().map(|s| s.text.clone()).collect()).unwrap_or_default())
        .collect();
    let sources: Vec<String> = parts.iter().map(|p| p.as_ref().map(|f| f.source.clone()).unwrap_or_default()).collect();
    let payload = serde_json::json!({ "lib": lib, "setup": setup, "parts": part_stmts });
    let esc = |s: &str| html_escape::encode_text(s).into_owned();

    Ok(HTML_TEMPLATE
        .replace("{{TITLE}}", &esc(&format!("AoC {day} — {title}")))
        .replace("{{HEADING}}", &esc(&format!("Advent of Code {} · Day {} — {title}", day.year, day.day)))
        .replace("{{URL}}", &day.url())
        .replace("{{WASM}}", DUCKDB_WASM_VERSION)
        .replace("{{TOOL}}", env!("CARGO_PKG_VERSION"))
        .replace("{{SRC1}}", &esc(&sources[0]))
        .replace("{{SRC2}}", &esc(&sources[1]))
        // JSON inside <script>: neutralize "</script>".
        .replace("{{PAYLOAD}}", &payload.to_string().replace("</", "<\\/")))
}

const HTML_TEMPLATE: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{{TITLE}}</title>
<style>
  :root { color-scheme: light dark; --fg:#1d1d1f; --bg:#fbfbfa; --muted:#6b6b6b; --accent:#0a7d5a; --line:#e3e3e0; --code:#f2f2ef; }
  @media (prefers-color-scheme: dark) { :root { --fg:#e9e9e6; --bg:#141413; --muted:#9a9a96; --accent:#4cc79a; --line:#2c2c2a; --code:#1d1d1b; } }
  * { box-sizing: border-box; }
  body { margin: 0; font: 15px/1.5 ui-sans-serif, system-ui, sans-serif; color: var(--fg); background: var(--bg); }
  main { max-width: 860px; margin: 0 auto; padding: 32px 20px 64px; }
  h1 { font-size: 20px; margin: 0 0 4px; }
  .sub { color: var(--muted); font-size: 13px; margin-bottom: 24px; }
  textarea { width: 100%; height: 180px; font: 13px/1.4 ui-monospace, monospace; padding: 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--code); color: var(--fg); }
  button { margin-top: 10px; padding: 8px 18px; border: 0; border-radius: 8px; background: var(--accent); color: #fff; font-weight: 600; cursor: pointer; }
  button:disabled { opacity: .5; cursor: progress; }
  .answers { display: grid; grid-template-columns: repeat(2, 1fr); gap: 12px; margin: 20px 0; }
  .card { border: 1px solid var(--line); border-radius: 10px; padding: 14px 16px; }
  .card .k { color: var(--muted); font-size: 12px; text-transform: uppercase; letter-spacing: .04em; }
  .card .v { font: 600 22px/1.3 ui-monospace, monospace; margin-top: 4px; word-break: break-all; }
  .card .t { color: var(--muted); font-size: 12px; }
  .err { color: #c0392b; white-space: pre-wrap; font: 12px ui-monospace, monospace; }
  details { margin-top: 12px; } summary { cursor: pointer; color: var(--muted); }
  pre { background: var(--code); border: 1px solid var(--line); border-radius: 8px; padding: 12px; overflow: auto; font: 12.5px/1.45 ui-monospace, monospace; }
  a { color: var(--accent); }
</style>
</head>
<body>
<main>
  <h1>{{HEADING}}</h1>
  <div class="sub">Pure-SQL solution · runs entirely in your browser on DuckDB-Wasm {{WASM}} · exported by aocsql {{TOOL}} · <a href="{{URL}}">puzzle</a></div>
  <label for="input">Paste your puzzle input</label>
  <textarea id="input" spellcheck="false" placeholder="Your input stays in this tab."></textarea>
  <button id="run" disabled>Loading DuckDB…</button>
  <div class="answers">
    <div class="card"><div class="k">Part 1</div><div class="v" id="a1">–</div><div class="t" id="t1"></div></div>
    <div class="card"><div class="k">Part 2</div><div class="v" id="a2">–</div><div class="t" id="t2"></div></div>
  </div>
  <div class="err" id="err"></div>
  <details><summary>part1.sql</summary><pre>{{SRC1}}</pre></details>
  <details><summary>part2.sql</summary><pre>{{SRC2}}</pre></details>
</main>
<script type="module">
import * as duckdb from "https://cdn.jsdelivr.net/npm/@duckdb/duckdb-wasm@{{WASM}}/+esm";
const P = {{PAYLOAD}};
const $ = (id) => document.getElementById(id);
const bundle = await duckdb.selectBundle(duckdb.getJsDelivrBundles());
const workerUrl = URL.createObjectURL(new Blob([`importScripts("${bundle.mainWorker}");`], { type: "text/javascript" }));
const db = new duckdb.AsyncDuckDB(new duckdb.VoidLogger(), new Worker(workerUrl));
await db.instantiate(bundle.mainModule, bundle.pthreadWorker);
URL.revokeObjectURL(workerUrl);
$("run").disabled = false; $("run").textContent = "Run";

let seq = 0;
async function runPart(n, text) {
  // Each part gets a fresh in-memory database, like the native runner.
  const conn = await db.connect();
  const name = `run_${++seq}`;
  try {
    await conn.query(`ATTACH ':memory:' AS ${name}`);
    await conn.query(`USE ${name}`);
    await db.registerFileText(`${name}.txt`, text);
    await conn.query(`CREATE TABLE input_raw AS SELECT content FROM read_text('${name}.txt')`);
    await conn.query(`CREATE TABLE input AS SELECT generate_subscripts(l, 1)::INTEGER AS lineno, unnest(l) AS line FROM (SELECT string_split(content, chr(10)) AS l FROM input_raw)`);
    for (const s of [...P.lib, ...P.setup]) await conn.query(s);
    const stmts = P.parts[n - 1];
    if (!stmts.length) return { answer: "(no solution)" };
    const t0 = performance.now();
    let res;
    for (const s of stmts) res = await conn.query(s);
    const ms = performance.now() - t0;
    const col = res.getChildAt(0);
    const v = col && res.numRows ? col.get(0) : null;
    return { answer: v === null ? "NULL" : String(v), ms };
  } finally { await conn.close(); }
}

$("run").onclick = async () => {
  const text = $("input").value.replace(/\r\n/g, "\n").replace(/\n+$/, "");
  $("err").textContent = ""; $("run").disabled = true;
  for (const n of [1, 2]) {
    $("a" + n).textContent = "…"; $("t" + n).textContent = "";
    try {
      const r = await runPart(n, text);
      $("a" + n).textContent = r.answer;
      if (r.ms !== undefined) $("t" + n).textContent = `${r.ms.toFixed(1)} ms`;
    } catch (e) { $("a" + n).textContent = "error"; $("err").textContent += `part ${n}: ${e.message}\n`; }
  }
  $("run").disabled = false;
};
</script>
</body>
</html>
"#;
