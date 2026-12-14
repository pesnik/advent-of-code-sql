//! Notes: what you learned solving a day, as Markdown files next to the solution.
//!
//! * `solutions/<y>/<dd>/notes.md`: **public**, committed with the SQL (provenance commits
//!   take the whole day directory), so each solution carries its explanation.
//! * `inputs/<y>/<dd>/notes.md`: **private**, beside the input, for anything that quotes the
//!   puzzle (Advent of Code asks that puzzle text and inputs not be shared).
//!
//! A new public note starts from `templates/notes.md` (Idea · SQL techniques · Pitfalls ·
//! Performance); until you change it, it counts as empty.

use crate::meta::DayInfo;
use crate::workspace::{DayId, Workspace};
use anyhow::Result;
use std::path::PathBuf;

pub const TEMPLATE: &str = include_str!("../assets/templates/notes.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Public,
    Private,
}

impl Which {
    pub fn parse(s: &str) -> Option<Which> {
        match s {
            "public" => Some(Which::Public),
            "private" => Some(Which::Private),
            _ => None,
        }
    }
}

pub fn path(ws: &Workspace, day: DayId, which: Which) -> PathBuf {
    match which {
        Which::Public => ws.day_dir(day).join("notes.md"),
        Which::Private => ws.day_data_dir(day).join("notes.md"),
    }
}

/// The note, if it exists.
pub fn read(ws: &Workspace, day: DayId, which: Which) -> Option<String> {
    std::fs::read_to_string(path(ws, day, which)).ok()
}

/// The text a new note starts with: the workspace's template for public notes (with the
/// day filled in), a heading for private ones.
pub fn starter(ws: &Workspace, day: DayId, which: Which) -> String {
    let title = DayInfo::load(&ws.day_dir(day).join("day.toml")).ok().and_then(|i| i.title).unwrap_or_default();
    match which {
        // LF whatever the template was saved with: the page's editor only ever sends LF.
        Which::Public => std::fs::read_to_string(ws.templates_dir().join("notes.md"))
            .unwrap_or_else(|_| TEMPLATE.to_string())
            .replace("\r\n", "\n")
            .replace("{{year}}", &day.year.to_string())
            .replace("{{day}}", &day.day.to_string())
            .replace("{{title}}", &title)
            .replace(": \n", "\n"),
        Which::Private => format!("# {day} private notes\n\nOnly on this computer, beside your input.\n\n"),
    }
}

/// Still exactly the starter text: nothing written yet. Line endings and trailing spaces don't count.
pub fn is_starter(ws: &Workspace, day: DayId, which: Which, text: &str) -> bool {
    let norm = |s: &str| s.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string();
    norm(text) == norm(&starter(ws, day, which))
}

/// Save a note. Empty text (or the untouched starter) removes the file, so no empty notes
/// get committed.
pub fn write(ws: &Workspace, day: DayId, which: Which, text: &str) -> Result<Option<PathBuf>> {
    let p = path(ws, day, which);
    if text.trim().is_empty() || is_starter(ws, day, which, text) {
        if p.exists() {
            std::fs::remove_file(&p)?;
        }
        return Ok(None);
    }
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let body = if text.ends_with('\n') { text.to_string() } else { format!("{text}\n") };
    std::fs::write(&p, body)?;
    Ok(Some(p))
}

