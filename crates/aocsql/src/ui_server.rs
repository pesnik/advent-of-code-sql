//! `aocsql ui` — local web UI.
//!
//! A single-page app embedded in the binary, talking to a small JSON API. The API is
//! deliberately language-neutral (days, files, run/test) with SQL-specific
//! capabilities (inspect, steps, explain) declared per language, so future backends
//! (Rust, Zig, …) can reuse the UI unchanged.
//!
//! Security: binds 127.0.0.1 only; every API call needs a per-launch token embedded
//! in the served page; the Host header must be localhost (DNS-rebinding guard);
//! writes are limited to the day's SQL files.

use crate::cmd_solve::evaluate;
use crate::ctx::Ctx;
use crate::ui::{bold, dim, green};
use anyhow::{Context, Result, anyhow, bail};
use aocsql_core::engine::{self, QueryResult};
use aocsql_core::meta::{DataMeta, DayInfo, sha256_hex};
use aocsql_core::runner::{self, InputSel, RunOptions, Solution};
use aocsql_core::{DayId, viz};
use serde_json::{Value, json};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response, Server};

const INDEX: &str = include_str!("../ui/index.html");

pub fn serve(ctx: &Ctx, port: u16, open: bool) -> Result<ExitCode> {
    let (server, port) = bind(port)?;
    let token =
        sha256_hex(format!("{}{:?}{:p}", std::process::id(), Instant::now(), &port).as_bytes())[..32].to_string();
    let changes = Arc::new(AtomicU64::new(0));
    let _watcher = watch(ctx, changes.clone());
    let url = format!("http://127.0.0.1:{port}/");
    println!("{} {}  {}", bold("aocsql ui"), green(&url), dim("(ctrl-c to stop)"));
    if open {
        open_browser(&url);
    }
    let index = INDEX.replace("{{TOKEN}}", &token);
    for req in server.incoming_requests() {
        let _ = handle(ctx, req, &index, &token, port, &changes);
    }
    Ok(ExitCode::SUCCESS)
}

fn bind(port: u16) -> Result<(Server, u16)> {
    for p in port..port.saturating_add(20) {
        if let Ok(s) = Server::http(("127.0.0.1", p)) {
            return Ok((s, p));
        }
    }
    bail!("no free port in {port}..{}", port + 20)
}

fn open_browser(url: &str) {
    let cmd = if cfg!(target_os = "macos") {
        ("open", vec![url])
    } else if cfg!(windows) {
        ("cmd", vec!["/C", "start", url])
    } else {
        ("xdg-open", vec![url])
    };
    let _ = std::process::Command::new(cmd.0).args(cmd.1).spawn();
}

/// Bump a counter whenever SQL / inputs / lib change on disk; the page polls it.
fn watch(ctx: &Ctx, changes: Arc<AtomicU64>) -> Option<impl Drop> {
    use notify_debouncer_full::{new_debouncer, notify::RecursiveMode};
    let mut debouncer =
        new_debouncer(Duration::from_millis(150), None, move |res: notify_debouncer_full::DebounceEventResult| {
            if let Ok(events) = res
                && events.iter().flat_map(|e| e.paths.iter()).any(|p| {
                    p.extension().and_then(|x| x.to_str()).is_some_and(|x| matches!(x, "sql" | "toml" | "txt"))
                })
            {
                changes.fetch_add(1, Ordering::Relaxed);
            }
        })
        .ok()?;
    for dir in [ctx.ws.solutions_dir(), ctx.ws.lib_dir(), ctx.ws.data_dir()] {
        if dir.exists() {
            let _ = debouncer.watch(&dir, RecursiveMode::Recursive);
        }
    }
    Some(debouncer)
}

fn header(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).expect("valid header")
}

