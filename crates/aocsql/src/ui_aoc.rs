//! `aocsql ui`: adventofcode.com account, calendar, puzzle text, fetch, submit, and git.
//!
//! Every workflow is a call into `aocsql_core::{aoc, flow, git}`, the same code the CLI
//! runs. Network calls (`NET_ENDPOINTS`) run on their own thread so the UI stays
//! responsive while the client keeps AoC's ≥5 s gap; a process-wide lock serializes them.
//! The session cookie is never sent back to the page.

use crate::ctx::Ctx;
use anyhow::{Context, Result, bail};
use aocsql_core::aoc::{self, Client, Submission};
use aocsql_core::meta::{DataMeta, DayInfo, Guard, guard, sha256_hex};
use aocsql_core::runner::Solution;
use aocsql_core::{DayId, Workspace, event, flow, git, scaffold};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Endpoints that talk to adventofcode.com (run off the main loop).
pub const NET_ENDPOINTS: &[&str] = &[
    "/api/aoc/connect",
    "/api/aoc/import",
    "/api/aoc/window",
    "/api/aoc/whoami",
    "/api/aoc/start",
    "/api/aoc/refresh",
    "/api/aoc/submit",
];

static NET: Mutex<()> = Mutex::new(());

/// Counts login windows opened and cancelled: a window closes once it is no longer the
/// latest, so a reloaded page can open a new one without leaving the old one behind.
static LOGIN_WINDOW: AtomicU64 = AtomicU64::new(0);

pub fn net(path: &str, ws: &Workspace, a: &Value) -> Result<Value> {
    if path == "/api/aoc/window" {
        return window(ws); // waits for a person: must not hold up the other calls
    }
    let _one_at_a_time = NET.lock().unwrap_or_else(|e| e.into_inner());
    match path {
        "/api/aoc/connect" => connect(ws, a),
        "/api/aoc/import" => import(ws),
        "/api/aoc/whoami" => whoami(ws),
        "/api/aoc/start" => start(ws, a),
        "/api/aoc/refresh" => refresh(ws, a),
        "/api/aoc/submit" => submit(ws, a),
        _ => bail!("unknown endpoint {path}"),
    }
}

pub fn local(ctx: &Ctx, path: &str, a: &Value) -> Option<Result<Value>> {
    Some(match path {
        "/api/aoc/status" => Ok(status(&ctx.ws)),
        "/api/aoc/window/cancel" => {
            LOGIN_WINDOW.fetch_add(1, Ordering::SeqCst);
            Ok(json!({"ok": true}))
        }
        "/api/aoc/logout" => logout(&ctx.ws),
        "/api/calendar" => calendar(&ctx.ws, a),
        "/api/puzzle" => puzzle(&ctx.ws, a),
        "/api/git/commit" => commit(ctx, a),
        "/api/git/hooks" => git::install_hook(&ctx.ws, false).map(|_| json!({"ok": true})),
        "/api/settings" => settings(&ctx.ws, a),
        _ => return None,
    })
}

fn day_of(a: &Value) -> Result<DayId> {
    DayId::new(a["year"].as_u64().context("year")? as u16, a["day"].as_u64().context("day")? as u8)
}

// ---------------------------------------------------------------- account

/// The signed-in name is cached per session (by hash) so opening the UI costs no request.
fn user_cache(ws: &Workspace) -> std::path::PathBuf {
    ws.state_dir().join("aoc-user.json")
}

fn cached_user(ws: &Workspace) -> Option<String> {
    let token = aoc::session_token()?;
    let v: Value = serde_json::from_str(&std::fs::read_to_string(user_cache(ws)).ok()?).ok()?;
    (v["session_sha"].as_str()? == &sha256_hex(token.as_bytes())[..16])
        .then(|| v["user"].as_str().map(str::to_string))?
}

