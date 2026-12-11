//! Creating workspaces and days.

use crate::aoc::PuzzlePage;
use crate::meta::{DataMeta, DayInfo, Example};
use crate::workspace::{CONFIG_FILE, DayId, Workspace};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

/// Starter files of a new workspace: (relative path, contents).
pub const WORKSPACE_FILES: &[(&str, &str)] = &[
    (CONFIG_FILE, include_str!("../assets/workspace/aoc.toml")),
    (".gitignore", include_str!("../assets/workspace/gitignore")),
    (".env.example", include_str!("../assets/workspace/env.example")),
    (".sqruff", include_str!("../assets/workspace/sqruff")),
    ("lib/duckdb/00_core.sql", include_str!("../assets/lib/duckdb/00_core.sql")),
    ("lib/postgres/00_core.sql", include_str!("../assets/lib/postgres/00_core.sql")),
    ("lib/sqlite/00_core.sql", include_str!("../assets/lib/sqlite/00_core.sql")),
    ("templates/part.sql", include_str!("../assets/templates/part.sql")),
    ("templates/day.toml", include_str!("../assets/templates/day.toml")),
    ("templates/notes.md", include_str!("../assets/templates/notes.md")),
];

const PART_TEMPLATE: &str = include_str!("../assets/templates/part.sql");
const DAY_TEMPLATE: &str = include_str!("../assets/templates/day.toml");

/// Write the starter files into `dir`, skipping files that already exist.
pub fn init_workspace(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut created = Vec::new();
    for (rel, body) in WORKSPACE_FILES {
        let path = dir.join(rel);
        if path.exists() {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, body)?;
        created.push(path);
    }
    for sub in ["solutions", "inputs"] {
        std::fs::create_dir_all(dir.join(sub))?;
    }
    Ok(created)
}

fn render(template: &str, day: DayId, part: u8, title: &str) -> String {
    template
        .replace("{{year}}", &day.year.to_string())
        .replace("{{day}}", &day.day.to_string())
        .replace("{{day2}}", &format!("{:02}", day.day))
        .replace("{{part}}", &part.to_string())
        .replace("{{title}}", title)
        .replace("{{url}}", &day.url())
}

fn template(ws: &Workspace, name: &str, fallback: &'static str) -> String {
    std::fs::read_to_string(ws.templates_dir().join(name)).unwrap_or_else(|_| fallback.to_string())
}

/// True while a part file is still the starter `aocsql new` wrote: there is nothing to
/// test yet, so a wrong answer from it is "not started", not "failed".
pub fn is_starter(ws: &Workspace, day: DayId, part: u8, engine: &str) -> bool {
    let Some(text) = ws.part_file(day, part, engine).and_then(|p| std::fs::read_to_string(p).ok()) else {
        return false;
    };
    let title = DayInfo::load(&ws.day_dir(day).join("day.toml")).ok().and_then(|i| i.title).unwrap_or_default();
    let norm = |s: &str| s.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string();
    let have = norm(&text);
    [template(ws, "part.sql", PART_TEMPLATE), PART_TEMPLATE.to_string()]
        .iter()
        .flat_map(|t| [render(t, day, part, &title), render(t, day, part, "")])
        .any(|t| norm(&t) == have)
}