fn handle(ctx: &Ctx, mut req: Request, index: &str, token: &str, port: u16, changes: &AtomicU64) -> Result<()> {
    let host_ok = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Host"))
        .map(|h| h.value.as_str().to_string())
        .is_some_and(|h| h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}"));
    if !host_ok {
        return req.respond(Response::from_string("forbidden host").with_status_code(403)).map_err(Into::into);
    }
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));

    if path == "/" || path == "/index.html" {
        let resp = Response::from_string(index)
            .with_header(header("Content-Type", "text/html; charset=utf-8"))
            .with_header(header("Cache-Control", "no-store"))
            .with_header(header("Content-Security-Policy", "default-src 'self' 'unsafe-inline'; img-src 'self' data:"));
        return req.respond(resp).map_err(Into::into);
    }
    if !path.starts_with("/api/") {
        return req.respond(Response::from_string("not found").with_status_code(404)).map_err(Into::into);
    }
    let authed = req.headers().iter().any(|h| h.field.equiv("X-Aocsql-Token") && h.value.as_str() == token);
    if !authed {
        return req.respond(Response::from_string("missing token").with_status_code(401)).map_err(Into::into);
    }

    let mut body = String::new();
    if *req.method() == Method::Post {
        req.as_reader().read_to_string(&mut body)?;
    }
    let args: Value =
        if body.is_empty() { query_to_json(query) } else { serde_json::from_str(&body).unwrap_or(json!({})) };

    // adventofcode.com calls: answer from a worker thread so the UI never blocks on them.
    if crate::ui_aoc::NET_ENDPOINTS.contains(&path) {
        let ws = ctx.ws.clone();
        let path = path.to_string();
        std::thread::spawn(move || {
            let value = crate::ui_aoc::net(&path, &ws, &args)
                .unwrap_or_else(|e| json!({"ok": false, "error": format!("{e:#}")}));
            let _ = req.respond(json_response(&value));
        });
        return Ok(());
    }

    let started = Instant::now();
    if let Some(result) = crate::ui_aoc::local(ctx, path, &args) {
        let value = result.unwrap_or_else(|e| json!({"ok": false, "error": format!("{e:#}")}));
        return req.respond(json_response(&value)).map_err(Into::into);
    }
    let result = match path {
        "/api/meta" => meta(ctx),
        "/api/versions" => versions(ctx),
        "/api/days" => days(ctx),
        "/api/day" => day(ctx, &args),
        "/api/save" => save(ctx, &args),
        "/api/run" => run(ctx, &args),
        "/api/inspect" => inspect(ctx, &args),
        "/api/steps" => steps(ctx, &args),
        "/api/test" => test(ctx, &args),
        "/api/explain" => explain(ctx, &args),
        "/api/changes" => Ok(json!({"version": changes.load(Ordering::Relaxed)})),
        _ => Err(anyhow!("unknown endpoint {path}")),
    };
    let (status, value) = match result {
        Ok(v) => (200, v),
        Err(e) => (200, json!({"ok": false, "error": format!("{e:#}")})),
    };
    if path != "/api/changes" {
        eprintln!("{}", dim(format!("{path} {:.0?}", started.elapsed())));
    }
    req.respond(json_response(&value).with_status_code(status)).map_err(Into::into)
}

fn json_response(value: &Value) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(value.to_string())
        .with_header(header("Content-Type", "application/json"))
        .with_header(header("Cache-Control", "no-store"))
}

fn query_to_json(q: &str) -> Value {
    let mut m = serde_json::Map::new();
    for pair in q.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = v.replace('+', " ");
        m.insert(k.to_string(), v.parse::<i64>().map(Value::from).unwrap_or(Value::String(v)));
    }
    Value::Object(m)
}

// ---------------------------------------------------------------------------

struct Args {
    day: DayId,
    part: u8,
    engine: String,
    input: InputSel,
    sql: Option<String>,
    setup: Option<String>,
}

fn args(ctx: &Ctx, a: &Value) -> Result<Args> {
    let year = a["year"].as_u64().context("year")? as u16;
    let day = a["day"].as_u64().context("day")? as u8;
    let input = match a["input"].as_str().unwrap_or("input") {
        "input" => InputSel::Real,
        s => {
            InputSel::Example(s.trim_start_matches("example:").parse().context("input must be `input` or `example:N`")?)
        }
    };
    Ok(Args {
        day: DayId::new(year, day)?,
        part: a["part"].as_u64().unwrap_or(1) as u8,
        engine: a["engine"].as_str().map(str::to_string).unwrap_or_else(|| ctx.default_engine()),
        input,
        sql: a["sql"].as_str().map(str::to_string),
        setup: a["setup"].as_str().map(str::to_string),
    })
}

