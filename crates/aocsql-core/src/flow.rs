//! Workflows shared by every front-end (CLI, web UI, MCP, future studio/TUI): starting a
//! day, fetching its input and puzzle, recording submissions, the calendar, and a safe
//! view of the cached puzzle text. Front-ends only decide how to present the results.

use crate::aoc::{self, Client, Submission};
use crate::engine::Engine;
use crate::meta::{DataMeta, DayInfo, Rejected, sha256_hex};
use crate::runner::{self, InputSel, RunOptions, Solution};
use crate::workspace::{DayId, Workspace};
use crate::{git, scaffold};
use anyhow::{Context, Result};
use regex::Regex;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::LazyLock;

/// What `fetch_day` did.
#[derive(Debug, Default, Serialize)]
pub struct FetchReport {
    /// Files created by scaffolding (absolute paths).
    pub created: Vec<PathBuf>,
    /// Lines in a freshly downloaded input; None when it was already cached.
    pub input_lines: Option<usize>,
    /// What was learned from the puzzle page (title, examples, answers).
    pub notes: Vec<String>,
}

/// Scaffold the day if needed, download the input (never twice) and the puzzle page.
pub fn fetch_day(ws: &Workspace, client: &Client, day: DayId) -> Result<FetchReport> {
    let mut report = FetchReport::default();
    if !ws.day_dir(day).join("day.toml").exists() || !ws.meta_path(day).exists() {
        report.created = scaffold::new_day(ws, day, None)?;
    }
    if !ws.input_path(day).exists() {
        let text = client.input(day)?;
        scaffold::save_input(ws, day, &text)?;
        report.input_lines = Some(text.lines().count());
    }
    report.notes = refresh_puzzle(ws, client, day)?;
    Ok(report)
}

/// Re-download the puzzle page (part 2 appears after part 1 is solved) and apply it.
pub fn refresh_puzzle(ws: &Workspace, client: &Client, day: DayId) -> Result<Vec<String>> {
    let html = client.puzzle(day)?;
    let cache = ws.puzzle_cache(day);
    if let Some(dir) = cache.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&cache, &html)?;
    scaffold::apply_puzzle(ws, day, &aoc::parse_puzzle(&html))
}

/// Fold AoC's verdict into meta.toml: a correct answer becomes the known answer, a wrong
/// one joins the rejected list (with its too-high/too-low hint for the guard).
pub fn record_submission(ws: &Workspace, day: DayId, part: u8, answer: &str, outcome: &Submission) -> Result<()> {
    let path = ws.meta_path(day);
    let mut meta = DataMeta::load(&path)?;
    match outcome {
        Submission::Correct => {
            meta.answers.set(part, answer.to_string());
            if let Ok(input) = std::fs::read(ws.input_path(day)) {
                meta.input_sha256 = Some(sha256_hex(&input));
            }
        }
        Submission::Incorrect { hint, .. } => meta.rejected.push(Rejected {
            part,
            answer: answer.to_string(),
            hint: hint.clone(),
            at: Some(jiff::Timestamp::now().to_string()),
        }),
        _ => return Ok(()),
    }
    meta.save(&path)
}

/// Result of [`verify_and_commit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitOutcome {
    Committed(String),
    NothingToCommit,
    Mismatch { got: String, known: String },
}

/// Re-run `part` on the real input; only when it reproduces the known (accepted) answer,
/// commit the day's solution with provenance trailers.
pub fn verify_and_commit(
    ws: &Workspace,
    engine: &dyn Engine,
    engine_version: String,
    day: DayId,
    part: u8,
) -> Result<(CommitOutcome, git::Provenance)> {
    let meta = DataMeta::load(&ws.meta_path(day))?;
    let known = meta.answers.get(part).with_context(|| format!("part {part} has no known answer yet"))?.to_string();
    let case = runner::case(ws, day, &InputSel::Real)?;
    let sol = Solution::load(ws, day, part, engine.name())?;
    let r = runner::run(ws, engine, &sol, &case.input, &RunOptions::default())?;
    let got = r.answer.clone().unwrap_or_default();
    let prov = git::Provenance {
        day: Some(day),
        part,
        title: DayInfo::load(&ws.day_dir(day).join("day.toml"))?.title,
        engine: engine.name().to_string(),
        engine_version,
        solve_ms: r.timing.solve.as_secs_f64() * 1000.0,
        answer: got.clone(),
        sql_sha: sol.fingerprint(),
    };
    if got != known {
        return Ok((CommitOutcome::Mismatch { got, known }, prov));
    }
    let outcome = match git::commit_solution(ws, &prov)? {
        Some(rev) => CommitOutcome::Committed(rev),
        None => CommitOutcome::NothingToCommit,
    };
    Ok((outcome, prov))
}

