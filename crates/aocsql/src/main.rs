//! `aocsql` — Advent of Code in SQL.

mod cmd_aoc;
mod cmd_misc;
mod cmd_solve;
mod ctx;
mod mcp;
mod repl;
mod ui;
mod ui_aoc;
mod ui_server;

use anyhow::{Context, Result, bail};
use aocsql_core::{DayId, Workspace};
use clap::{Args, CommandFactory, Parser, Subcommand};
use ctx::Ctx;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "aocsql",
    version,
    about = "Advent of Code in SQL — pinned engines, pipeline inspector, recursive-CTE stepper, native git."
)]
#[command(propagate_version = true, arg_required_else_help = true)]
struct Cli {
    /// Run as if started in this directory.
    #[arg(short = 'C', long, global = true, value_name = "DIR")]
    dir: Option<PathBuf>,
    /// Don't record runs in .aocsql/history.duckdb.
    #[arg(long, global = true)]
    no_history: bool,
    #[command(subcommand)]
    command: Command,
}

/// `[YEAR] [DAY]`, `YEAR/DAY`, `DAY` (year inferred), or nothing (inferred from the
/// current directory, or today's puzzle in December).
#[derive(Args, Clone, Debug, Default)]
pub struct DaySpec {
    #[arg(value_name = "YEAR DAY", num_args = 0..=2)]
    pub spec: Vec<String>,
}

#[derive(Args, Clone, Debug, Default)]
pub struct InputArgs {
    /// Use example N (from meta.toml) instead of the real input.
    #[arg(short = 'x', long, value_name = "N", conflicts_with = "input")]
    pub example: Option<usize>,
    /// Use this file as input.
    #[arg(short = 'i', long, value_name = "FILE")]
    pub input: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum ExampleCmd {
    /// List the day's examples with their expected answers.
    List {
        #[command(flatten)]
        day: DaySpec,
    },
    /// Add an example: its input from --file (or pasted on stdin) and the expected answer(s).
    Add {
        #[command(flatten)]
        day: DaySpec,
        /// Read the example input from this file instead of stdin.
        #[arg(short, long, value_name = "FILE")]
        file: Option<PathBuf>,
        #[arg(long, value_name = "ANSWER")]
        part1: Option<String>,
        #[arg(long, value_name = "ANSWER")]
        part2: Option<String>,
    },
    /// Correct example N: only the answers you pass change (`--part2 ""` clears one).
    Set {
        #[command(flatten)]
        day: DaySpec,
        /// The example's number, as shown by `aocsql example list`.
        #[arg(short = 'x', long = "example", value_name = "N")]
        n: usize,
        /// Replace the example's input with this file.
        #[arg(short, long, value_name = "FILE")]
        file: Option<PathBuf>,
        #[arg(long, value_name = "ANSWER")]
        part1: Option<String>,
        #[arg(long, value_name = "ANSWER")]
        part2: Option<String>,
    },
    /// Remove example N and its file.
    Rm {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short = 'x', long = "example", value_name = "N")]
        n: usize,
    },
}

