//! Native git workflow.
//!
//! * **Provenance ledger** — on an accepted answer, the solution is committed with
//!   machine-readable trailers (engine + exact version, timing, hashes). `git log`
//!   becomes a verifiable record of how and on what each star was earned, and
//!   `aocsql ledger` reads it back. Answers are stored only as hashes: they are
//!   derived from private inputs.
//! * **Change-aware hooks** — only the days touched by a commit are tested.
//! * **Bisect-friendly** — `aocsql test --bisect` exits 0/1/125 for `git bisect run`.

use crate::meta::sha256_hex;
use crate::workspace::{DayId, Workspace};
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git").args(args).current_dir(root).output().context("running git")?;
    if !out.status.success() {
        bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn is_repo(root: &Path) -> bool {
    git(root, &["rev-parse", "--is-inside-work-tree"]).is_ok_and(|s| s.trim() == "true")
}

pub fn rev(root: &Path) -> Option<String> {
    git(root, &["rev-parse", "--short", "HEAD"]).ok().map(|s| s.trim().to_string())
}

/// Days affected by changes: staged (`--cached`) or in the working tree vs HEAD.
/// A change under `lib/` affects every day.
pub fn changed_days(ws: &Workspace, staged: bool) -> Result<Vec<DayId>> {
    let toplevel = git(&ws.root, &["rev-parse", "--show-toplevel"])?.trim().to_string();
    let mut args = vec!["diff", "--name-only", "--diff-filter=ACMR"];
    if staged {
        args.push("--cached");
    } else {
        args.push("HEAD");
    }
    let names = git(&ws.root, &args)?;
    let mut untracked = String::new();
    if !staged {
        untracked = git(&ws.root, &["ls-files", "--others", "--exclude-standard"])?;
    }
    let lib = ws.lib_dir().canonicalize().unwrap_or(ws.lib_dir());
    let mut days = BTreeSet::new();
    for name in names.lines().chain(untracked.lines()) {
        let path = Path::new(&toplevel).join(name);
        if path.starts_with(&lib) || path.canonicalize().is_ok_and(|p| p.starts_with(&lib)) {
            return Ok(ws.days());
        }
        if let Some(d) = ws.day_from_path(&path) {
            days.insert(d);
        }
    }
    Ok(days.into_iter().collect())
}

#[derive(Debug, Clone, Default)]
pub struct Provenance {
    pub day: Option<DayId>,
    pub part: u8,
    pub title: Option<String>,
    pub engine: String,
    pub engine_version: String,
    pub solve_ms: f64,
    pub answer: String,
    pub sql_sha: String,
}

impl Provenance {
    pub fn message(&self) -> String {
        let day = self.day.map(|d| d.to_string()).unwrap_or_default();
        let title = self.title.as_deref().filter(|t| !t.is_empty()).map(|t| format!(" — {t}")).unwrap_or_default();
        format!(
            "solve({day}): part {part}{title}\n\n\
             Matches the answer accepted by adventofcode.com. Solved in SQL on {ver} in {ms:.2} ms.\n\n\
             Aocsql-Day: {day}\n\
             Aocsql-Part: {part}\n\
             Aocsql-Engine: {engine}\n\
             Aocsql-Engine-Version: {ver}\n\
             Aocsql-Solve-Ms: {ms:.3}\n\
             Aocsql-Answer-Sha256: {ans}\n\
             Aocsql-Sql-Sha256: {sql}\n\
             Aocsql-Tool: aocsql {tool}\n",
            part = self.part,
            engine = self.engine,
            ver = self.engine_version,
            ms = self.solve_ms,
            ans = &sha256_hex(self.answer.trim().as_bytes())[..16],
            sql = self.sql_sha,
            tool = env!("CARGO_PKG_VERSION"),
        )
    }
}

/// Commit the day's solution directory (only that path) with provenance trailers.
/// Returns the new commit id, or None when there was nothing to commit.
pub fn commit_solution(ws: &Workspace, p: &Provenance) -> Result<Option<String>> {
    let day = p.day.context("provenance without a day")?;
    let dir = ws.day_dir(day);
    let rel = dir.strip_prefix(&ws.root).unwrap_or(&dir).to_string_lossy().into_owned();
    git(&ws.root, &["add", "--", &rel])?;
    let staged = git(&ws.root, &["diff", "--cached", "--name-only", "--", &rel])?;
    let msg = p.message();
    if staged.trim().is_empty() {
        // Solution already committed: record the star as an empty commit so the ledger is complete.
        git(&ws.root, &["commit", "--allow-empty", "--only", "-m", &msg])?;
    } else {
        git(&ws.root, &["commit", "-m", &msg, "--", &rel])?;
    }
    Ok(rev(&ws.root))
}

#[derive(Debug, Clone)]
pub struct LedgerEntry {
    pub commit: String,
    pub date: String,
    pub day: String,
    pub part: String,
    pub engine: String,
    pub solve_ms: String,
}

/// Read provenance trailers back from history.
pub fn ledger(ws: &Workspace) -> Result<Vec<LedgerEntry>> {
    let log = git(&ws.root, &["log", "--grep=^Aocsql-Day:", "--format=%h%x1f%as%x1f%B%x1e"])?;
    let mut out = Vec::new();
    for rec in log.split('\x1e') {
        let mut f = rec.trim().splitn(3, '\x1f');
        let (Some(commit), Some(date), Some(body)) = (f.next(), f.next(), f.next()) else { continue };
        let trailer = |k: &str| {
            body.lines()
                .find_map(|l| l.strip_prefix(&format!("{k}: ")).map(str::trim).map(str::to_string))
                .unwrap_or_default()
        };
        out.push(LedgerEntry {
            commit: commit.to_string(),
            date: date.to_string(),
            day: trailer("Aocsql-Day"),
            part: trailer("Aocsql-Part"),
            engine: trailer("Aocsql-Engine-Version"),
            solve_ms: trailer("Aocsql-Solve-Ms"),
        });
    }
    Ok(out)
}

pub const PRE_COMMIT_HOOK: &str = "#!/bin/sh\n\
# Installed by `aocsql hooks install`: tests only the days touched by this commit.\n\
command -v aocsql >/dev/null 2>&1 || { echo 'aocsql not on PATH; skipping pre-commit checks' >&2; exit 0; }\n\
exec aocsql test --changed --staged --quiet\n";

/// Install the pre-commit hook (refuses to clobber a foreign hook unless `force`).
/// Whether aocsql's pre-commit hook is installed.
pub fn hook_installed(ws: &Workspace) -> bool {
    git(&ws.root, &["rev-parse", "--git-path", "hooks"])
        .ok()
        .and_then(|h| std::fs::read_to_string(ws.root.join(h.trim()).join("pre-commit")).ok())
        .is_some_and(|t| t.contains("aocsql"))
}

pub fn install_hook(ws: &Workspace, force: bool) -> Result<std::path::PathBuf> {
    let hooks = git(&ws.root, &["rev-parse", "--git-path", "hooks"])?;
    let dir = ws.root.join(hooks.trim());
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("pre-commit");
    if path.exists() && !force {
        let existing = std::fs::read_to_string(&path).unwrap_or_default();
        if !existing.contains("aocsql") {
            bail!("{} exists and isn't ours; re-run with --force to replace it", path.display());
        }
    }
    std::fs::write(&path, PRE_COMMIT_HOOK)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provenance_message_has_trailers_and_no_answer() {
        let p = Provenance {
            day: DayId::new(2025, 1).ok(),
            part: 2,
            title: Some("Secret Entrance".into()),
            engine: "duckdb".into(),
            engine_version: "v2.0.1".into(),
            solve_ms: 3.14259,
            answer: "123456".into(),
            sql_sha: "abc".into(),
        };
        let m = p.message();
        assert!(m.starts_with("solve(2025/01): part 2 — Secret Entrance\n"));
        assert!(m.contains("Aocsql-Engine-Version: v2.0.1"));
        assert!(m.contains("Aocsql-Solve-Ms: 3.143"));
        assert!(!m.contains("123456"), "answers must only appear hashed");
    }
}