/// Add text under `## heading` (created at the end when missing), or at the end.
pub fn append(ws: &Workspace, day: DayId, which: Which, heading: Option<&str>, text: &str) -> Result<Option<PathBuf>> {
    let current = read(ws, day, which).unwrap_or_else(|| starter(ws, day, which));
    let addition = text.trim_end();
    let updated = match heading.map(str::trim).filter(|h| !h.is_empty()) {
        None => format!("{}\n\n{addition}\n", current.trim_end()),
        Some(h) => {
            let mut lines: Vec<&str> = current.lines().collect();
            let wanted = format!("## {h}");
            match lines.iter().position(|l| l.trim().eq_ignore_ascii_case(&wanted)) {
                Some(i) => {
                    // End of the section: the next heading of level 1 or 2, else the end.
                    let mut end = lines[i + 1..]
                        .iter()
                        .position(|l| l.starts_with("# ") || l.starts_with("## "))
                        .map_or(lines.len(), |k| i + 1 + k);
                    while end > i + 1 && lines[end - 1].trim().is_empty() {
                        end -= 1;
                    }
                    let mut block: Vec<&str> = addition.lines().collect();
                    let is_item = |l: &str| {
                        let l = l.trim_start();
                        l.starts_with("- ") || l.starts_with("* ") || l.starts_with("+ ")
                    };
                    // A blank line after the heading; none between items of the same list.
                    let joins_list =
                        end > i + 1 && is_item(lines[end - 1]) && block.first().is_some_and(|l| is_item(l));
                    if !joins_list {
                        block.insert(0, "");
                    }
                    let tail = lines.split_off(end);
                    lines.extend(block);
                    let mut out = lines.join("\n");
                    out.push_str("\n\n");
                    out.push_str(tail.join("\n").trim_start_matches('\n'));
                    out
                }
                None => format!("{}\n\n{wanted}\n\n{addition}\n", current.trim_end()),
            }
        }
    };
    write(ws, day, which, &updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws() -> (tempfile::TempDir, Workspace, DayId) {
        let dir = tempfile::tempdir().unwrap();
        crate::scaffold::init_workspace(dir.path()).unwrap();
        let ws = Workspace::discover(dir.path()).unwrap();
        let day = DayId::new(2024, 3).unwrap();
        crate::scaffold::new_day(&ws, day, Some("Mull It Over")).unwrap();
        (dir, ws, day)
    }

    #[test]
    fn starter_has_the_day_and_counts_as_empty() {
        let (_d, ws, day) = ws();
        let s = starter(&ws, day, Which::Public);
        assert!(s.starts_with("# 2024 day 3: Mull It Over\n"), "{s}");
        assert!(s.contains("## SQL techniques"));
        assert_eq!(write(&ws, day, Which::Public, &s).unwrap(), None);
        assert!(read(&ws, day, Which::Public).is_none());
    }

    #[test]
    fn a_crlf_template_still_gives_an_lf_starter() {
        let (_d, ws, day) = ws();
        let tpl = ws.templates_dir().join("notes.md");
        let crlf = std::fs::read_to_string(&tpl).unwrap().replace('\n', "\r\n");
        std::fs::write(&tpl, &crlf).unwrap();
        let s = starter(&ws, day, Which::Public);
        assert!(!s.contains('\r'), "the page's editor sends LF, so the starter must be LF too");
        assert_eq!(write(&ws, day, Which::Public, &s).unwrap(), None);
        assert_eq!(write(&ws, day, Which::Public, &s.replace('\n', "\r\n")).unwrap(), None);
        assert!(read(&ws, day, Which::Public).is_none());
    }

    #[test]
    fn write_read_and_clear() {
        let (_d, ws, day) = ws();
        let p = write(&ws, day, Which::Public, "# hi\nregexp_extract_all does the parsing").unwrap().unwrap();
        assert!(p.ends_with("solutions/2024/03/notes.md"));
        assert_eq!(read(&ws, day, Which::Public).unwrap(), "# hi\nregexp_extract_all does the parsing\n");
        write(&ws, day, Which::Private, "quotes the puzzle").unwrap();
        assert!(path(&ws, day, Which::Private).ends_with("inputs/2024/03/notes.md"));
        write(&ws, day, Which::Public, "  \n").unwrap();
        assert!(!p.exists());
    }

    #[test]
    fn append_goes_under_its_heading() {
        let (_d, ws, day) = ws();
        append(&ws, day, Which::Public, Some("SQL techniques"), "- `regexp_extract_all` + `unnest`").unwrap();
        append(&ws, day, Which::Public, Some("sql techniques"), "- `list_sum`").unwrap();
        append(&ws, day, Which::Public, Some("Gotchas"), "- greedy regex").unwrap();
        append(&ws, day, Which::Public, None, "Done in 4 ms.").unwrap();
        let t = read(&ws, day, Which::Public).unwrap();
        let tech = t.find("## SQL techniques").unwrap();
        let first = t.find("- `regexp_extract_all`").unwrap();
        let second = t.find("- `list_sum`").unwrap();
        let pitfalls = t.find("## Pitfalls").unwrap();
        assert!(tech < first && first < second && second < pitfalls, "{t}");
        assert!(
            t.contains("## SQL techniques\n\n- `regexp_extract_all` + `unnest`\n- `list_sum`\n\n## Pitfalls"),
            "{t}"
        );
        assert!(t.contains("## Gotchas\n\n- greedy regex"), "{t}");
        assert!(t.trim_end().ends_with("Done in 4 ms."), "{t}");
    }
}
