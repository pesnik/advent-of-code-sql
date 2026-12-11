//! `aocsql mcp` — a Model Context Protocol server (JSON-RPC 2.0 over stdio).
//!
//! Gives AI agents the same instruments a human has: run/test a day, inspect a CTE
//! pipeline, step a recursive CTE, query the input, read solutions, check the
//! environment. Agents debug SQL with evidence instead of guessing.

use crate::cmd_solve::Verdict;
use crate::ctx::Ctx;
use anyhow::{Context, Result, anyhow};
use aocsql_core::meta::DayInfo;
use aocsql_core::runner::{self, InputSel, RunOptions, Solution};
use aocsql_core::sql::split_statements;
use aocsql_core::{DayId, cookbook, engine, notes, viz};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::process::ExitCode;

const PROTOCOL: &str = "2025-06-18";

pub fn serve(ctx: &Ctx) -> Result<ExitCode> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                write_msg(
                    &mut out,
                    &json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":e.to_string()}}),
                )?;
                continue;
            }
        };
        let Some(id) = msg.get("id").cloned() else { continue }; // notification
        let method = msg["method"].as_str().unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let response = match method {
            "initialize" => {
                let version = params["protocolVersion"].as_str().unwrap_or(PROTOCOL);
                json!({"jsonrpc":"2.0","id":id,"result":{
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "aocsql", "version": aocsql_core::VERSION},
                    "instructions": "Advent of Code solutions written in SQL. Tables: input(lineno, line), input_raw(content). \
                        The answer is the first column of the first row of the last statement of solutions/<year>/<dd>/part<N>.sql. \
                        Use aoc_inspect to see every CTE's rows, aoc_steps to watch a recursive CTE iterate, aoc_test to verify."
                }})
            }
            "ping" => json!({"jsonrpc":"2.0","id":id,"result":{}}),
            "tools/list" => json!({"jsonrpc":"2.0","id":id,"result":{"tools": tools()}}),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let (text, is_error) = match call(ctx, name, &args) {
                    Ok(t) => (t, false),
                    Err(e) => (format!("{e:#}"), true),
                };
                json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":text}],"isError":is_error}})
            }
            other => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":format!("method not found: {other}")}})
            }
        };
        write_msg(&mut out, &response)?;
    }
    Ok(ExitCode::SUCCESS)
}

fn write_msg(out: &mut impl Write, v: &Value) -> Result<()> {
    writeln!(out, "{}", serde_json::to_string(v)?)?;
    out.flush()?;
    Ok(())
}

fn day_props() -> Value {
    json!({
        "year": {"type": "integer", "description": "Puzzle year, e.g. 2025"},
        "day": {"type": "integer", "description": "Puzzle day, 1-25"},
        "engine": {"type": "string", "description": "duckdb (default), postgres, sqlite, or a configured engine"},
        "example": {"type": "integer", "description": "Use example N instead of the real input"}
    })
}