fn cache_user(ws: &Workspace, token: &str, user: &str) {
    let _ = std::fs::create_dir_all(ws.state_dir());
    let v = json!({"session_sha": &sha256_hex(token.as_bytes())[..16], "user": user});
    let _ = std::fs::write(user_cache(ws), v.to_string());
}

/// `~/…` for paths under the home directory (shorter, and doesn't print the user name).
fn tilde(p: &std::path::Path) -> String {
    match std::env::home_dir().and_then(|h| p.strip_prefix(h).ok().map(|r| r.to_path_buf())) {
        Some(rest) => format!("~/{}", rest.display()),
        None => p.display().to_string(),
    }
}

fn status(ws: &Workspace) -> Value {
    let cfg = Workspace::open(&ws.root).map(|w| w.config).unwrap_or_else(|_| ws.config.clone());
    let repo = git::is_repo(&ws.root);
    json!({
        "ok": true,
        "session": aoc::session_source(),          // "env" | "file" | null — never the value
        "session_file": aoc::session_file().map(|p| tilde(&p)),
        "user": cached_user(ws),
        "login_window": aoc::login_window_browser(), // the browser it would open | null
        "event_year": DayId::current_event_year(),
        "years": flow::years(),
        "git": {"repo": repo, "hook": repo && git::hook_installed(ws), "auto_commit": cfg.git.auto_commit},
        "user_agent_repo": cfg.aoc.repo,
    })
}

fn connect(ws: &Workspace, a: &Value) -> Result<Value> {
    let token = aoc::normalize_session(a["session"].as_str().context("session")?)?;
    let client = Client::with_session(ws, token.clone());
    let user = client
        .whoami(DayId::current_event_year())?
        .context("adventofcode.com did not accept this session (expired, or not the `session` cookie)")?;
    let path = aoc::save_session(&token)?;
    cache_user(ws, &token, &user);
    Ok(json!({"ok": true, "user": user, "saved_to": tilde(&path),
              "env_override": aoc::session_source() == Some("env")}))
}

/// Sign in with the session a local browser already has. The token itself never leaves the
/// server: the page learns the user, the browser and the profile.
fn import(ws: &Workspace) -> Result<Value> {
    Ok(match aoc::sign_in_from_browser(Some(ws))? {
        aoc::BrowserSignIn::SignedIn { user, browser, profile, saved_to, token } => {
            cache_user(ws, &token, &user);
            json!({"ok": true, "found": true, "user": user, "browser": browser, "profile": profile,
                   "saved_to": tilde(&saved_to), "env_override": aoc::session_source() == Some("env")})
        }
        aoc::BrowserSignIn::NotFound { searched, blocked, rejected, problems } => {
            json!({"ok": true, "found": false, "searched": searched, "blocked": blocked, "rejected": rejected,
                   "problems": problems})
        }
    })
}

/// Open a login window and answer once the user has logged in there (or given up).
fn window(ws: &Workspace) -> Result<Value> {
    let mine = LOGIN_WINDOW.fetch_add(1, Ordering::SeqCst) + 1;
    let cancelled = || LOGIN_WINDOW.load(Ordering::SeqCst) != mine;
    Ok(match aoc::sign_in_with_window(Some(ws), &cancelled)? {
        aoc::WindowSignIn::SignedIn { user, browser, saved_to, token } => {
            cache_user(ws, &token, &user);
            json!({"ok": true, "signed_in": true, "user": user, "browser": browser, "saved_to": tilde(&saved_to),
                   "env_override": aoc::session_source() == Some("env")})
        }
        aoc::WindowSignIn::Closed => json!({"ok": true, "signed_in": false, "reason": "closed"}),
        aoc::WindowSignIn::Cancelled => json!({"ok": true, "signed_in": false, "reason": "cancelled"}),
        aoc::WindowSignIn::TimedOut => json!({"ok": true, "signed_in": false, "reason": "timeout"}),
    })
}

