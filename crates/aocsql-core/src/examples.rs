//! Examples: small inputs with expected answers, checked before the real input.
//!
//! They live next to the input (`inputs/<y>/<dd>/examples/N.txt`) and are listed in the
//! private `meta.toml`. `aocsql fetch` adds the puzzle page's example (`source = "auto"`);
//! the ones you add or correct are `source = "manual"`, and a refresh never overwrites them.

use crate::meta::{DataMeta, Example};
use crate::workspace::{DayId, Workspace};
use anyhow::{Context, Result, bail};
use std::path::{Component, Path, PathBuf};

/// An example as shown to the user. `n` is 1-based, as in `--example N`.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub n: usize,
    pub file: PathBuf,
    pub input: Option<String>,
    pub part1: Option<String>,
    pub part2: Option<String>,
    pub source: Option<String>,
}

pub fn list(ws: &Workspace, day: DayId) -> Result<Vec<View>> {
    let meta = DataMeta::load(&ws.meta_path(day))?;
    let data = ws.day_data_dir(day);
    Ok(meta
        .examples
        .into_iter()
        .enumerate()
        .map(|(i, e)| View {
            n: i + 1,
            input: std::fs::read_to_string(data.join(&e.file)).ok(),
            file: e.file,
            part1: e.part1,
            part2: e.part2,
            source: e.source,
        })
        .collect())
}

/// Add an example; returns its number.
pub fn add(ws: &Workspace, day: DayId, input: &str, part1: Option<&str>, part2: Option<&str>) -> Result<usize> {
    let input = normalize_input(input)?;
    let (part1, part2) = (answer(part1), answer(part2));
    if part1.is_none() && part2.is_none() {
        bail!("give the expected answer for part 1, part 2 or both");
    }
    let meta_path = ws.meta_path(day);
    let mut meta = DataMeta::load(&meta_path)?;
    let data = ws.day_data_dir(day);
    std::fs::create_dir_all(data.join("examples"))?;
    let file = (1..)
        .map(|k| PathBuf::from(format!("examples/{k}.txt")))
        .find(|f| !data.join(f).exists() && !meta.examples.iter().any(|e| &e.file == f))
        .expect("unbounded");
    std::fs::write(data.join(&file), input)?;
    meta.examples.push(Example { file, part1, part2, source: Some("manual".into()) });
    meta.save(&meta_path)?;
    Ok(meta.examples.len())
}

/// Replace example `n`'s expected answers (and its input, when given).
pub fn update(
    ws: &Workspace,
    day: DayId,
    n: usize,
    input: Option<&str>,
    part1: Option<&str>,
    part2: Option<&str>,
) -> Result<()> {
    let meta_path = ws.meta_path(day);
    let mut meta = DataMeta::load(&meta_path)?;
    let data = ws.day_data_dir(day);
    let ex = meta.examples.get_mut(n.wrapping_sub(1)).with_context(|| format!("there is no example {n}"))?;
    let (part1, part2) = (answer(part1), answer(part2));
    if part1.is_none() && part2.is_none() {
        bail!("give the expected answer for part 1, part 2 or both");
    }
    if let Some(input) = input {
        let path = data.join(inside_examples(&ex.file)?);
        std::fs::write(path, normalize_input(input)?)?;
    }
    if (ex.part1.as_deref(), ex.part2.as_deref()) != (part1.as_deref(), part2.as_deref()) || input.is_some() {
        ex.source = Some("manual".into());
    }
    (ex.part1, ex.part2) = (part1, part2);
    meta.save(&meta_path)?;
    Ok(())
}

/// Remove example `n` and its file (unless another example uses the same file).
pub fn remove(ws: &Workspace, day: DayId, n: usize) -> Result<()> {
    let meta_path = ws.meta_path(day);
    let mut meta = DataMeta::load(&meta_path)?;
    if n == 0 || n > meta.examples.len() {
        bail!("there is no example {n}");
    }
    let ex = meta.examples.remove(n - 1);
    if !meta.examples.iter().any(|e| e.file == ex.file)
        && let Ok(rel) = inside_examples(&ex.file)
    {
        let _ = std::fs::remove_file(ws.day_data_dir(day).join(rel));
    }
    meta.save(&meta_path)?;
    Ok(())
}