#[derive(Subcommand)]
enum Command {
    /// Create a new workspace (aoc.toml, helper library, templates, .gitignore).
    Init {
        /// Directory (default: current).
        dir: Option<PathBuf>,
    },
    /// Scaffold a day; downloads input + examples when a session token is configured.
    New {
        #[command(flatten)]
        day: DaySpec,
        /// Wait for the puzzle to unlock, then fetch.
        #[arg(long)]
        wait: bool,
        /// Don't contact adventofcode.com.
        #[arg(long)]
        no_fetch: bool,
    },
    /// Download input (once) and refresh the puzzle page (title, examples, answers).
    Fetch {
        #[command(flatten)]
        day: DaySpec,
        #[arg(long)]
        wait: bool,
    },
    /// Run a solution.
    Run {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long)]
        part: Option<u8>,
        #[arg(short, long)]
        engine: Option<String>,
        #[command(flatten)]
        input: InputArgs,
        /// Print the result rows (or grid) of the final statement.
        #[arg(short, long)]
        show: bool,
        /// Render the result as a grid when it has (r, c[, ch]) columns.
        #[arg(short, long)]
        grid: bool,
        /// Print the engine's execution profile (EXPLAIN ANALYZE).
        #[arg(long)]
        explain: bool,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Show, add, correct or remove examples: small inputs with expected answers that
    /// `test` checks before the real input (stored in inputs/<y>/<dd>/examples/).
    Example {
        #[command(subcommand)]
        action: ExampleCmd,
    },
    /// Your learnings for a day, in Markdown: opens $EDITOR on solutions/<y>/<dd>/notes.md
    /// (committed with the solution), or the private one beside the input.
    Notes {
        #[command(flatten)]
        day: DaySpec,
        /// The private note (inputs/<y>/<dd>/notes.md), for anything that quotes the puzzle.
        #[arg(long)]
        private: bool,
        /// Print the note instead of opening it.
        #[arg(long, conflicts_with = "add")]
        print: bool,
        /// Add this text instead of opening the note (under --section, when given).
        #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
        add: Option<String>,
        /// The `## section` --add goes under, e.g. "SQL techniques" (created if missing).
        #[arg(long, value_name = "NAME", requires = "add")]
        section: Option<String>,
    },
    /// Check solutions against examples and known answers (exit 1 on failure).
    Test {
        /// Nothing = all days; YEAR = one year; YEAR DAY = one day.
        #[command(flatten)]
        day: DaySpec,
        /// Engines to test (repeatable). Default: those declared in each day.toml.
        #[arg(short, long)]
        engine: Vec<String>,
        /// Only days changed in git (working tree, or staged with --staged).
        #[arg(long)]
        changed: bool,
        #[arg(long, requires = "changed")]
        staged: bool,
        /// Also re-run with shuffled/reversed input order and 1 thread to catch
        /// reliance on unspecified row order.
        #[arg(long)]
        paranoid: bool,
        /// Exit codes for `git bisect run`: 0 good, 1 bad, 125 skip (missing files, errors).
        #[arg(long)]
        bisect: bool,
        #[arg(long)]
        examples_only: bool,
        #[arg(short, long)]
        quiet: bool,
    },
    /// Re-run on every save: examples first, then the real input.
    Watch {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long)]
        part: Option<u8>,
        #[arg(short, long)]
        engine: Option<String>,
    },
    /// Show every CTE of a solution: rows, time, sample. With --steps, execute a
    /// recursive CTE one iteration at a time.
    Inspect {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long, default_value_t = 1)]
        part: u8,
        #[arg(short, long)]
        engine: Option<String>,
        #[command(flatten)]
        input: InputArgs,
        #[arg(long, default_value_t = 5)]
        sample: usize,
        /// Step through this recursive CTE iteration by iteration.
        #[arg(long, value_name = "CTE")]
        steps: Option<String>,
        #[arg(long, default_value_t = 10_000)]
        max_iter: usize,
        /// Render samples / iterations as grids.
        #[arg(short, long)]
        grid: bool,
        /// With --steps --grid: play iterations as an animation.
        #[arg(long)]
        animate: bool,
        #[arg(long, default_value_t = 12.0)]
        fps: f64,
    },
    /// Run ad-hoc SQL against a day's input and helper library.
    Query {
        /// `[YEAR DAY] SQL` — the SQL is always last.
        #[arg(value_name = "[YEAR DAY] SQL", num_args = 1..=3, required = true)]
        args: Vec<String>,
        #[arg(short, long)]
        engine: Option<String>,
        #[command(flatten)]
        input: InputArgs,
        #[arg(short, long)]
        grid: bool,
        #[arg(long, default_value_t = 200)]
        limit: usize,
    },
    /// Interactive SQL shell on a pinned engine with the day's input loaded.
    Repl {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long)]
        engine: Option<String>,
        #[command(flatten)]
        input: InputArgs,
    },
    /// Open the engine's own CLI (duckdb / sqlite3) with the input preloaded.
    Shell {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long)]
        engine: Option<String>,
        #[command(flatten)]
        input: InputArgs,
    },
    /// Submit an answer (computed if omitted), guarded by everything already known.
    Submit {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long)]
        part: Option<u8>,
        #[arg(short, long)]
        answer: Option<String>,
        #[arg(short, long)]
        engine: Option<String>,
        /// Skip the guard (known-wrong / out-of-bounds answers).
        #[arg(long)]
        force: bool,
        /// Commit the solution with provenance trailers on success (default: git.auto_commit).
        #[arg(long)]
        commit: bool,
    },
    /// Verify a solved part against its known answer, then commit it with provenance trailers.
    Commit {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long)]
        part: Option<u8>,
        #[arg(short, long)]
        engine: Option<String>,
    },
    /// Days × engines compatibility and timing table; flags engines that disagree.
    Matrix {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long)]
        engine: Vec<String>,
    },
    /// Time a solution over N runs on the real input; compares with your best.
    Bench {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long)]
        part: Option<u8>,
        #[arg(short, long)]
        engine: Option<String>,
        #[arg(short = 'n', long, default_value_t = 10)]
        runs: usize,
    },
    /// Query your run history (DuckDB). Default: the latest runs.
    History {
        /// SQL over table `runs`.
        #[arg(long)]
        sql: Option<String>,
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
    },
    /// SQL techniques and the days that use them (detected in the SQL, plus day.toml tags);
    /// --write saves TECHNIQUES.md.
    Techniques {
        /// Write TECHNIQUES.md at the workspace root.
        #[arg(long)]
        write: bool,
        /// Also list techniques no day uses yet.
        #[arg(long)]
        all: bool,
    },
    /// Tag a day with techniques the SQL doesn't show by itself (bfs, dynamic-programming, …).
    Tag {
        /// Tags to add (or remove with --remove). `aocsql techniques --all` lists known ones.
        #[arg(value_name = "TAG", required = true)]
        tags: Vec<String>,
        /// The day, as YEAR/DAY (default: from the current directory).
        #[arg(short, long, value_name = "YEAR/DAY")]
        day: Option<String>,
        #[arg(long)]
        remove: bool,
    },
    /// Progress table (stars, engines, best times); --write updates README.md.
    Progress {
        #[arg(long)]
        write: bool,
    },
    /// Stars recorded in git history via provenance trailers.
    Ledger,
    /// Git hooks.
    Hooks {
        #[command(subcommand)]
        action: HooksAction,
    },
    /// Export a standalone .sql script, or a zero-install HTML page (DuckDB-Wasm).
    Export {
        #[command(flatten)]
        day: DaySpec,
        #[arg(short, long, default_value_t = 1)]
        part: u8,
        #[arg(short, long)]
        engine: Option<String>,
        #[arg(long)]
        html: bool,
        /// Embed the real input in the .sql export (private — don't publish it).
        #[arg(long)]
        with_input: bool,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Environment fingerprint: exact engine versions, tools, configuration.
    Doctor {
        #[arg(long)]
        json: bool,
        /// Don't start PostgreSQL to report its version.
        #[arg(long)]
        skip_postgres: bool,
    },
    /// Lint SQL with sqruff.
    Lint { paths: Vec<PathBuf> },
    /// Format SQL with sqruff.
    Fmt { paths: Vec<PathBuf> },
    /// Model Context Protocol server on stdio: lets AI agents run, test, inspect and
    /// step through solutions.
    Mcp,
    /// Local web UI: editor, live results, CTE pipeline, recursive-CTE stepper, grids, tests.
    Ui {
        /// Port (the next free one is used if taken).
        #[arg(long, default_value_t = 7878)]
        port: u16,
        /// Don't open a browser.
        #[arg(long)]
        no_open: bool,
        /// Create a workspace here first if there is none (no question asked).
        #[arg(long)]
        init: bool,
    },
    /// Sign in to adventofcode.com: with the session your browser already has, or else in a
    /// login window aocsql opens.
    Login {
        /// Go straight to the login window (macOS, Linux).
        #[arg(long, conflicts_with = "paste")]
        window: bool,
        /// Paste the `session` cookie instead of reading it from a browser.
        #[arg(long)]
        paste: bool,
    },
    /// Delete the stored adventofcode.com session.
    Logout,
    /// Shell completions.
    Completions { shell: clap_complete::Shell },
}