fn whoami(ws: &Workspace) -> Result<Value> {
    if let Some(u) = cached_user(ws) {
        return Ok(json!({"ok": true, "user": u}));
    }
    let token = aoc::session_token().context("not connected")?;
    let user = Client::new(ws)?.whoami(DayId::current_event_year())?;
    if let Some(u) = &user {
        cache_user(ws, &token, u);
    }
    Ok(json!({"ok": true, "user": user, "rejected": user.is_none()}))
}

fn logout(ws: &Workspace) -> Result<Value> {
    let removed = aoc::clear_session()?;
    let _ = std::fs::remove_file(user_cache(ws));
    Ok(json!({"ok": true, "removed": removed, "env_still_set": aoc::session_source() == Some("env")}))
}

// ---------------------------------------------------------------- calendar & days

fn calendar(ws: &Workspace, a: &Value) -> Result<Value> {
    let year = a["year"].as_u64().map(|y| y as u16).unwrap_or_else(DayId::current_event_year);
    let checking = event::check_due(ws, year) && check_event_in_background(ws, year);
    Ok(json!({"ok": true, "year": year, "now": jiff::Timestamp::now().as_millisecond(),
              "days": flow::calendar(ws, year), "checking": checking}))
}

/// A look at the event's calendar page is under way (at most one at a time).
static EVENT_CHECK: AtomicBool = AtomicBool::new(false);

/// Learn the event's length off the main loop, like every other adventofcode.com call; the page
/// asks for the calendar again while `checking` is true. True while a check is running.
fn check_event_in_background(ws: &Workspace, year: u16) -> bool {
    if !EVENT_CHECK.swap(true, Ordering::SeqCst) {
        let ws = ws.clone();
        std::thread::spawn(move || {
            {
                let _one_at_a_time = NET.lock().unwrap_or_else(|e| e.into_inner());
                event::check(&ws, year);
            }
            EVENT_CHECK.store(false, Ordering::SeqCst);
        });
    }
    true
}

fn start(ws: &Workspace, a: &Value) -> Result<Value> {
    let day = day_of(a)?;
    let created = scaffold::new_day(ws, day, None)?;
    if aoc::session_token().is_none() {
        return Ok(
            json!({"ok": true, "created": created.len(), "fetched": false, "reason": "not connected to adventofcode.com"}),
        );
    }
    if !day.is_unlocked() {
        return Ok(json!({"ok": true, "created": created.len(), "fetched": false, "reason": "still locked"}));
    }
    let report = flow::fetch_day(ws, &Client::new(ws)?, day)?;
    Ok(json!({"ok": true, "created": created.len() + report.created.len(), "fetched": true,
              "input_lines": report.input_lines, "notes": report.notes}))
}

fn refresh(ws: &Workspace, a: &Value) -> Result<Value> {
    let day = day_of(a)?;
    let notes = flow::refresh_puzzle(ws, &Client::new(ws)?, day)?;
    Ok(json!({"ok": true, "notes": notes}))
}

fn puzzle(ws: &Workspace, a: &Value) -> Result<Value> {
    let day = day_of(a)?;
    Ok(json!({"ok": true, "html": flow::puzzle_view(ws, day), "url": day.url()}))
}

// ---------------------------------------------------------------- submit & git