fn tool(name: &str, description: &str, extra: Value, required: &[&str]) -> Value {
    let mut props = day_props();
    if let (Some(p), Some(e)) = (props.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    json!({"name": name, "description": description,
           "inputSchema": {"type": "object", "properties": props, "required": required}})
}

fn tools() -> Value {
    json!([
        {"name": "aoc_list_days", "description": "List days with solutions, titles, declared engines and which data exists.",
         "inputSchema": {"type": "object", "properties": {}}},
        tool("aoc_read_solution", "Read the SQL files (setup, part1, part2) of a day.", json!({}), &["year", "day"]),
        tool("aoc_run", "Run a part and return the answer, expected answer if known, verdict and timings.",
             json!({"part": {"type": "integer"}}), &["year", "day", "part"]),
        tool("aoc_test", "Run every example and the real input for both parts; returns pass/fail per case.", json!({}), &["year", "day"]),
        tool("aoc_inspect", "Execute each CTE of a part's final query separately: row counts, cumulative time and sample rows.",
             json!({"part": {"type": "integer"}, "sample": {"type": "integer"}}), &["year", "day", "part"]),
        tool("aoc_steps", "Execute a recursive CTE one iteration at a time: rows per iteration and samples.",
             json!({"part": {"type": "integer"}, "cte": {"type": "string"}, "max_iter": {"type": "integer"}}), &["year", "day", "part", "cte"]),
        tool("aoc_query", "Run ad-hoc SQL against the day's input with the helper library loaded. Grids are rendered when the result has (r, c, ch) columns.",
             json!({"sql": {"type": "string"}, "limit": {"type": "integer"}}), &["year", "day", "sql"]),
        tool("aoc_notes_read", "Read a day's notes: the public learnings committed with the solution (solutions/<y>/<dd>/notes.md) and the private ones beside the input.",
             json!({}), &["year", "day"]),
        tool("aoc_notes_write", "Add to a day's notes, under a `## section` (e.g. Idea, SQL techniques, Pitfalls, Performance; created if missing), or replace the whole note. Public notes are committed and published: never put puzzle text or the input in them (Advent of Code asks that they not be shared); use private=true for anything that quotes the puzzle. Ask the user before writing.",
             json!({"text": {"type": "string"}, "section": {"type": "string"}, "private": {"type": "boolean"}, "replace": {"type": "boolean"}}),
             &["year", "day", "text"]),
        {"name": "aoc_techniques", "description": "The SQL techniques cookbook: every technique (recursive CTEs, window functions, BFS, dynamic programming, …) and the days that use it, detected in the SQL or tagged in day.toml. With year and day, what that day uses.",
         "inputSchema": {"type": "object", "properties": {"year": {"type": "integer"}, "day": {"type": "integer"}}}},
        tool("aoc_tag_day", "Tag a day with techniques its SQL doesn't show by itself (e.g. bfs, shortest-path, dynamic-programming, cycle-detection; aoc_techniques lists them). Ask the user first.",
             json!({"tags": {"type": "array", "items": {"type": "string"}}, "remove": {"type": "boolean"}}), &["year", "day", "tags"]),
        {"name": "aoc_doctor", "description": "Pinned engine versions and environment.", "inputSchema": {"type": "object", "properties": {}}}
    ])
}

fn rel(ctx: &Ctx, p: &std::path::Path) -> String {
    p.strip_prefix(&ctx.ws.root).unwrap_or(p).display().to_string()
}

fn get_day(args: &Value) -> Result<DayId> {
    let y = args["year"].as_u64().context("missing year")?;
    let d = args["day"].as_u64().context("missing day")?;
    DayId::new(y as u16, d as u8)
}

fn get_sel(args: &Value) -> InputSel {
    args["example"].as_u64().map_or(InputSel::Real, |n| InputSel::Example(n as usize))
}

fn call(ctx: &Ctx, name: &str, args: &Value) -> Result<String> {
    let en = args["engine"].as_str().map(str::to_string).unwrap_or_else(|| ctx.default_engine());
    match name {
        "aoc_list_days" => {
            let days: Vec<Value> = ctx
                .ws
                .days()
                .into_iter()
                .map(|d| {
                    let info = DayInfo::load(&ctx.ws.day_dir(d).join("day.toml")).unwrap_or_default();
                    let parts: Vec<u8> =
                        [1u8, 2].into_iter().filter(|&p| Solution::exists(&ctx.ws, d, p, &en)).collect();
                    json!({"day": d.to_string(), "title": info.title, "engines": ctx.day_engines(d),
                           "has_input": ctx.ws.input_path(d).is_file(),
                           "parts": parts})
                })
                .collect();
            Ok(serde_json::to_string_pretty(&days)?)
        }
        "aoc_techniques" => {
            if let Ok(day) = get_day(args) {
                let t = cookbook::of_day(&ctx.ws, day);
                return Ok(serde_json::to_string_pretty(
                    &json!({"day": day.to_string(), "detected": t.detected, "tags": t.tags}),
                )?);
            }
            let idx: Vec<Value> = cookbook::index(&ctx.ws)
                .into_iter()
                .map(|e| json!({"id": e.id, "title": e.title, "about": e.about, "how": if e.detected { "detected" } else { "tag" },
                                "days": e.days.iter().map(|u| u.day.to_string()).collect::<Vec<_>>()}))
                .collect();
            Ok(serde_json::to_string_pretty(&idx)?)
        }
        "aoc_tag_day" => {
            let day = get_day(args)?;
            let mut tags = DayInfo::load(&ctx.ws.day_dir(day).join("day.toml"))?.tags;
            let remove = args["remove"].as_bool().unwrap_or(false);
            for t in args["tags"].as_array().context("missing tags")?.iter().filter_map(|v| v.as_str()) {
                let t = t.trim().to_ascii_lowercase();
                if remove {
                    tags.retain(|x| *x != t);
                } else if !tags.contains(&t) {
                    tags.push(t);
                }
            }
            aocsql_core::scaffold::set_tags(&ctx.ws, day, &tags)?;
            Ok(format!("{day} tags: [{}]", tags.join(", ")))
        }
        "aoc_notes_read" => {
            let day = get_day(args)?;
            let get = |w| notes::read(&ctx.ws, day, w).unwrap_or_else(|| "(none yet)".into());
            Ok(format!(
                "=== public: {} ===\n{}\n=== private: {} ===\n{}",
                rel(ctx, &notes::path(&ctx.ws, day, notes::Which::Public)),
                get(notes::Which::Public),
                rel(ctx, &notes::path(&ctx.ws, day, notes::Which::Private)),
                get(notes::Which::Private)
            ))
        }
        "aoc_notes_write" => {
            let day = get_day(args)?;
            let which =
                if args["private"].as_bool().unwrap_or(false) { notes::Which::Private } else { notes::Which::Public };
            let text = args["text"].as_str().context("missing text")?;
            let saved = if args["replace"].as_bool().unwrap_or(false) {
                notes::write(&ctx.ws, day, which, text)?
            } else {
                notes::append(&ctx.ws, day, which, args["section"].as_str(), text)?
            };
            Ok(match saved {
                Some(p) => format!("saved {}", rel(ctx, &p)),
                None => "the note is empty now, so its file was removed".into(),
            })
        }
        "aoc_read_solution" => {
            let day = get_day(args)?;
            let mut s = String::new();
            for stem in ["setup", "part1", "part2"] {
                let path = ctx.ws.day_dir(day).join(format!("{stem}.sql"));
                if let Ok(text) = std::fs::read_to_string(&path) {
                    s.push_str(&format!(
                        "=== {} ===\n{text}\n",
                        path.strip_prefix(&ctx.ws.root).unwrap_or(&path).display()
                    ));
                }
            }
            Ok(if s.is_empty() { "no SQL files".into() } else { s })
        }
        "aoc_run" => {
            let day = get_day(args)?;
            let part = args["part"].as_u64().unwrap_or(1) as u8;
            let engine = ctx.engine(&en)?;
            let case = runner::case(&ctx.ws, day, &get_sel(args))?;
            let sol = Solution::load(&ctx.ws, day, part, &en)?;
            let ev = crate::cmd_solve::evaluate(
                ctx,
                engine.as_ref(),
                &sol,
                &case,
                &RunOptions { max_rows: 20, ..Default::default() },
                "mcp",
            );
            let r = ev.result.map_err(|e| anyhow!(e))?;
            Ok(serde_json::to_string_pretty(&json!({
                "answer": r.answer, "expected": case.expected(part), "verdict": format!("{:?}", ev.verdict),
                "solve_ms": r.timing.solve.as_secs_f64() * 1000.0, "input": case.label,
                "engine": ctx.engine_version(&en), "first_rows": r.result.rows, "columns": r.result.columns
            }))?)
        }
        "aoc_test" => {
            let day = get_day(args)?;
            let engine = ctx.engine(&en)?;
            let mut rows = Vec::new();
            for case in runner::cases(&ctx.ws, day)? {
                for p in [1u8, 2] {
                    let Ok(sol) = Solution::load(&ctx.ws, day, p, &en) else { continue };
                    let ev =
                        crate::cmd_solve::evaluate(ctx, engine.as_ref(), &sol, &case, &RunOptions::default(), "mcp");
                    let (answer, error) = match ev.result {
                        Ok(r) => (r.answer, None),
                        Err(e) => (None, Some(e)),
                    };
                    rows.push(json!({"input": case.label, "part": p, "verdict": format!("{:?}", ev.verdict),
                                     "answer": answer, "expected": case.expected(p), "error": error,
                                     "passed": ev.verdict == Verdict::Pass}));
                }
            }
            Ok(serde_json::to_string_pretty(&rows)?)
        }
        "aoc_inspect" | "aoc_steps" => {
            let day = get_day(args)?;
            let part = args["part"].as_u64().unwrap_or(1) as u8;
            let engine = ctx.engine(&en)?;
            let case = runner::case(&ctx.ws, day, &get_sel(args))
                .or_else(|_| runner::case(&ctx.ws, day, &InputSel::Example(1)))?;
            let sol = Solution::load(&ctx.ws, day, part, &en)?;
            let mut prepared = runner::prepare(&ctx.ws, engine.as_ref(), day, &case.input, &RunOptions::default())?;
            let (last, prefix) = sol.part_file.statements.split_last().context("empty part")?;
            for s in prefix {
                prepared.session.execute(&s.text)?;
            }
            if name == "aoc_inspect" {
                let sample = args["sample"].as_u64().unwrap_or(5) as usize;
                let reports = runner::inspect(prepared.session.as_mut(), &last.text, sample)?;
                let v: Vec<Value> = reports
                    .into_iter()
                    .map(|r| json!({"cte": r.name, "rows": r.rows, "cumulative_ms": r.cumulative.as_secs_f64()*1000.0,
                                    "recursive": r.recursive, "error": r.error, "columns": r.sample.columns, "sample": r.sample.rows}))
                    .collect();
                Ok(serde_json::to_string_pretty(&json!({"input": case.label, "ctes": v}))?)
            } else {
                let cte = args["cte"].as_str().context("missing cte")?;
                let max = args["max_iter"].as_u64().unwrap_or(1000) as usize;
                let rep = runner::step(prepared.session.as_mut(), &last.text, cte, max, 3, |_| true)?;
                let its: Vec<Value> = rep
                    .iterations
                    .iter()
                    .map(|i| json!({"iteration": i.n, "rows": i.rows, "ms": i.elapsed.as_secs_f64()*1000.0, "sample": i.sample.rows}))
                    .collect();
                Ok(serde_json::to_string_pretty(&json!({"cte": rep.cte, "converged": rep.converged,
                    "total_rows": rep.total_rows, "union_all": !rep.distinct, "iterations": its}))?)
            }
        }
        "aoc_query" => {
            let day = get_day(args)?;
            let sql = args["sql"].as_str().context("missing sql")?;
            let limit = args["limit"].as_u64().unwrap_or(100) as usize;
            let engine = ctx.engine(&en)?;
            let case = runner::case(&ctx.ws, day, &get_sel(args))
                .or_else(|_| runner::case(&ctx.ws, day, &InputSel::Example(1)))?;
            let mut prepared = runner::prepare(&ctx.ws, engine.as_ref(), day, &case.input, &RunOptions::default())?;
            let stmts = split_statements(sql);
            let (last, prefix) = stmts.split_last().context("empty sql")?;
            for s in prefix {
                prepared.session.execute(&s.text)?;
            }
            let r = prepared.session.query(&last.text, limit)?;
            if let Some(g) = viz::as_grid(&r) {
                return Ok(format!("grid {}x{} (origin {:?}):\n{}", g.height, g.width, g.origin, g.render()));
            }
            Ok(serde_json::to_string_pretty(&json!({"columns": r.columns, "rows": r.rows, "truncated": r.truncated}))?)
        }
        "aoc_doctor" => {
            let engines: serde_json::Map<String, Value> = engine::available(&ctx.ws)
                .into_iter()
                .map(|e| {
                    let v = ctx.engine_version(&e);
                    (e, Value::String(v))
                })
                .collect();
            Ok(serde_json::to_string_pretty(&json!({"aocsql": aocsql_core::VERSION, "engines": engines,
                "default_engine": ctx.default_engine(), "workspace": ctx.ws.root.display().to_string()}))?)
        }
        other => Err(anyhow!("unknown tool {other}")),
    }
}