#[derive(Subcommand)]
enum HooksAction {
    /// Install a pre-commit hook that tests only the days touched by the commit.
    Install {
        #[arg(long)]
        force: bool,
    },
}

/// What a test/matrix invocation covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    Year(u16),
    Day(DayId),
}

pub fn scope(spec: &DaySpec) -> Result<Scope> {
    match spec.spec.as_slice() {
        [] => Ok(Scope::All),
        [one] if one.contains(['/', '-', ':']) => Ok(Scope::Day(one.parse()?)),
        [one] => {
            let n: u16 = one.parse().context("expected a year, a day, or YEAR DAY")?;
            if n > 25 { Ok(Scope::Year(n)) } else { bail!("give the year too: `{n}` alone is ambiguous here") }
        }
        [y, d] => Ok(Scope::Day(DayId::new(y.parse()?, d.parse()?)?)),
        _ => bail!("too many arguments"),
    }
}

pub fn resolve_day(ws: &Workspace, spec: &DaySpec) -> Result<DayId> {
    let cwd = std::env::current_dir()?;
    match spec.spec.as_slice() {
        [y, d] => DayId::new(y.parse()?, d.parse()?),
        [one] if one.contains(['/', '-', ':']) => one.parse(),
        [one] => {
            let n: u16 = one.parse().context("expected a day number")?;
            if n > 25 {
                bail!("missing day after year {n}");
            }
            let year = ws
                .day_from_path(&cwd)
                .map(|d| d.year)
                .or_else(|| DayId::advent_today().map(|d| d.year))
                .or_else(|| ws.days().last().map(|d| d.year))
                .context("can't infer the year; pass YEAR DAY")?;
            DayId::new(year, n as u8)
        }
        [] => ws
            .day_from_path(&cwd)
            .or_else(|| aocsql_core::event::today(ws))
            .context("can't infer the day (not inside solutions/<year>/<dd>, and today has no puzzle); pass YEAR DAY"),
        _ => bail!("too many arguments"),
    }
}

fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{} {e:#}", ui::red("error:"));
            ExitCode::from(2)
        }
    }
}

/// Ask (on a terminal) whether to create a workspace in `dir`.
fn confirm_init(dir: &std::path::Path) -> bool {
    use std::io::{BufRead, IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        return false;
    }
    print!("No aocsql workspace in {}. Create one here? [Y/n] ", dir.display());
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    matches!(line.trim().to_lowercase().as_str(), "" | "y" | "yes")
}

fn run(cli: Cli) -> Result<ExitCode> {
    if let Some(dir) = &cli.dir {
        std::env::set_current_dir(dir).with_context(|| format!("cd {}", dir.display()))?;
    }
    // Commands that don't need a workspace.
    match &cli.command {
        Command::Init { dir } => return cmd_aoc::init(dir.clone()),
        Command::Login { window, paste } => {
            let ws = Workspace::discover(&std::env::current_dir()?).ok();
            return cmd_aoc::login(ws.as_ref(), *window, *paste);
        }
        Command::Logout => return cmd_aoc::logout(),
        Command::Completions { shell } => {
            clap_complete::generate(*shell, &mut Cli::command(), "aocsql", &mut std::io::stdout());
            return Ok(ExitCode::SUCCESS);
        }
        _ => {}
    }
    let cwd = std::env::current_dir()?;
    let ws = match Workspace::discover(&cwd) {
        Ok(ws) => ws,
        // `aocsql ui` anywhere: offer to make this folder a workspace instead of failing.
        Err(_)
            if matches!(cli.command, Command::Ui { init: true, .. })
                || (matches!(cli.command, Command::Ui { .. }) && confirm_init(&cwd)) =>
        {
            cmd_aoc::init(Some(cwd.clone()))?;
            Workspace::open(&cwd)?
        }
        Err(e) => return Err(e),
    };
    let ctx = Ctx::new(ws, !cli.no_history);

    match cli.command {
        Command::Init { .. } | Command::Completions { .. } | Command::Login { .. } | Command::Logout => unreachable!(),
        Command::New { day, wait, no_fetch } => cmd_aoc::new(&ctx, &day, wait, no_fetch),
        Command::Fetch { day, wait } => cmd_aoc::fetch(&ctx, &day, wait),
        Command::Example { action } => cmd_misc::example(&ctx, action),
        Command::Notes { day, private, print, add, section } => {
            cmd_misc::notes(&ctx, &day, private, print, add.as_deref(), section.as_deref())
        }
        Command::Run { day, part, engine, input, show, grid, explain, threads } => {
            cmd_solve::run(&ctx, &day, part, engine, &input, cmd_solve::RunFlags { show, grid, explain, threads })
        }
        Command::Test { day, engine, changed, staged, paranoid, bisect, examples_only, quiet } => cmd_solve::test(
            &ctx,
            &day,
            &engine,
            cmd_solve::TestFlags { changed, staged, paranoid, bisect, examples_only, quiet },
        ),
        Command::Watch { day, part, engine } => cmd_solve::watch(&ctx, &day, part, engine),
        Command::Inspect { day, part, engine, input, sample, steps, max_iter, grid, animate, fps } => {
            cmd_solve::inspect(
                &ctx,
                &day,
                part,
                engine,
                &input,
                cmd_solve::InspectFlags { sample, steps, max_iter, grid, animate, fps },
            )
        }
        Command::Query { args, engine, input, grid, limit } => {
            cmd_solve::query(&ctx, &args, engine, &input, grid, limit)
        }
        Command::Repl { day, engine, input } => repl::repl(&ctx, &day, engine, &input),
        Command::Shell { day, engine, input } => cmd_misc::shell(&ctx, &day, engine, &input),
        Command::Submit { day, part, answer, engine, force, commit } => {
            cmd_aoc::submit(&ctx, &day, part, answer, engine, force, commit)
        }
        Command::Commit { day, part, engine } => cmd_aoc::commit(&ctx, &day, part, engine),
        Command::Matrix { day, engine } => cmd_solve::matrix(&ctx, &day, &engine),
        Command::Bench { day, part, engine, runs } => cmd_solve::bench(&ctx, &day, part, engine, runs),
        Command::History { sql, limit } => cmd_misc::history(&ctx, sql, limit),
        Command::Techniques { write, all } => cmd_misc::techniques(&ctx, write, all),
        Command::Tag { tags, day, remove } => {
            cmd_misc::tag(&ctx, &DaySpec { spec: day.into_iter().collect() }, &tags, remove)
        }
        Command::Progress { write } => cmd_misc::progress(&ctx, write),
        Command::Ledger => cmd_misc::ledger(&ctx),
        Command::Hooks { action: HooksAction::Install { force } } => cmd_misc::hooks_install(&ctx, force),
        Command::Export { day, part, engine, html, with_input, out } => {
            cmd_misc::export(&ctx, &day, part, engine, html, with_input, out)
        }
        Command::Doctor { json, skip_postgres } => cmd_misc::doctor(&ctx, json, skip_postgres),
        Command::Lint { paths } => cmd_misc::sqruff(&ctx, "lint", paths),
        Command::Fmt { paths } => cmd_misc::sqruff(&ctx, "fix", paths),
        Command::Mcp => mcp::serve(&ctx),
        Command::Ui { port, no_open, .. } => ui_server::serve(&ctx, port, !no_open),
    }
}
