//! init · login · logout · new · fetch · submit

use crate::cmd_solve::{default_case, engine_name};
use crate::ctx::Ctx;
use crate::ui::{bold, dim, green, red, yellow};
use crate::{DaySpec, InputArgs, resolve_day};
use anyhow::{Context, Result, bail};
use aocsql_core::aoc::{self, Client, Submission};
use aocsql_core::meta::{DataMeta, DayInfo, Guard, guard};
use aocsql_core::runner::{self, RunOptions, Solution};
use aocsql_core::{DayId, flow, git, scaffold};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

pub fn init(dir: Option<PathBuf>) -> Result<ExitCode> {
    let dir = dir.unwrap_or(std::env::current_dir()?);
    std::fs::create_dir_all(&dir)?;
    let created = scaffold::init_workspace(&dir)?;
    for p in &created {
        println!("  {} {}", green("+"), p.strip_prefix(&dir).unwrap_or(p).display());
    }
    if !git::is_repo(&dir) {
        let ok = std::process::Command::new("git")
            .arg("init")
            .arg("-q")
            .current_dir(&dir)
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            println!("  {} git repository", green("+"));
        }
    }
    println!("\n{} next: `aocsql ui`, or `aocsql login` and `aocsql new <year> <day>`", bold("workspace ready."));
    Ok(ExitCode::SUCCESS)
}

/// Log in through a browser window aocsql opens. Returns whether it worked.
fn login_window(ws: Option<&aocsql_core::Workspace>, browser: &str) -> Result<bool> {
    println!("opening adventofcode.com in a separate {browser} window: log in there (GitHub, Google, Reddit…)");
    println!(
        "{}",
        dim(
            "(it closes by itself within 30 s of logging in, sooner if you quit it; its profile is then deleted. Ctrl-C cancels)"
        )
    );
    match aoc::sign_in_with_window(ws, &|| false)? {
        aoc::WindowSignIn::SignedIn { user, saved_to, .. } => {
            println!(
                "{} as {}  {}",
                green("signed in"),
                bold(&user),
                dim(format!("(saved to {})", saved_to.display()))
            );
            return Ok(true);
        }
        aoc::WindowSignIn::TimedOut => println!("{} nobody logged in within 10 minutes", red("not signed in:")),
        aoc::WindowSignIn::Closed | aoc::WindowSignIn::Cancelled => {
            println!("{} the window was closed before the login finished", red("not signed in:"))
        }
    }
    println!("run `aocsql login --window` to try again, or `aocsql login --paste`");
    Ok(false)
}