/// One cell of the calendar.
#[derive(Debug, Clone, Serialize)]
pub struct DayStatus {
    pub year: u16,
    pub day: u8,
    pub title: Option<String>,
    pub unlocked: bool,
    /// Unlock time, milliseconds since the Unix epoch.
    pub unlock_at: i64,
    /// `solutions/<y>/<dd>` exists.
    pub started: bool,
    pub has_input: bool,
    pub stars: u8,
}

pub fn calendar(ws: &Workspace, year: u16) -> Vec<DayStatus> {
    (1..=crate::event::days(ws, year))
        .filter_map(|d| DayId::new(year, d).ok())
        .map(|day| {
            let started = ws.day_dir(day).is_dir();
            let info = DayInfo::load(&ws.day_dir(day).join("day.toml")).unwrap_or_default();
            let meta = DataMeta::load(&ws.meta_path(day)).unwrap_or_default();
            DayStatus {
                year,
                day: day.day,
                title: info.title.filter(|t| !t.is_empty()),
                unlocked: day.is_unlocked(),
                unlock_at: day.unlock_time().as_millisecond(),
                started,
                has_input: ws.input_path(day).is_file(),
                stars: [1u8, 2].iter().filter(|&&p| meta.answers.get(p).is_some()).count() as u8,
            }
        })
        .collect()
}

/// Years worth showing: every event so far, newest first.
pub fn years() -> Vec<u16> {
    (2015..=DayId::current_event_year()).rev().collect()
}

static PIECES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<article class="day-desc">.*?</article>|<p>Your puzzle answer was.*?</p>|<p class="day-success">.*?</p>"#)
        .unwrap()
});
static SCRIPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<script.*?</script>|<form.*?</form>").unwrap());
static ON_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\son[a-z]+\s*=\s*("[^"]*"|'[^']*')"#).unwrap());
static ROOT_LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(href|src)="/"#).unwrap());

/// The puzzle's own text from the private cache, for reading inside a local UI: the
/// description articles and "your answer was" lines only, scripts and forms removed,
/// site-relative links made absolute. (Rendered in a sandboxed frame as well.)
pub fn puzzle_view(ws: &Workspace, day: DayId) -> Option<String> {
    let html = std::fs::read_to_string(ws.puzzle_cache(day)).ok()?;
    let body: String = PIECES.find_iter(&html).map(|m| m.as_str()).collect::<Vec<_>>().join("\n");
    if body.is_empty() {
        return None;
    }
    let body = SCRIPT.replace_all(&body, "");
    let body = ON_ATTR.replace_all(&body, "");
    Some(ROOT_LINK.replace_all(&body, r#"$1="https://adventofcode.com/"#).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_per_event() {
        assert_eq!(DayId::expected_days(2024), 25);
        assert_eq!(DayId::expected_days(2025), 12);
        assert!(DayId::new(2025, 13).is_ok(), "an event's length is data, not a day-id rule");
        assert!(DayId::new(2025, 26).is_err());
        assert!(DayId::new(2015, 25).is_ok());
    }

    #[test]
    fn puzzle_view_keeps_text_and_drops_active_content() {
        let dir = tempfile::tempdir().unwrap();
        crate::scaffold::init_workspace(dir.path()).unwrap();
        let ws = Workspace::open(dir.path()).unwrap();
        let day = DayId::new(2024, 1).unwrap();
        std::fs::create_dir_all(ws.day_data_dir(day)).unwrap();
        std::fs::write(
            ws.puzzle_cache(day),
            r#"<html><script>evil()</script><main><article class="day-desc"><h2>--- Day 1: X ---</h2>
<p onclick="evil()">See <a href="/2024/day/1/input">input</a>.</p></article>
<p>Your puzzle answer was <code>42</code>.</p><form method="post"><input name="answer"></form></main></html>"#,
        )
        .unwrap();
        let v = puzzle_view(&ws, day).unwrap();
        assert!(v.contains("--- Day 1: X ---") && v.contains("<code>42</code>"));
        assert!(v.contains(r#"href="https://adventofcode.com/2024/day/1/input""#));
        assert!(!v.contains("evil") && !v.contains("<form"));
    }

    #[test]
    fn session_shape() {
        let t = "53616c7465645f5f".repeat(8);
        assert_eq!(aoc::normalize_session(&format!(" session={t}\n")).unwrap(), t);
        assert!(aoc::normalize_session("hello").is_err());
    }
}