fn solution(ctx: &Ctx, a: &Args) -> Result<Solution> {
    let sol = match &a.sql {
        Some(src) => Solution::from_part_source(&ctx.ws, a.day, a.part, &a.engine, src.clone())?,
        None => Solution::load(&ctx.ws, a.day, a.part, &a.engine)?,
    };
    Ok(sol.with_setup_source(&ctx.ws, a.setup.clone()))
}

fn result_json(r: &QueryResult, limit: usize) -> Value {
    let rows: Vec<_> = r.rows.iter().take(limit).collect();
    json!({
        "columns": r.columns,
        "rows": rows,
        "truncated": r.truncated || r.rows.len() > limit,
        "grid": viz::as_grid(r).map(|g| g.render().lines().map(str::to_string).collect::<Vec<_>>()),
    })
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

// ---------------------------------------------------------------------------

fn meta(ctx: &Ctx) -> Result<Value> {
    Ok(json!({
        "version": aocsql_core::VERSION,
        "workspace": ctx.ws.root.display().to_string(),
        "default_engine": ctx.default_engine(),
        "theme": ctx.ws.config.ui.theme,
        "engines": engine::available(&ctx.ws),
        // Capabilities of the SQL language backend; other languages will declare their own.
        "language": {"name": "sql", "capabilities": ["run", "test", "inspect", "steps", "explain", "grid"]},
    }))
}

fn versions(ctx: &Ctx) -> Result<Value> {
    // PostgreSQL would have to start a server to answer; it reports its version on first run instead.
    let m: serde_json::Map<String, Value> = engine::available(&ctx.ws)
        .into_iter()
        .filter(|e| e != "postgres")
        .map(|e| (e.clone(), Value::String(ctx.engine_version(&e))))
        .collect();
    Ok(Value::Object(m))
}

fn days(ctx: &Ctx) -> Result<Value> {
    let list: Vec<Value> = ctx
        .ws
        .days()
        .into_iter()
        .rev()
        .map(|d| {
            let info = DayInfo::load(&ctx.ws.day_dir(d).join("day.toml")).unwrap_or_default();
            let meta = DataMeta::load(&ctx.ws.meta_path(d)).unwrap_or_default();
            let stars = [1u8, 2].iter().filter(|&&p| meta.answers.get(p).is_some()).count();
            json!({
                "year": d.year, "day": d.day, "title": info.title.unwrap_or_default(),
                "stars": stars,
                "engines": ctx.day_engines(d),
            })
        })
        .collect();
    Ok(json!(list))
}

fn day(ctx: &Ctx, a: &Value) -> Result<Value> {
    let d = DayId::new(a["year"].as_u64().context("year")? as u16, a["day"].as_u64().context("day")? as u8)?;
    let engine = a["engine"].as_str().map(str::to_string).unwrap_or_else(|| ctx.default_engine());
    let info = DayInfo::load(&ctx.ws.day_dir(d).join("day.toml"))?;
    let meta = DataMeta::load(&ctx.ws.meta_path(d))?;
    let file = |path: Option<std::path::PathBuf>, default: &str| {
        let name = path.as_ref().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or(default).to_string();
        json!({"name": name, "content": path.and_then(|p| std::fs::read_to_string(p).ok())})
    };
    let mut inputs = Vec::new();
    if ctx.ws.input_path(d).is_file() {
        inputs.push(json!({"id": "input", "label": "input", "expected": [meta.answers.part1, meta.answers.part2]}));
    }
    for (i, ex) in meta.examples.iter().enumerate() {
        inputs.push(json!({"id": format!("example:{}", i + 1), "label": format!("example {}", i + 1),
                           "expected": [ex.part1, ex.part2], "guessed": ex.source.as_deref() == Some("auto")}));
    }
    Ok(json!({
        "year": d.year, "day": d.day, "title": info.title.unwrap_or_default(), "url": d.url(),
        "engines": ctx.day_engines(d), "tags": info.tags,
        "files": {
            "part1": file(ctx.ws.part_file(d, 1, &engine), "part1.sql"),
            "part2": file(ctx.ws.part_file(d, 2, &engine), "part2.sql"),
            "setup": file(ctx.ws.setup_file(d, &engine), "setup.sql"),
        },
        "inputs": inputs,
    }))
}

fn save(ctx: &Ctx, a: &Value) -> Result<Value> {
    let d = DayId::new(a["year"].as_u64().context("year")? as u16, a["day"].as_u64().context("day")? as u8)?;
    let name = a["name"].as_str().context("name")?;
    let valid = regex_lite_match(name);
    if !valid {
        bail!("refusing to write {name:?}: only part1/part2/setup[.engine].sql");
    }
    let content = a["content"].as_str().context("content")?;
    let dir = ctx.ws.day_dir(d);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(name), content)?;
    Ok(json!({"ok": true}))
}

