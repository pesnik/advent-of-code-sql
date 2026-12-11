//! `aocsql repl` — interactive SQL on the *pinned* engine with the day's input,
//! helper library and setup loaded. Multi-line statements end with `;`.

use crate::cmd_solve::{default_case, engine_name};
use crate::ctx::Ctx;
use crate::ui::{self, bold, cyan, dim, red};
use crate::{DaySpec, InputArgs, resolve_day};
use anyhow::Result;
use aocsql_core::engine::Session;
use aocsql_core::runner::{self, RunOptions, Solution};
use aocsql_core::sql::{is_complete, split_statements};
use reedline::{DefaultPrompt, DefaultPromptSegment, FileBackedHistory, Reedline, Signal, ValidationResult, Validator};
use std::process::ExitCode;
use std::time::Instant;

struct SqlValidator;

impl Validator for SqlValidator {
    fn validate(&self, line: &str) -> ValidationResult {
        let t = line.trim();
        if t.is_empty() || t.starts_with('.') || is_complete(line) {
            ValidationResult::Complete
        } else {
            ValidationResult::Incomplete
        }
    }
}

const HELP: &str = "\
statements end with `;` (multi-line ok). meta commands:
  .grid               toggle rendering (r, c, ch) results as grids
  .ctes [sql]         inspect each CTE of a WITH query (default: last query)
  .steps CTE [sql]    step a recursive CTE iteration by iteration (default: last query)
  .explain sql        execution profile
  .part N             run partN.sql in this session
  .reset              fresh session (input + lib + setup reloaded)
  .tables             list tables and views
  .quit";

pub fn repl(ctx: &Ctx, spec: &DaySpec, engine: Option<String>, input: &InputArgs) -> Result<ExitCode> {
    let day = resolve_day(&ctx.ws, spec)?;
    let en = engine_name(ctx, engine);
    let engine = ctx.engine(&en)?;
    let case = default_case(ctx, day, input)?;
    let open =
        || runner::prepare(&ctx.ws, engine.as_ref(), day, &case.input, &RunOptions::default()).map(|p| p.session);
    let mut session: Box<dyn Session + '_> = open()?;

    println!(
        "{} {}",
        bold(format!("aocsql repl · {day} · {}", ctx.engine_version(&en))),
        dim(format!("· {} · .help", case.label))
    );
    std::fs::create_dir_all(ctx.ws.state_dir())?;
    let history = FileBackedHistory::with_file(5000, ctx.ws.state_dir().join("repl_history"))?;
    let mut editor = Reedline::create().with_validator(Box::new(SqlValidator)).with_history(Box::new(history));
    let prompt = DefaultPrompt::new(DefaultPromptSegment::Basic(format!("{day} {en}")), DefaultPromptSegment::Empty);
    let mut grid = false;
    let mut last_query: Option<String> = None;

    loop {
        let line = match editor.read_line(&prompt)? {
            Signal::Success(l) => l,
            Signal::CtrlD => break,
            _ => continue,
        };
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(cmd) = t.strip_prefix('.') {
            let (name, rest) = cmd.split_once(char::is_whitespace).unwrap_or((cmd, ""));
            let rest = rest.trim();
            let target_q: Option<String> = if rest.is_empty() { last_query.clone() } else { Some(rest.to_string()) };
            let result: Result<()> = (|| {
                match name {
                    "quit" | "exit" | "q" => std::process::exit(0),
                    "help" | "h" => println!("{HELP}"),
                    "grid" => {
                        grid = !grid;
                        println!("grid rendering {}", if grid { "on" } else { "off" });
                    }
                    "reset" => {
                        session = open()?;
                        println!("{}", dim("fresh session"));
                    }
                    "tables" => {
                        let sql = if en == "sqlite" {
                            "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') ORDER BY name"
                        } else {
                            "SELECT table_name, table_type FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog', 'information_schema') ORDER BY 1"
                        };
                        println!("{}", ui::table(&session.query(sql, 1000)?));
                    }
                    "explain" => println!("{}", session.explain(rest.trim_end_matches(';'))?),
                    "ctes" => {
                        let Some(sql) = target_q.clone() else { anyhow::bail!("no query yet") };
                        for r in runner::inspect(session.as_mut(), sql.trim_end_matches(';'), 5)? {
                            println!(
                                "{} {}",
                                cyan(format!("── {}", r.name)),
                                dim(format!(
                                    "{} rows · {}",
                                    r.rows.map(|n| n.to_string()).unwrap_or("?".into()),
                                    ui::ms(r.cumulative)
                                ))
                            );
                            match r.error {
                                Some(e) => println!("{}", red(e)),
                                None => println!("{}", ui::result(&r.sample, grid)),
                            }
                        }
                    }
                    "steps" => {
                        let (cte, sql) = rest
                            .split_once(char::is_whitespace)
                            .map_or((rest, None), |(a, b)| (a, Some(b.to_string())));
                        let Some(sql) = sql.or(last_query.clone()) else { anyhow::bail!("no query yet") };
                        let rep = runner::step(session.as_mut(), sql.trim_end_matches(';'), cte, 10_000, 5, |it| {
                            println!("{:>6}  {:>10} rows  {}", it.n, it.rows, ui::ms(it.elapsed));
                            true
                        })?;
                        println!("{} iterations · {} rows total", rep.iterations.len(), rep.total_rows);
                    }
                    "part" => {
                        let p: u8 = rest.parse().unwrap_or(1);
                        let sol = Solution::load(&ctx.ws, day, p, &en)?;
                        let (last, prefix) = sol.part_file.statements.split_last().unwrap();
                        for s in prefix {
                            session.execute(&s.text)?;
                        }
                        let t0 = Instant::now();
                        let r = session.query(&last.text, 200)?;
                        println!("{}\n{}", ui::result(&r, grid), dim(ui::ms(t0.elapsed())));
                        last_query = Some(last.text.clone());
                    }
                    other => println!("unknown command .{other} (try .help)"),
                }
                Ok(())
            })();
            if let Err(e) = result {
                println!("{}", red(format!("{e:#}")));
            }
            continue;
        }
        let stmts = split_statements(&line);
        for (i, s) in stmts.iter().enumerate() {
            let t0 = Instant::now();
            let is_last = i + 1 == stmts.len();
            let res =
                if is_last { session.query(&s.text, 500).map(Some) } else { session.execute(&s.text).map(|_| None) };
            match res {
                Ok(Some(r)) => {
                    if !r.columns.is_empty() {
                        println!("{}", ui::result(&r, grid));
                    }
                    println!("{}", dim(format!("{} rows · {}", r.rows.len(), ui::ms(t0.elapsed()))));
                    last_query = Some(s.text.clone());
                }
                Ok(None) => {}
                Err(e) => {
                    println!("{}", red(format!("{e:#}")));
                    break;
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
