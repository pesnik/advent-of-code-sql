//! run · test · watch · inspect · query · matrix · bench

use crate::ctx::Ctx;
use crate::ui::{self, FAIL, PASS, UNKNOWN, bold, cyan, dim, green, red, yellow};
use crate::{DaySpec, InputArgs, Scope, resolve_day, scope};
use anyhow::{Context, Result, bail};
use aocsql_core::engine::Engine;
use aocsql_core::history::RunRecord;
use aocsql_core::meta::{DayInfo, sha256_hex};
use aocsql_core::runner::{self, Case, InputSel, RunOptions, RunResult, Solution};
use aocsql_core::sql::split_statements;
use aocsql_core::{DayId, git, scaffold, viz};
use std::collections::BTreeSet;
use std::process::ExitCode;
use std::time::{Duration, Instant};

pub fn engine_name(ctx: &Ctx, e: Option<String>) -> String {
    e.unwrap_or_else(|| ctx.default_engine())
}

pub fn input_sel(input: &InputArgs) -> InputSel {
    match (&input.example, &input.input) {
        (Some(n), _) => InputSel::Example(*n),
        (_, Some(p)) => InputSel::File(p.clone()),
        _ => InputSel::Real,
    }
}

/// Real input if present, else example 1 (when no explicit input was asked for).
pub fn default_case(ctx: &Ctx, day: DayId, input: &InputArgs) -> Result<Case> {
    let sel = input_sel(input);
    if sel == InputSel::Real
        && !ctx.ws.input_path(day).is_file()
        && let Ok(c) = runner::case(&ctx.ws, day, &InputSel::Example(1))
    {
        eprintln!("{}", dim("(no input.txt yet — using example 1)"));
        return Ok(c);
    }
    runner::case(&ctx.ws, day, &sel)
}