/// Guarded submit. The page has already saved the files and checked the examples; the
/// guard (known answer, already rejected, out of too-high/too-low bounds) runs here.
fn submit(ws: &Workspace, a: &Value) -> Result<Value> {
    let day = day_of(a)?;
    let part = match a["part"].as_u64() {
        Some(p @ (1 | 2)) => p as u8,
        _ => bail!("part must be 1 or 2"),
    };
    let answer = a["answer"].as_str().context("answer")?.trim().to_string();
    if answer.is_empty() {
        bail!("empty answer");
    }
    let meta = DataMeta::load(&ws.meta_path(day))?;
    if !a["force"].as_bool().unwrap_or(false) {
        match guard(&meta, part, &answer) {
            Guard::Submit => {}
            Guard::Known { correct } => {
                return Ok(json!({"ok": true, "status": "known", "matches": correct.trim() == answer}));
            }
            Guard::AlreadyRejected { hint } => {
                return Ok(json!({"ok": true, "status": "blocked",
                    "reason": format!("{answer} was already rejected{}", hint.map(|h| format!(" ({h})")).unwrap_or_default())}));
            }
            Guard::OutOfBounds { reason } => return Ok(json!({"ok": true, "status": "blocked", "reason": reason})),
        }
    }
    let client = Client::new(ws)?;
    let outcome = client.submit(day, part, &answer)?;
    flow::record_submission(ws, day, part, &answer, &outcome)?;
    Ok(match outcome {
        Submission::Correct => {
            // Part 2 becomes visible after part 1: pick up its text and examples.
            let refreshed = if part == 1 {
                flow::refresh_puzzle(ws, &client, day).map_err(|e| format!("{e:#}"))
            } else {
                Ok(vec![])
            };
            let auto = Workspace::open(&ws.root).map(|w| w.config.git.auto_commit).unwrap_or(false);
            let committed = if (auto || a["commit"].as_bool().unwrap_or(false)) && git::is_repo(&ws.root) {
                let prov = git::Provenance {
                    day: Some(day),
                    part,
                    title: DayInfo::load(&ws.day_dir(day).join("day.toml")).ok().and_then(|i| i.title),
                    engine: a["engine"].as_str().unwrap_or("duckdb").to_string(),
                    engine_version: a["engine_version"].as_str().unwrap_or("").to_string(),
                    solve_ms: a["solve_ms"].as_f64().unwrap_or(0.0),
                    answer: answer.clone(),
                    sql_sha: Solution::load(ws, day, part, a["engine"].as_str().unwrap_or("duckdb"))
                        .map(|s| s.fingerprint())
                        .unwrap_or_default(),
                };
                Some(git::commit_solution(ws, &prov).map_err(|e| format!("{e:#}")))
            } else {
                None
            };
            json!({"ok": true, "status": "correct",
                   "refresh_error": refreshed.err(),
                   "committed": committed.as_ref().and_then(|c| c.as_ref().ok().cloned().flatten()),
                   "commit_error": committed.and_then(|c| c.err())})
        }
        Submission::Incorrect { hint, wait } => json!({"ok": true, "status": "incorrect", "hint": hint, "wait": wait}),
        Submission::TooSoon { wait } => json!({"ok": true, "status": "too_soon", "wait": wait}),
        Submission::AlreadySolved => {
            let _ = flow::refresh_puzzle(ws, &client, day);
            json!({"ok": true, "status": "already_solved"})
        }
        Submission::Unknown(text) => json!({"ok": true, "status": "unknown", "text": text}),
    })
}

fn commit(ctx: &Ctx, a: &Value) -> Result<Value> {
    let day = day_of(a)?;
    let part = a["part"].as_u64().context("part")? as u8;
    let en = a["engine"].as_str().map(str::to_string).unwrap_or_else(|| ctx.default_engine());
    if !git::is_repo(&ctx.ws.root) {
        bail!("{} is not a git repository", ctx.ws.root.display());
    }
    let engine = ctx.engine(&en)?;
    let (outcome, prov) = flow::verify_and_commit(&ctx.ws, engine.as_ref(), ctx.engine_version(&en), day, part)?;
    Ok(match outcome {
        flow::CommitOutcome::Committed(rev) => {
            json!({"ok": true, "status": "committed", "rev": rev, "solve_ms": prov.solve_ms})
        }
        flow::CommitOutcome::NothingToCommit => json!({"ok": true, "status": "nothing"}),
        flow::CommitOutcome::Mismatch { got, known } => {
            json!({"ok": false, "error": format!("part {part} now gives {got}, but the accepted answer is {known}: not committing")})
        }
    })
}

fn settings(ws: &Workspace, a: &Value) -> Result<Value> {
    if let Some(on) = a["auto_commit"].as_bool() {
        ws.set_auto_commit(on)?;
    }
    Ok(status(ws))
}