/// Sign in with the adventofcode.com session a local browser already has, else in a login
/// window; or with a pasted one.
pub fn login(ws: Option<&aocsql_core::Workspace>, window: bool, paste: bool) -> Result<ExitCode> {
    use std::io::IsTerminal;
    let client_for = |token: String| match ws {
        Some(ws) => Client::with_session(ws, token),
        None => Client::standalone(token),
    };
    if paste {
        let token =
            aoc::normalize_session(&read_secret("Paste the value of the adventofcode.com `session` cookie: ")?)?;
        let user = client_for(token.clone())
            .whoami(DayId::current_event_year())?
            .context("adventofcode.com did not accept this session (expired, or not the `session` cookie)")?;
        let path = aoc::save_session(&token)?;
        println!("{} as {}  {}", green("signed in"), bold(&user), dim(format!("(saved to {})", path.display())));
    } else if window {
        let browser = aoc::login_window_browser().context(
            "can't open a login window here (it needs a screen and Chrome, Brave, Edge, Vivaldi, Chromium or \
             Firefox, on macOS or Linux); use `aocsql login --paste`",
        )?;
        if !login_window(ws, browser)? {
            return Ok(ExitCode::FAILURE);
        }
    } else {
        println!("{}", dim("looking for an adventofcode.com sign-in in your browsers…"));
        #[cfg(target_os = "macos")]
        println!(
            "{}",
            dim(
                "(for Chrome, Brave, Edge or Arc, macOS asks whether `security` may use the browser's Safe Storage key: choose Allow, not Always Allow)"
            )
        );
        match aoc::sign_in_from_browser(ws)? {
            aoc::BrowserSignIn::SignedIn { user, browser, profile, saved_to, .. } => println!(
                "{} as {}  {}",
                green("signed in"),
                bold(&user),
                dim(format!("(from {browser}, profile {profile}; saved to {})", saved_to.display()))
            ),
            aoc::BrowserSignIn::NotFound { searched, blocked, rejected, problems } => {
                for p in &problems {
                    println!("  {} {p}", yellow("!"));
                }
                // Someone is here to log in, and a browser can open: do that instead of explaining.
                if std::io::stdin().is_terminal()
                    && let Some(browser) = aoc::login_window_browser()
                {
                    println!("{}", dim("no usable sign-in found"));
                    let ok = login_window(ws, browser)?;
                    if ok {
                        note_env_session();
                    }
                    return Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE });
                }
                let readable: Vec<_> = searched.iter().filter(|b| !blocked.contains(b)).copied().collect();
                if rejected == 0 && readable.is_empty() && !blocked.is_empty() {
                    // Nothing could be looked at: don't claim the user isn't signed in.
                    println!("{} couldn't read {}", red("no sign-in found:"), blocked.join(", "));
                    println!("  {} `aocsql login --paste`  (recommended; you sign in about once a month)", green("→"));
                    println!(
                        "  {} or allow your terminal under System Settings → Privacy & Security → Full Disk Access \
                         {}",
                        dim("→"),
                        dim("(this lets everything you run in it read all your files)")
                    );
                    return Ok(ExitCode::FAILURE);
                }
                let why = if searched.is_empty() {
                    "no supported browser found".to_string()
                } else if rejected > 0 {
                    format!("the session in {} has expired", readable.join(", "))
                } else {
                    format!("not signed in to adventofcode.com in {}", readable.join(", "))
                };
                println!("{} {why}", red("no sign-in found:"));
                println!(
                    "log in at {} in your browser and run `aocsql login` again, or `aocsql login --paste`",
                    bold("https://adventofcode.com/auth/login")
                );
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    note_env_session();
    Ok(ExitCode::SUCCESS)
}

fn note_env_session() {
    if aoc::session_source() == Some("env") {
        println!("{}", yellow("note: AOC_SESSION is set in your environment (or .env) and takes precedence"));
    }
}

pub fn logout() -> Result<ExitCode> {
    if aoc::clear_session()? {
        println!("{}", green("signed out; the stored session was deleted"));
    } else {
        println!("{}", dim("no stored session"));
    }
    if aoc::session_source() == Some("env") {
        println!("{}", yellow("note: AOC_SESSION is still set in your environment (or .env)"));
    }
    Ok(ExitCode::SUCCESS)
}

/// Read a line from stdin without echoing it when stdin is a terminal.
fn read_secret(prompt: &str) -> Result<String> {
    use std::io::{BufRead, IsTerminal};
    let tty = std::io::stdin().is_terminal();
    if tty {
        print!("{prompt}");
        std::io::stdout().flush()?;
    }
    #[cfg(unix)]
    let restore = tty
        && std::process::Command::new("stty")
            .arg("-echo")
            .stdin(std::process::Stdio::inherit())
            .status()
            .is_ok_and(|s| s.success());
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line);
    #[cfg(unix)]
    if restore {
        let _ = std::process::Command::new("stty").arg("echo").stdin(std::process::Stdio::inherit()).status();
        println!();
    }
    read?;
    Ok(line)
}