/// `part1.sql`, `part2.duckdb.sql`, `setup.sql`, `setup.sqlite.sql`.
fn regex_lite_match(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".sql") else { return false };
    let (base, engine) = stem.split_once('.').unwrap_or((stem, ""));
    matches!(base, "part1" | "part2" | "setup")
        && engine.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !engine.contains('.')
}

fn run(ctx: &Ctx, a: &Value) -> Result<Value> {
    let a = args(ctx, a)?;
    let engine = ctx.engine(&a.engine)?;
    let case = runner::case(&ctx.ws, a.day, &a.input)?;
    let sol = solution(ctx, &a)?;
    let ev = evaluate(ctx, engine.as_ref(), &sol, &case, &RunOptions { max_rows: 500, ..Default::default() }, "ui");
    let expected = case.expected(a.part);
    match ev.result {
        Ok(r) => Ok(json!({
            "ok": true,
            "answer": r.answer,
            "expected": expected,
            "verdict": ev.verdict.word(),
            "timing": {"load": ms(r.timing.load), "lib": ms(r.timing.lib), "setup": ms(r.timing.setup), "solve": ms(r.timing.solve)},
            "result": result_json(&r.result, 500),
            "engine": ctx.engine_version(&a.engine),
            "input": case.label,
        })),
        Err(e) => Ok(json!({"ok": false, "error": e, "expected": expected, "input": case.label})),
    }
}

/// Session with input/lib/setup loaded and the part's prefix statements executed.
fn prepared_with_prefix<'e>(
    ctx: &Ctx,
    engine: &'e dyn aocsql_core::engine::Engine,
    a: &Args,
) -> Result<(runner::Prepared<'e>, String)> {
    let case = runner::case(&ctx.ws, a.day, &a.input)?;
    let sol = solution(ctx, a)?;
    let mut p = runner::prepare_with(&ctx.ws, engine, sol.setup.as_ref(), &case.input, &RunOptions::default())?;
    let (last, prefix) = sol.part_file.statements.split_last().context("empty part")?;
    for s in prefix {
        p.session.execute(&s.text).map_err(|e| sol.part_file.located(&ctx.ws, s, e))?;
    }
    Ok((p, last.text.clone()))
}

fn inspect(ctx: &Ctx, a: &Value) -> Result<Value> {
    let a = args(ctx, a)?;
    let engine = ctx.engine(&a.engine)?;
    let (mut p, last) = prepared_with_prefix(ctx, engine.as_ref(), &a)?;
    let sample = 200;
    let reports = runner::inspect(p.session.as_mut(), &last, sample)?;
    let ctes: Vec<Value> = reports
        .iter()
        .map(|r| {
            json!({"name": r.name, "rows": r.rows, "ms": ms(r.cumulative), "recursive": r.recursive,
                   "error": r.error, "sample": result_json(&r.sample, 50)})
        })
        .collect();
    let t = Instant::now();
    let res = p.session.query(&last, 200)?;
    Ok(json!({"ok": true, "ctes": ctes, "result": result_json(&res, 50), "result_ms": ms(t.elapsed())}))
}