/// Set the engines a day's tests run on (`engines = [...]` in day.toml), keeping the rest.
pub fn set_engines(ws: &Workspace, day: DayId, engines: &[String]) -> Result<()> {
    if let Some(bad) =
        engines.iter().find(|e| e.is_empty() || !e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    {
        bail!("not an engine name: {bad:?}");
    }
    set_list(ws, day, "engines", engines)
}

/// Set a day's `tags = [...]` in day.toml (see [`crate::techniques`]), keeping the rest.
pub fn set_tags(ws: &Workspace, day: DayId, tags: &[String]) -> Result<()> {
    if let Some(bad) = tags.iter().find(|t| !crate::techniques::valid_tag(t)) {
        bail!("not a tag: {bad:?} (lowercase letters, digits and dashes, like `dynamic-programming`)");
    }
    set_list(ws, day, "tags", tags)
}

/// Replace a one-line `key = [...]` in day.toml, or add it; the file must still parse.
fn set_list(ws: &Workspace, day: DayId, key: &str, values: &[String]) -> Result<()> {
    let path = ws.day_dir(day).join("day.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let line = format!("{key} = {}", toml::Value::Array(values.iter().cloned().map(toml::Value::String).collect()));
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let is_key = |l: &str| l.split_once('=').is_some_and(|(k, _)| k.trim() == key);
    match lines.iter().position(|l| is_key(l)) {
        Some(i) if lines[i].contains(']') => lines[i] = line,
        Some(_) => bail!("{} spreads `{key}` over several lines; edit it by hand", path.display()),
        None => lines.push(line),
    }
    let new = lines.join("\n") + "\n";
    toml::from_str::<DayInfo>(&new).map_err(|e| anyhow::anyhow!("day.toml would no longer parse: {e}"))?;
    std::fs::create_dir_all(ws.day_dir(day))?;
    std::fs::write(&path, new)?;
    Ok(())
}

/// Create `solutions/<y>/<dd>` and `inputs/<y>/<dd>`; never overwrites.
pub fn new_day(ws: &Workspace, day: DayId, title: Option<&str>) -> Result<Vec<PathBuf>> {
    let dir = ws.day_dir(day);
    let data = ws.day_data_dir(day);
    std::fs::create_dir_all(&dir)?;
    std::fs::create_dir_all(data.join("examples"))?;
    let title = title.unwrap_or("");
    let mut created = Vec::new();

    let mut write = |path: PathBuf, body: String| -> Result<()> {
        if !path.exists() {
            std::fs::write(&path, body)?;
            created.push(path);
        }
        Ok(())
    };
    write(dir.join("day.toml"), render(&template(ws, "day.toml", DAY_TEMPLATE), day, 0, title))?;
    for part in [1, 2] {
        write(dir.join(format!("part{part}.sql")), render(&template(ws, "part.sql", PART_TEMPLATE), day, part, title))?;
    }
    if !ws.meta_path(day).exists() {
        DataMeta::default().save(&ws.meta_path(day))?;
        created.push(ws.meta_path(day));
    }
    Ok(created)
}

/// Fold what the puzzle page tells us into day.toml / meta.toml. Returns notes for the user.
pub fn apply_puzzle(ws: &Workspace, day: DayId, page: &PuzzlePage) -> Result<Vec<String>> {
    let mut notes = Vec::new();

    // Title -> day.toml (public)
    if let Some(title) = &page.title {
        let path = ws.day_dir(day).join("day.toml");
        let info = DayInfo::load(&path)?;
        if info.title.as_deref().unwrap_or("").is_empty() {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let line = format!("title = {}", toml::Value::String(title.clone()));
            let new = if text.contains("title = \"\"") {
                text.replacen("title = \"\"", &line, 1)
            } else {
                format!("{line}\n{text}")
            };
            std::fs::write(&path, new)?;
            notes.push(format!("title: {title}"));
        }
        for part in [1u8, 2] {
            let p = ws.day_dir(day).join(format!("part{part}.sql"));
            if let Ok(text) = std::fs::read_to_string(&p)
                && text.contains(&format!("Day {}: \n", day.day))
            {
                std::fs::write(
                    &p,
                    text.replacen(&format!("Day {}: \n", day.day), &format!("Day {}: {title}\n", day.day), 1),
                )?;
            }
        }
    }

    // Examples and answers -> meta.toml (private)
    let meta_path = ws.meta_path(day);
    let mut meta = DataMeta::load(&meta_path)?;
    let data = ws.day_data_dir(day);
    std::fs::create_dir_all(data.join("examples"))?;

    if meta.examples.is_empty()
        && let Some(block) = page.code_blocks.first().and_then(|b| b.first())
    {
        let file = PathBuf::from("examples/1.txt");
        std::fs::write(data.join(&file), block)?;
        let guess = page.answer_guesses.first().cloned().flatten();
        notes.push(format!(
            "example 1: first code block of part 1{}",
            guess.as_ref().map(|g| format!(", expected part 1 = {g} (guessed; verify)")).unwrap_or_default()
        ));
        meta.examples.push(Example { file, part1: guess, part2: None, source: Some("auto".into()) });
    }

    if let Some(guess) = page.answer_guesses.get(1).cloned().flatten() {
        let p2_block = page.code_blocks.get(1).and_then(|b| b.first());
        let ex1_text = meta.examples.first().and_then(|e| std::fs::read_to_string(data.join(&e.file)).ok());
        let reuses_example = p2_block.is_none() || p2_block.map(String::as_str) == ex1_text.as_deref();
        if reuses_example {
            if let Some(ex) = meta.examples.first_mut()
                && ex.part2.is_none()
            {
                ex.part2 = Some(guess.clone());
                notes.push(format!("example 1: expected part 2 = {guess} (guessed; verify)"));
            }
        } else if let Some(block) = p2_block
            && !meta.examples.iter().any(|e| e.part2.is_some())
        {
            let file = PathBuf::from(format!("examples/{}.txt", meta.examples.len() + 1));
            std::fs::write(data.join(&file), block)?;
            notes.push(format!("{}: part 2 example, expected = {guess} (guessed; verify)", file.display()));
            meta.examples.push(Example { file, part1: None, part2: Some(guess), source: Some("auto".into()) });
        }
    }

    for (i, ans) in page.solved_answers.iter().enumerate() {
        let part = i as u8 + 1;
        if meta.answers.get(part).is_none() {
            meta.answers.set(part, ans.clone());
            notes.push(format!("part {part} answer from AoC: {ans}"));
        }
    }
    meta.save(&meta_path)?;
    Ok(notes)
}

/// Save the downloaded input (never overwrites an existing one).
pub fn save_input(ws: &Workspace, day: DayId, text: &str) -> Result<PathBuf> {
    let path = ws.input_path(day);
    if path.exists() {
        bail!("{} already exists", path.display());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, text)?;
    Ok(path)
}