fn wait_for_unlock(day: DayId) {
    loop {
        let left = jiff::Timestamp::now().until(day.unlock_time()).map(|s| s.get_seconds()).unwrap_or(0);
        if left <= 0 {
            break;
        }
        print!("\r{} unlocks in {:02}:{:02}:{:02} ", day, left / 3600, (left / 60) % 60, left % 60);
        let _ = std::io::stdout().flush();
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    // AoC can take a moment to publish; a small grace period avoids a 404.
    std::thread::sleep(std::time::Duration::from_secs(2));
    println!("\r{} unlocked!                ", day);
}

pub fn new(ctx: &Ctx, spec: &DaySpec, wait: bool, no_fetch: bool) -> Result<ExitCode> {
    let day = resolve_day(&ctx.ws, spec)?;
    let created = scaffold::new_day(&ctx.ws, day, None)?;
    for p in &created {
        println!("  {} {}", green("+"), p.strip_prefix(&ctx.ws.root).unwrap_or(p).display());
    }
    if no_fetch {
        return Ok(ExitCode::SUCCESS);
    }
    if aoc::session_token().is_none() {
        println!("{}", dim("not signed in to adventofcode.com; skipping download (run `aocsql login`)"));
        return Ok(ExitCode::SUCCESS);
    }
    if !day.is_unlocked() && !wait {
        println!("{}", dim(format!("{day} is still locked; run `aocsql fetch {day} --wait` to grab it at unlock")));
        return Ok(ExitCode::SUCCESS);
    }
    fetch_day(ctx, day, wait)?;
    Ok(ExitCode::SUCCESS)
}

pub fn fetch(ctx: &Ctx, spec: &DaySpec, wait: bool) -> Result<ExitCode> {
    let day = resolve_day(&ctx.ws, spec)?;
    if !ctx.ws.day_dir(day).exists() {
        scaffold::new_day(&ctx.ws, day, None)?;
    }
    fetch_day(ctx, day, wait)?;
    Ok(ExitCode::SUCCESS)
}

fn fetch_day(ctx: &Ctx, day: DayId, wait: bool) -> Result<()> {
    if wait && !day.is_unlocked() {
        wait_for_unlock(day);
    }
    let client = Client::new(&ctx.ws)?;
    let report = flow::fetch_day(&ctx.ws, &client, day)?;
    let input = ctx.ws.input_path(day);
    let shown = input.strip_prefix(&ctx.ws.root).unwrap_or(&input).display();
    match report.input_lines {
        Some(lines) => println!("  {} {shown} {}", green("+"), dim(format!("({lines} lines)"))),
        None => println!("  {} {shown} {}", dim("="), dim("(cached; never re-downloaded)")),
    }
    for note in report.notes {
        println!("  {} {note}", green("·"));
    }
    Ok(())
}

fn refresh_puzzle(ctx: &Ctx, client: &Client, day: DayId) -> Result<()> {
    for note in flow::refresh_puzzle(&ctx.ws, client, day)? {
        println!("  {} {note}", green("·"));
    }
    Ok(())
}

pub fn submit(
    ctx: &Ctx,
    spec: &DaySpec,
    part: Option<u8>,
    answer: Option<String>,
    engine: Option<String>,
    force: bool,
    commit: bool,
) -> Result<ExitCode> {
    let day = resolve_day(&ctx.ws, spec)?;
    let meta = DataMeta::load(&ctx.ws.meta_path(day))?;
    let part = match part {
        Some(p @ (1 | 2)) => p,
        Some(p) => bail!("part must be 1 or 2, got {p}"),
        None if meta.answers.part1.is_none() => 1,
        None => 2,
    };
    let en = engine_name(ctx, engine);

    // Compute the answer unless given, and keep provenance for the commit.
    let mut provenance = git::Provenance {
        day: Some(day),
        part,
        title: DayInfo::load(&ctx.ws.day_dir(day).join("day.toml"))?.title,
        engine: en.clone(),
        engine_version: ctx.engine_version(&en),
        ..Default::default()
    };
    let answer = match answer {
        Some(a) => a,
        None => {
            let engine = ctx.engine(&en)?;
            let sol = Solution::load(&ctx.ws, day, part, &en)?;
            let case = default_case(ctx, day, &InputArgs::default())?;
            if !case.is_real {
                bail!("no real input for {day}; fetch it first");
            }
            // Never submit something that fails a known example.
            for ex in runner::cases(&ctx.ws, day)?.iter().filter(|c| !c.is_real) {
                if let Some(exp) = ex.expected(part) {
                    let r = runner::run(&ctx.ws, engine.as_ref(), &sol, &ex.input, &RunOptions::default())?;
                    if r.answer.as_deref() != Some(exp) && !force {
                        bail!(
                            "{} gives {} but {exp} is expected — not submitting (use --force to override)",
                            ex.label,
                            r.answer.as_deref().unwrap_or("(no rows)")
                        );
                    }
                }
            }
            let r = runner::run(&ctx.ws, engine.as_ref(), &sol, &case.input, &RunOptions::default())?;
            provenance.solve_ms = r.timing.solve.as_secs_f64() * 1000.0;
            provenance.sql_sha = sol.fingerprint();
            r.answer.context("the solution returned no rows")?
        }
    };
    provenance.answer = answer.clone();

    if !force {
        match guard(&meta, part, &answer) {
            Guard::Submit => {}
            Guard::Known { correct } => {
                let ok = correct.trim() == answer.trim();
                println!(
                    "part {part} is already solved ({correct}); your answer {} it",
                    if ok { green("matches") } else { red("does not match") }
                );
                return Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE });
            }
            Guard::AlreadyRejected { hint } => {
                println!(
                    "{} {answer} was already rejected{}",
                    red("not submitting:"),
                    hint.map(|h| format!(" ({h})")).unwrap_or_default()
                );
                return Ok(ExitCode::FAILURE);
            }
            Guard::OutOfBounds { reason } => {
                println!("{} {reason}", red("not submitting:"));
                return Ok(ExitCode::FAILURE);
            }
        }
    }

    println!("submitting {} for {day} part {part}…", bold(&answer));
    let client = Client::new(&ctx.ws)?;
    let outcome = client.submit(day, part, &answer)?;
    flow::record_submission(&ctx.ws, day, part, &answer, &outcome)?;
    let code = match outcome {
        Submission::Correct => {
            println!("{}", green(format!("⭐ correct! {day} part {part}")));
            if part == 1 {
                // Part 2 just became visible: pick up its examples.
                if let Err(e) = refresh_puzzle(ctx, &client, day) {
                    println!("{}", dim(format!("(couldn't refresh the puzzle page: {e:#})")));
                }
            }
            if (commit || ctx.ws.config.git.auto_commit) && git::is_repo(&ctx.ws.root) {
                match git::commit_solution(&ctx.ws, &provenance) {
                    Ok(Some(rev)) => println!("  {} committed {rev} with provenance trailers", green("·")),
                    Ok(None) => {}
                    Err(e) => println!("  {} commit failed: {e:#}", yellow("!")),
                }
            }
            ExitCode::SUCCESS
        }
        Submission::Incorrect { hint, wait } => {
            println!(
                "{}{}{}",
                red("wrong answer"),
                hint.as_ref().map(|h| format!(" — {h}")).unwrap_or_default(),
                wait.as_ref().map(|w| dim(format!(" · wait {w}"))).unwrap_or_default()
            );
            ExitCode::FAILURE
        }
        Submission::TooSoon { wait } => {
            println!("{}{}", yellow("too soon"), wait.map(|w| format!(" — {w} left")).unwrap_or_default());
            ExitCode::FAILURE
        }
        Submission::AlreadySolved => {
            println!("{}", yellow("AoC says this level is already complete (or locked)."));
            if let Err(e) = refresh_puzzle(ctx, &client, day) {
                println!("{}", dim(format!("(couldn't refresh: {e:#})")));
            }
            ExitCode::FAILURE
        }
        Submission::Unknown(text) => {
            println!("{}\n{text}", yellow("unrecognized response:"));
            ExitCode::FAILURE
        }
    };
    Ok(code)
}