fn parts(part: Option<u8>) -> Result<Vec<u8>> {
    match part {
        None => Ok(vec![1, 2]),
        Some(p @ (1 | 2)) => Ok(vec![p]),
        Some(p) => bail!("part must be 1 or 2, got {p}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    Pass,
    Unknown,
    Fail,
    Error,
}

impl Verdict {
    fn of(answer: Option<&str>, expected: Option<&str>) -> Verdict {
        match (answer, expected) {
            (Some(a), Some(e)) if a.trim() == e.trim() => Verdict::Pass,
            (_, Some(_)) => Verdict::Fail,
            _ => Verdict::Unknown,
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Unknown => "unknown",
            Verdict::Fail => "fail",
            Verdict::Error => "error",
        }
    }
    fn mark(self) -> String {
        match self {
            Verdict::Pass => green(PASS),
            Verdict::Unknown => yellow(UNKNOWN),
            Verdict::Fail => red(FAIL),
            Verdict::Error => red("!"),
        }
    }
}

pub struct Evaluated {
    pub verdict: Verdict,
    pub result: Result<RunResult, String>,
}

/// Run one (solution, case) and record it.
pub fn evaluate(
    ctx: &Ctx,
    engine: &dyn Engine,
    sol: &Solution,
    case: &Case,
    opts: &RunOptions,
    kind: &str,
) -> Evaluated {
    let res = runner::run(&ctx.ws, engine, sol, &case.input, opts);
    let expected = case.expected(sol.part);
    let verdict = match &res {
        Ok(r) => Verdict::of(r.answer.as_deref(), expected),
        Err(_) => Verdict::Error,
    };
    ctx.record(RunRecord {
        day: Some(sol.day),
        part: sol.part,
        engine: engine.name().to_string(),
        engine_version: ctx.engine_version(engine.name()),
        input: case.label.clone(),
        input_sha: sha256_hex(case.input.raw.as_bytes())[..16].to_string(),
        answer: res.as_ref().ok().and_then(|r| r.answer.clone()),
        verdict: verdict.word().to_string(),
        solve_ms: res.as_ref().map(|r| r.timing.solve.as_secs_f64() * 1000.0).unwrap_or(0.0),
        total_ms: res.as_ref().map(|r| r.timing.total().as_secs_f64() * 1000.0).unwrap_or(0.0),
        sql_sha: sol.fingerprint(),
        kind: kind.to_string(),
    });
    Evaluated { verdict, result: res.map_err(|e| format!("{e:#}")) }
}

// ---------------------------------------------------------------------------

pub struct RunFlags {
    pub show: bool,
    pub grid: bool,
    pub explain: bool,
    pub threads: Option<usize>,
}

pub fn run(
    ctx: &Ctx,
    spec: &DaySpec,
    part: Option<u8>,
    engine: Option<String>,
    input: &InputArgs,
    f: RunFlags,
) -> Result<ExitCode> {
    let day = resolve_day(&ctx.ws, spec)?;
    let engine_name = engine_name(ctx, engine);
    let engine = ctx.engine(&engine_name)?;
    let case = default_case(ctx, day, input)?;
    let opts =
        RunOptions { threads: f.threads, max_rows: if f.show || f.grid { 10_000 } else { 50 }, ..Default::default() };
    let title = DayInfo::load(&ctx.ws.day_dir(day).join("day.toml"))?.title.unwrap_or_default();
    ui::heading(format!("{day} {title}"));
    println!("{}", dim(format!("{} · {}", ctx.engine_version(&engine_name), case.label)));

    let mut failed = false;
    for p in parts(part)? {
        if !Solution::exists(&ctx.ws, day, p, &engine_name) {
            println!("  part {p}  {}", dim("no solution yet"));
            continue;
        }
        let sol = Solution::load(&ctx.ws, day, p, &engine_name)?;
        let ev = evaluate(ctx, engine.as_ref(), &sol, &case, &opts, "run");
        match &ev.result {
            Ok(r) => {
                let ans = r.answer.as_deref().unwrap_or("(no rows)");
                let note = match (ev.verdict, case.expected(p)) {
                    (Verdict::Fail, Some(e)) => red(format!("expected {e}")),
                    (Verdict::Pass, _) => green("verified"),
                    _ => String::new(),
                };
                println!(
                    "  part {p}  {} {}  {}  {}",
                    ev.verdict.mark(),
                    bold(ans),
                    note,
                    dim(format!(
                        "{} (load {} · lib {} · setup {})",
                        ui::ms(r.timing.solve),
                        ui::ms(r.timing.load),
                        ui::ms(r.timing.lib),
                        ui::ms(r.timing.setup)
                    ))
                );
                if f.show || f.grid {
                    println!("{}", ui::result(&r.result, f.grid));
                }
                if f.explain {
                    let mut prepared = runner::prepare(&ctx.ws, engine.as_ref(), day, &case.input, &opts)?;
                    let (last, prefix) = sol.part_file.statements.split_last().context("empty part")?;
                    for s in prefix {
                        prepared.session.execute(&s.text)?;
                    }
                    println!("{}", prepared.session.explain(&last.text)?);
                }
                failed |= ev.verdict == Verdict::Fail;
            }
            Err(e) => {
                println!("  part {p}  {} {}", ev.verdict.mark(), red(e));
                failed = true;
            }
        }
    }
    Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

// ---------------------------------------------------------------------------

pub struct TestFlags {
    pub changed: bool,
    pub staged: bool,
    pub paranoid: bool,
    pub bisect: bool,
    pub examples_only: bool,
    pub quiet: bool,
}

pub fn days_in(ctx: &Ctx, spec: &DaySpec) -> Result<Vec<DayId>> {
    Ok(match scope(spec)? {
        Scope::All => ctx.ws.days(),
        Scope::Year(y) => ctx.ws.days().into_iter().filter(|d| d.year == y).collect(),
        Scope::Day(d) => vec![d],
    })
}

pub fn test(ctx: &Ctx, spec: &DaySpec, engines: &[String], f: TestFlags) -> Result<ExitCode> {
    let days = if f.changed { git::changed_days(&ctx.ws, f.staged)? } else { days_in(ctx, spec)? };
    if days.is_empty() {
        if !f.quiet {
            println!("{}", dim("nothing to test"));
        }
        return Ok(ExitCode::SUCCESS);
    }
    let (mut pass, mut fail, mut unknown, mut errors, mut ran) = (0, 0, 0, 0, 0);
    let mut not_started = BTreeSet::new();
    for day in days {
        let title = DayInfo::load(&ctx.ws.day_dir(day).join("day.toml"))?.title.unwrap_or_default();
        let engines = if engines.is_empty() { ctx.day_engines(day) } else { engines.to_vec() };
        let mut cases = runner::cases(&ctx.ws, day)?;
        if f.examples_only {
            cases.retain(|c| !c.is_real);
        }
        let mut lines = Vec::new();
        let mut details = Vec::new();
        for en in &engines {
            let engine = match ctx.engine(en) {
                Ok(e) => e,
                Err(e) => {
                    errors += 1;
                    details.push(format!("    {} {en}: {e:#}", red("!")));
                    continue;
                }
            };
            for (ci, case) in cases.iter().enumerate() {
                let mut cells = Vec::new();
                for p in [1u8, 2] {
                    if !Solution::exists(&ctx.ws, day, p, en) || (!case.is_real && case.expected(p).is_none()) {
                        cells.push(dim(format!("{:<18}", "–")).to_string());
                        continue;
                    }
                    if scaffold::is_starter(&ctx.ws, day, p, en) {
                        not_started.insert((day, p));
                        cells.push(dim(format!("{:<18}", "not started")).to_string());
                        continue;
                    }
                    let sol = match Solution::load(&ctx.ws, day, p, en) {
                        Ok(s) => s,
                        Err(e) => {
                            errors += 1;
                            details.push(format!("    {} part {p}: {e:#}", red("!")));
                            continue;
                        }
                    };
                    ran += 1;
                    let ev = evaluate(ctx, engine.as_ref(), &sol, case, &RunOptions::default(), "test");
                    match ev.verdict {
                        Verdict::Pass => pass += 1,
                        Verdict::Unknown => unknown += 1,
                        Verdict::Fail => fail += 1,
                        Verdict::Error => errors += 1,
                    }
                    let shown = match &ev.result {
                        Ok(r) if case.is_real && ev.verdict == Verdict::Pass => ui::ms(r.timing.solve),
                        Ok(r) => r.answer.clone().unwrap_or_else(|| "(no rows)".into()),
                        Err(_) => "error".into(),
                    };
                    cells.push(format!("{} {:<16}", ev.verdict.mark(), shown));
                    match (&ev.result, ev.verdict) {
                        (Ok(r), Verdict::Fail) => details.push(format!(
                            "    {} {en} part {p} {}: expected {}, got {}",
                            red(FAIL),
                            case.label,
                            case.expected(p).unwrap_or("?"),
                            r.answer.as_deref().unwrap_or("(no rows)")
                        )),
                        (Err(e), _) => details.push(format!("    {} {en} part {p} {}: {e}", red("!"), case.label)),
                        _ => {}
                    }
                    if f.paranoid && case.is_real {
                        match runner::determinism_check(&ctx.ws, engine.as_ref(), &sol, &case.input) {
                            Ok(variants) => {
                                let answers: BTreeSet<_> = variants.iter().map(|(_, a)| format!("{a:?}")).collect();
                                if answers.len() > 1 {
                                    fail += 1;
                                    details.push(format!(
                                        "    {} {en} part {p}: answer depends on row order / parallelism:",
                                        red(FAIL)
                                    ));
                                    for (label, a) in variants {
                                        details.push(format!(
                                            "        {label:<20} {}",
                                            match a {
                                                Ok(a) => a.unwrap_or_else(|| "(no rows)".into()),
                                                Err(e) => format!("error: {e}"),
                                            }
                                        ));
                                    }
                                }
                            }
                            Err(e) => details.push(format!("    {} paranoid check: {e:#}", red("!"))),
                        }
                    }
                }
                let eng_col = if ci == 0 { format!("{en:<9}") } else { " ".repeat(9) };
                lines.push(format!("  {} {:<11} {}", cyan(eng_col), case.label, cells.join(" ")));
            }
            if cases.is_empty() {
                lines.push(format!("  {} {}", cyan(format!("{en:<9}")), dim("no examples or input yet")));
            }
        }
        let bad = !details.is_empty();
        if !f.quiet || bad {
            println!("{} {}", bold(day), title);
            for l in lines {
                println!("{l}");
            }
            for d in details {
                println!("{d}");
            }
        }
    }
    let mut summary = format!("{pass} passed · {fail} failed · {errors} errors · {unknown} not submitted");
    if !not_started.is_empty() {
        summary +=
            &format!(" · {} part{} not started", not_started.len(), if not_started.len() == 1 { "" } else { "s" });
    }
    if !f.quiet || fail + errors > 0 {
        println!("\n{}", if fail + errors == 0 { green(&summary) } else { red(&summary) });
    }
    let code = if fail > 0 {
        1
    } else if errors > 0 || (f.bisect && ran == 0) {
        if f.bisect { 125 } else { 1 }
    } else {
        0
    };
    Ok(ExitCode::from(code))
}

// ---------------------------------------------------------------------------

pub fn watch(ctx: &Ctx, spec: &DaySpec, part: Option<u8>, engine: Option<String>) -> Result<ExitCode> {
    use notify_debouncer_full::{new_debouncer, notify::RecursiveMode};
    let day = resolve_day(&ctx.ws, spec)?;
    let en = engine_name(ctx, engine);
    let engine = ctx.engine(&en)?;
    let parts = parts(part)?;

    let (tx, rx) = std::sync::mpsc::channel();
    let mut debouncer = new_debouncer(Duration::from_millis(120), None, tx)?;
    for dir in [ctx.ws.day_dir(day), ctx.ws.lib_dir(), ctx.ws.day_data_dir(day)] {
        if dir.exists() {
            debouncer.watch(&dir, RecursiveMode::Recursive)?;
        }
    }

    loop {
        ui::clear_screen();
        let now = jiff::ZonedDateTime::now().strftime("%H:%M:%S").to_string();
        println!(
            "{} {}  {}",
            bold(format!("watch {day}")),
            dim(format!("· {} · {now}", ctx.engine_version(&en))),
            dim("(ctrl-c to stop)")
        );
        let cases = runner::cases(&ctx.ws, day).unwrap_or_default();
        if cases.is_empty() {
            println!(
                "{}",
                yellow("no examples or input yet: add inputs/<y>/<dd>/examples/1.txt + meta.toml, or `aocsql fetch`")
            );
        }
        for case in &cases {
            for &p in &parts {
                let sol = match Solution::load(&ctx.ws, day, p, &en) {
                    Ok(s) => s,
                    Err(_) => continue,
                };
                let ev = evaluate(ctx, engine.as_ref(), &sol, case, &RunOptions::default(), "watch");
                let label = format!("{:<10} part {p}", case.label);
                match &ev.result {
                    Ok(r) => {
                        let ans = r.answer.as_deref().unwrap_or("(no rows)");
                        let extra = match ev.verdict {
                            Verdict::Fail => red(format!("expected {}", case.expected(p).unwrap_or("?"))),
                            _ => String::new(),
                        };
                        println!(
                            "  {} {label}  {}  {extra} {}",
                            ev.verdict.mark(),
                            bold(ans),
                            dim(ui::ms(r.timing.solve))
                        );
                    }
                    Err(e) => println!("  {} {label}  {}\n", ev.verdict.mark(), red(e)),
                }
            }
        }
        // Wait for a relevant change.
        loop {
            match rx.recv() {
                Ok(Ok(events)) => {
                    let relevant = events.iter().flat_map(|e| e.paths.iter()).any(|p| {
                        p.extension().and_then(|x| x.to_str()).is_some_and(|x| matches!(x, "sql" | "toml" | "txt"))
                    });
                    if relevant {
                        break;
                    }
                }
                Ok(Err(_)) => continue,
                Err(_) => return Ok(ExitCode::SUCCESS),
            }
        }
    }
}

// ---------------------------------------------------------------------------

pub struct InspectFlags {
    pub sample: usize,
    pub steps: Option<String>,
    pub max_iter: usize,
    pub grid: bool,
    pub animate: bool,
    pub fps: f64,
}

pub fn inspect(
    ctx: &Ctx,
    spec: &DaySpec,
    part: u8,
    engine: Option<String>,
    input: &InputArgs,
    f: InspectFlags,
) -> Result<ExitCode> {
    let day = resolve_day(&ctx.ws, spec)?;
    let en = engine_name(ctx, engine);
    let engine = ctx.engine(&en)?;
    let case = default_case(ctx, day, input)?;
    let sol = Solution::load(&ctx.ws, day, part, &en)?;
    let mut prepared = runner::prepare(&ctx.ws, engine.as_ref(), day, &case.input, &RunOptions::default())?;
    let (last, prefix) = sol.part_file.statements.split_last().context("empty part file")?;
    for s in prefix {
        prepared.session.execute(&s.text)?;
    }
    let session = prepared.session.as_mut();
    println!("{}", bold(format!("{day} part {part} · {} · {}", ctx.engine_version(&en), case.label)));

    if let Some(cte) = f.steps {
        let sample = if f.grid { 100_000 } else { f.sample };
        // Fixed canvas for frames: the extent of the input grid, if the helper view exists.
        let canvas = if f.grid {
            session.query("SELECT r, c FROM grid", 1_000_000).ok().and_then(|r| viz::as_grid(&r)).map(|g| g.blank())
        } else {
            None
        };
        let frame = |res: &aocsql_core::engine::QueryResult| -> Option<String> {
            let g = viz::as_grid(res)?;
            Some(match &canvas {
                Some(c) => {
                    let mut c = c.clone();
                    c.overlay(&g);
                    c.render()
                }
                None => g.render(),
            })
        };
        let frame_delay = Duration::from_secs_f64(1.0 / f.fps.max(0.1));
        if !f.animate {
            println!("{}", dim(format!("{:>6}  {:>10}  {:>10}", "iter", "rows", "time")));
        }
        let report = runner::step(session, &last.text, &cte, f.max_iter, sample, |it| {
            if f.animate && f.grid {
                if let Some(g) = frame(&it.sample) {
                    ui::clear_screen();
                    println!("{} iteration {} · {} rows", bold(&cte), it.n, it.rows);
                    print!("{g}");
                    std::thread::sleep(frame_delay);
                }
            } else {
                println!("{:>6}  {:>10}  {:>10}", it.n, it.rows, ui::ms(it.elapsed));
                if f.grid {
                    if let Some(g) = frame(&it.sample) {
                        print!("{g}");
                    }
                } else if f.sample > 0 && it.n == 0 {
                    println!("{}", ui::table(&it.sample));
                }
            }
            true
        })?;
        let semantics = if report.distinct { "UNION" } else { "UNION ALL" };
        println!(
            "{} {} · {} iterations · {} rows total · {}",
            if report.converged { green("converged") } else { yellow("stopped") },
            report.cte,
            report.iterations.len(),
            report.total_rows,
            semantics
        );
        if report.using_key {
            println!(
                "{}",
                yellow("note: USING KEY semantics are not emulated by the stepper (rows are appended, not replaced)")
            );
        }
        if let Some(last) = report.iterations.last()
            && f.sample > 0
            && !f.grid
        {
            println!("{}", dim(format!("last non-empty iteration ({}):", last.n)));
            println!("{}", ui::table(&last.sample));
        }
        return Ok(ExitCode::SUCCESS);
    }

    let reports = runner::inspect(session, &last.text, f.sample)?;
    let mut t = comfy_table::Table::new();
    t.load_style(comfy_table::presets::UTF8_FULL_CONDENSED);
    t.set_header(vec!["#", "CTE", "rows", "cumulative", ""]);
    for (i, r) in reports.iter().enumerate() {
        t.add_row(vec![
            (i + 1).to_string(),
            r.name.clone(),
            r.rows.map(|n| n.to_string()).unwrap_or_else(|| "error".into()),
            ui::ms(r.cumulative),
            if r.recursive { "recursive · try --steps".into() } else { String::new() },
        ]);
    }
    println!("{t}");
    for r in &reports {
        println!(
            "\n{} {}",
            cyan(format!("── {}", r.name)),
            dim(r.rows.map(|n| format!("({n} rows)")).unwrap_or_default())
        );
        match &r.error {
            Some(e) => println!("{}", red(e)),
            None => println!("{}", ui::result(&r.sample, f.grid)),
        }
    }
    let t0 = Instant::now();
    let res = session.query(&last.text, 20)?;
    println!("\n{} {}", cyan("── result"), dim(ui::ms(t0.elapsed())));
    println!("{}", ui::result(&res, f.grid));
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------------------

pub fn query(
    ctx: &Ctx,
    args: &[String],
    engine: Option<String>,
    input: &InputArgs,
    grid: bool,
    limit: usize,
) -> Result<ExitCode> {
    let (sql, day_args) = args.split_last().context("no SQL given")?;
    let day = resolve_day(&ctx.ws, &DaySpec { spec: day_args.to_vec() })?;
    let en = engine_name(ctx, engine);
    let engine = ctx.engine(&en)?;
    let case = default_case(ctx, day, input)?;
    let mut prepared = runner::prepare(&ctx.ws, engine.as_ref(), day, &case.input, &RunOptions::default())?;
    let stmts = split_statements(sql);
    let (last, prefix) = stmts.split_last().context("no SQL given")?;
    for s in prefix {
        prepared.session.execute(&s.text)?;
    }
    let t = Instant::now();
    let res = prepared.session.query(&last.text, limit)?;
    println!("{}", ui::result(&res, grid));
    eprintln!("{}", dim(format!("{} rows · {}", res.rows.len(), ui::ms(t.elapsed()))));
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------------------

pub fn matrix(ctx: &Ctx, spec: &DaySpec, engines: &[String]) -> Result<ExitCode> {
    let engines = if engines.is_empty() { aocsql_core::engine::available(&ctx.ws) } else { engines.to_vec() };
    let days = days_in(ctx, spec)?;
    let mut t = comfy_table::Table::new();
    t.load_style(comfy_table::presets::UTF8_FULL_CONDENSED);
    let mut header = vec!["day".to_string(), "part".to_string()];
    header.extend(engines.iter().map(|e| e.to_string()));
    header.push("agree".into());
    t.set_header(header);
    let mut any_fail = false;

    for day in days {
        let cases = runner::cases(&ctx.ws, day)?;
        for p in [1u8, 2] {
            if !engines.iter().any(|e| Solution::exists(&ctx.ws, day, p, e)) {
                continue;
            }
            let mut row = vec![day.to_string(), p.to_string()];
            let mut real_answers = BTreeSet::new();
            for en in &engines {
                let cell = (|| -> Result<String> {
                    if !Solution::exists(&ctx.ws, day, p, en) {
                        return Ok("–".into());
                    }
                    let engine = ctx.engine(en)?;
                    let sol = Solution::load(&ctx.ws, day, p, en)?;
                    let mut worst = Verdict::Pass;
                    let mut time = None;
                    for case in &cases {
                        let ev = evaluate(ctx, engine.as_ref(), &sol, case, &RunOptions::default(), "matrix");
                        worst = worst.max(ev.verdict);
                        if case.is_real
                            && let Ok(r) = &ev.result
                        {
                            time = Some(r.timing.solve);
                            real_answers.insert(r.answer.clone());
                        }
                    }
                    if cases.is_empty() {
                        return Ok(dim("no data"));
                    }
                    Ok(format!("{} {}", worst.mark(), time.map(ui::ms).unwrap_or_default()))
                })()
                .unwrap_or_else(|e| red(format!("! {}", e.to_string().lines().next().unwrap_or(""))));
                any_fail |= cell.contains(FAIL) || cell.contains('!');
                row.push(cell);
            }
            row.push(match real_answers.len() {
                0 => dim("–"),
                1 => green("="),
                _ => {
                    any_fail = true;
                    red("≠ engines disagree")
                }
            });
            t.add_row(row);
        }
    }
    println!("{t}");
    for en in &engines {
        println!("{}", dim(format!("{en}: {}", ctx.engine_version(en))));
    }
    Ok(if any_fail { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

// ---------------------------------------------------------------------------

pub fn bench(ctx: &Ctx, spec: &DaySpec, part: Option<u8>, engine: Option<String>, runs: usize) -> Result<ExitCode> {
    let day = resolve_day(&ctx.ws, spec)?;
    let en = engine_name(ctx, engine);
    let engine = ctx.engine(&en)?;
    let case = runner::case(&ctx.ws, day, &InputSel::Real)?;
    let best = ctx.history().and_then(|h| h.best_times().ok()).unwrap_or_default();
    println!("{}", bold(format!("bench {day} · {} · {runs} runs (+1 warm-up)", ctx.engine_version(&en))));
    for p in parts(part)? {
        if !Solution::exists(&ctx.ws, day, p, &en) {
            continue;
        }
        let sol = Solution::load(&ctx.ws, day, p, &en)?;
        runner::run(&ctx.ws, engine.as_ref(), &sol, &case.input, &RunOptions::default())?; // warm-up
        let mut times: Vec<f64> = Vec::with_capacity(runs);
        let mut answer = None;
        for _ in 0..runs.max(1) {
            let r = runner::run(&ctx.ws, engine.as_ref(), &sol, &case.input, &RunOptions::default())?;
            times.push(r.timing.solve.as_secs_f64() * 1000.0);
            answer = r.answer;
        }
        times.sort_by(f64::total_cmp);
        let median = times[times.len() / 2];
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let prev = best.get(&(day, p, en.clone()));
        let delta = prev
            .map(|b| {
                let d = (median - b) / b * 100.0;
                let s = format!("{d:+.1}% vs best {b:.2} ms");
                if d > 5.0 {
                    red(s)
                } else if d < -5.0 {
                    green(s)
                } else {
                    dim(s)
                }
            })
            .unwrap_or_default();
        println!(
            "  part {p}  median {}  min {:.2}  mean {:.2}  max {:.2} ms  {delta}",
            bold(format!("{median:.2} ms")),
            times[0],
            mean,
            times[times.len() - 1]
        );
        let verdict = Verdict::of(answer.as_deref(), case.expected(p));
        ctx.record(RunRecord {
            day: Some(day),
            part: p,
            engine: en.clone(),
            engine_version: ctx.engine_version(&en),
            input: case.label.clone(),
            input_sha: sha256_hex(case.input.raw.as_bytes())[..16].to_string(),
            answer,
            verdict: verdict.word().into(),
            solve_ms: median,
            total_ms: median,
            sql_sha: sol.fingerprint(),
            kind: "bench".into(),
        });
    }
    Ok(ExitCode::SUCCESS)
}