fn steps(ctx: &Ctx, a: &Value) -> Result<Value> {
    let max_iter = a["max_iter"].as_u64().unwrap_or(2000) as usize;
    let cte = a["cte"].as_str().context("cte")?.to_string();
    let a = args(ctx, a)?;
    let engine = ctx.engine(&a.engine)?;
    let (mut p, last) = prepared_with_prefix(ctx, engine.as_ref(), &a)?;
    let session = p.session.as_mut();
    let base = session.query("SELECT r, c, ch FROM grid", 1_000_000).ok().and_then(|r| viz::as_grid(&r));
    let mut frames = Vec::new();
    // Keep the response bounded: stop sending grid frames after ~8M cells.
    let mut frame_budget: usize = 8_000_000;
    let mut frames_truncated = false;
    let report = runner::step(session, &last, &cte, max_iter, 100_000, |it| {
        let frame = viz::as_grid(&it.sample).filter(|_| frame_budget > 0).map(|g| match &base {
            Some(b) => {
                let mut c = b.blank();
                c.overlay(&g);
                c.render().lines().map(str::to_string).collect::<Vec<_>>()
            }
            None => g.render().lines().map(str::to_string).collect(),
        });
        if let Some(f) = &frame {
            let cells: usize = f.iter().map(|l| l.len()).sum();
            frame_budget = frame_budget.saturating_sub(cells);
            frames_truncated |= frame_budget == 0;
        }
        let sample: Vec<_> = it.sample.rows.iter().take(20).cloned().collect();
        frames.push(json!({"n": it.n, "rows": it.rows, "ms": ms(it.elapsed), "frame": frame,
                           "columns": it.sample.columns, "sample": sample}));
        frames.len() < 5000
    })?;
    Ok(json!({
        "ok": true, "cte": report.cte, "iterations": frames, "converged": report.converged,
        "total_rows": report.total_rows, "distinct": report.distinct, "using_key": report.using_key,
        "frames_truncated": frames_truncated,
        "base": base.map(|b| b.render().lines().map(str::to_string).collect::<Vec<_>>()),
    }))
}

fn test(ctx: &Ctx, a: &Value) -> Result<Value> {
    let d = DayId::new(a["year"].as_u64().context("year")? as u16, a["day"].as_u64().context("day")? as u8)?;
    let engines: Vec<String> = match a["engine"].as_str() {
        Some(e) if !e.is_empty() && e != "declared" => vec![e.to_string()],
        _ => ctx.day_engines(d),
    };
    let mut rows = Vec::new();
    for en in &engines {
        let engine = match ctx.engine(en) {
            Ok(e) => e,
            Err(e) => {
                rows.push(
                    json!({"engine": en, "input": "-", "part": 0, "verdict": "error", "error": format!("{e:#}")}),
                );
                continue;
            }
        };
        for case in runner::cases(&ctx.ws, d)? {
            for p in [1u8, 2] {
                let Ok(sol) = Solution::load(&ctx.ws, d, p, en) else { continue };
                let ev = evaluate(ctx, engine.as_ref(), &sol, &case, &RunOptions::default(), "ui");
                let (answer, ms_, error) = match &ev.result {
                    Ok(r) => (r.answer.clone(), Some(ms(r.timing.solve)), None),
                    Err(e) => (None, None, Some(e.clone())),
                };
                rows.push(json!({"engine": en, "input": case.label, "part": p, "verdict": ev.verdict.word(),
                                 "answer": answer, "expected": case.expected(p), "ms": ms_, "error": error}));
            }
        }
    }
    Ok(json!({"ok": true, "rows": rows}))
}

fn explain(ctx: &Ctx, a: &Value) -> Result<Value> {
    let a = args(ctx, a)?;
    let engine = ctx.engine(&a.engine)?;
    let (mut p, last) = prepared_with_prefix(ctx, engine.as_ref(), &a)?;
    Ok(json!({"ok": true, "text": p.session.explain(&last)?}))
}

#[cfg(test)]
mod tests {
    #[test]
    fn save_whitelist() {
        for ok in ["part1.sql", "part2.duckdb.sql", "setup.sql", "setup.sqlite.sql"] {
            assert!(super::regex_lite_match(ok), "{ok}");
        }
        for bad in ["../x.sql", "part3.sql", "part1.sql.bak", "lib.sql", "part1.a.b.sql", "part1.DUCK.sql", "part1"] {
            assert!(!super::regex_lite_match(bad), "{bad}");
        }
    }
}