/// `aocsql commit`: re-run, require a match with the known answer, commit with provenance.
pub fn commit(ctx: &Ctx, spec: &DaySpec, part: Option<u8>, engine: Option<String>) -> Result<ExitCode> {
    let day = resolve_day(&ctx.ws, spec)?;
    if !git::is_repo(&ctx.ws.root) {
        bail!("{} is not a git repository", ctx.ws.root.display());
    }
    let meta = DataMeta::load(&ctx.ws.meta_path(day))?;
    let en = engine_name(ctx, engine);
    let engine = ctx.engine(&en)?;
    let parts: Vec<u8> = match part {
        Some(p) => vec![p],
        None => [1u8, 2]
            .into_iter()
            .filter(|&p| meta.answers.get(p).is_some() && Solution::exists(&ctx.ws, day, p, &en))
            .collect(),
    };
    if parts.is_empty() {
        bail!("no solved part with a known answer for {day} (answers are recorded by `aocsql submit` or in meta.toml)");
    }
    for p in parts {
        let (outcome, prov) = flow::verify_and_commit(&ctx.ws, engine.as_ref(), ctx.engine_version(&en), day, p)?;
        match outcome {
            flow::CommitOutcome::Mismatch { got, known } => {
                println!("{} part {p}: got {got}, known answer is {known} — not committing", red("✗"));
                return Ok(ExitCode::FAILURE);
            }
            flow::CommitOutcome::Committed(rev) => println!(
                "{} part {p} verified · committed {rev} {}",
                green("✓"),
                dim(format!("({:.2} ms on {})", prov.solve_ms, prov.engine_version))
            ),
            flow::CommitOutcome::NothingToCommit => println!("{}", dim("nothing to commit")),
        }
    }
    Ok(ExitCode::SUCCESS)
}