fn answer(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// LF line endings and exactly one trailing newline, like the examples `fetch` saves.
fn normalize_input(s: &str) -> Result<String> {
    let s = s.replace("\r\n", "\n");
    let s = s.trim_end_matches('\n');
    if s.trim().is_empty() {
        bail!("the example input is empty");
    }
    Ok(format!("{s}\n"))
}

/// Only ever write or delete under `examples/`, whatever meta.toml says.
fn inside_examples(file: &Path) -> Result<&Path> {
    let ok = file.starts_with("examples") && file.components().all(|c| matches!(c, Component::Normal(_)));
    if !ok {
        bail!("refusing to touch {}: examples live under examples/", file.display());
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws() -> (tempfile::TempDir, Workspace, DayId) {
        let dir = tempfile::tempdir().unwrap();
        crate::scaffold::init_workspace(dir.path()).unwrap();
        let ws = Workspace::discover(dir.path()).unwrap();
        let day = DayId::new(2024, 1).unwrap();
        crate::scaffold::new_day(&ws, day, Some("Test")).unwrap();
        (dir, ws, day)
    }

    #[test]
    fn add_edit_and_remove_examples() {
        let (_d, ws, day) = ws();
        assert!(add(&ws, day, "  \n", Some("1"), None).is_err(), "empty input");
        assert!(add(&ws, day, "1\n2", Some(" "), None).is_err(), "no expected answer");

        assert_eq!(add(&ws, day, "1\r\n2\n\n", Some(" 3 "), None).unwrap(), 1);
        assert_eq!(add(&ws, day, "x", None, Some("9")).unwrap(), 2);
        let l = list(&ws, day).unwrap();
        assert_eq!(l[0].input.as_deref(), Some("1\n2\n"));
        assert_eq!((l[0].part1.as_deref(), l[0].part2.as_deref()), (Some("3"), None));
        assert_eq!(l[1].file, PathBuf::from("examples/2.txt"));
        assert_eq!(l[1].source.as_deref(), Some("manual"));

        update(&ws, day, 1, None, Some("3"), Some("4")).unwrap();
        assert_eq!(list(&ws, day).unwrap()[0].part2.as_deref(), Some("4"));
        assert!(update(&ws, day, 3, None, Some("1"), None).is_err());

        remove(&ws, day, 1).unwrap();
        let l = list(&ws, day).unwrap();
        assert_eq!((l.len(), l[0].n, l[0].file.clone()), (1, 1, PathBuf::from("examples/2.txt")));
        assert!(!ws.day_data_dir(day).join("examples/1.txt").exists());
        // The freed name is reused.
        add(&ws, day, "y", Some("1"), None).unwrap();
        assert_eq!(list(&ws, day).unwrap()[1].file, PathBuf::from("examples/1.txt"));
    }

    #[test]
    fn never_touches_files_outside_examples() {
        let (_d, ws, day) = ws();
        let meta_path = ws.meta_path(day);
        let mut meta = DataMeta::load(&meta_path).unwrap();
        meta.examples.push(Example { file: "../../../aoc.toml".into(), part1: Some("1".into()), ..Default::default() });
        meta.save(&meta_path).unwrap();
        assert!(update(&ws, day, 1, Some("boom"), Some("1"), None).is_err());
        remove(&ws, day, 1).unwrap();
        assert!(ws.root.join("aoc.toml").exists());
    }

    #[test]
    fn starter_parts_are_recognised_until_edited() {
        let (_d, ws, day) = ws();
        assert!(crate::scaffold::is_starter(&ws, day, 1, "duckdb"));
        let p = ws.day_dir(day).join("part1.sql");
        std::fs::write(&p, std::fs::read_to_string(&p).unwrap().replace("count(*)", "sum(1)")).unwrap();
        assert!(!crate::scaffold::is_starter(&ws, day, 1, "duckdb"));
        assert!(crate::scaffold::is_starter(&ws, day, 2, "duckdb"));
    }

    #[test]
    fn set_engines_edits_day_toml_in_place() {
        let (_d, ws, day) = ws();
        crate::scaffold::set_engines(&ws, day, &["duckdb".into(), "sqlite".into()]).unwrap();
        let text = std::fs::read_to_string(ws.day_dir(day).join("day.toml")).unwrap();
        assert!(text.contains("engines = [\"duckdb\", \"sqlite\"]"), "{text}");
        assert!(text.contains("title = \"Test\""));
        assert!(crate::scaffold::set_engines(&ws, day, &["a b".into()]).is_err());
    }
}
