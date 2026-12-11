//! Per-day metadata.
//!
//! * `solutions/<y>/<dd>/day.toml` — **public**: title, tags, engines the solution supports.
//! * `inputs/<y>/<dd>/meta.toml`   — **private**: verified answers, examples with expected
//!   answers, rejected submissions. Kept out of the public repo because AoC asks that
//!   inputs and puzzle text not be redistributed.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DayInfo {
    pub title: Option<String>,
    /// Engines this solution is expected to pass on. Empty = the workspace default engine.
    pub engines: Vec<String>,
    pub tags: Vec<String>,
    pub notes: Option<String>,
}

impl DayInfo {
    pub fn load(path: &Path) -> Result<DayInfo> {
        if !path.is_file() {
            return Ok(DayInfo::default());
        }
        let text = std::fs::read_to_string(path)?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DataMeta {
    pub answers: Answers,
    #[serde(rename = "example", skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<Example>,
    #[serde(rename = "rejected", skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<Rejected>,
    /// sha256 of input.txt when the answers were recorded (detects a swapped input).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_sha256: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Answers {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part1: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part2: Option<String>,
}

impl Answers {
    pub fn get(&self, part: u8) -> Option<&str> {
        match part {
            1 => self.part1.as_deref(),
            2 => self.part2.as_deref(),
            _ => None,
        }
    }
    pub fn set(&mut self, part: u8, value: String) {
        match part {
            1 => self.part1 = Some(value),
            _ => self.part2 = Some(value),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Example {
    /// Path relative to the day's data dir.
    pub file: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part1: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part2: Option<String>,
    /// `auto` when the expected answer was guessed from the puzzle page — verify it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl Example {
    pub fn expected(&self, part: u8) -> Option<&str> {
        match part {
            1 => self.part1.as_deref(),
            2 => self.part2.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Rejected {
    pub part: u8,
    pub answer: String,
    /// `too high`, `too low` or absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

impl DataMeta {
    pub fn load(path: &Path) -> Result<DataMeta> {
        if !path.is_file() {
            return Ok(DataMeta::default());
        }
        let text = std::fs::read_to_string(path)?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let body = toml::to_string_pretty(self)?;
        let header = "# Private puzzle data (do not publish). Managed by aocsql; edits are welcome.\n\n";
        std::fs::write(path, format!("{header}{body}"))?;
        Ok(())
    }
}

/// Decision of the submission guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Guard {
    /// Nothing known contradicts the answer.
    Submit,
    /// The correct answer is already known.
    Known { correct: String },
    /// This exact answer was already rejected.
    AlreadyRejected { hint: Option<String> },
    /// A previous "too high"/"too low" response rules it out.
    OutOfBounds { reason: String },
}

/// Check an answer against everything already known before bothering the AoC server
/// (wrong answers carry an increasing timeout).
pub fn guard(meta: &DataMeta, part: u8, answer: &str) -> Guard {
    if let Some(c) = meta.answers.get(part) {
        return Guard::Known { correct: c.to_string() };
    }
    let mine = answer.trim();
    let mut rejected = meta.rejected.iter().filter(|r| r.part == part);
    if let Some(r) = rejected.clone().find(|r| r.answer.trim() == mine) {
        return Guard::AlreadyRejected { hint: r.hint.clone() };
    }
    if let Ok(n) = mine.parse::<i128>() {
        for r in rejected.by_ref() {
            let Ok(v) = r.answer.trim().parse::<i128>() else { continue };
            match r.hint.as_deref() {
                Some("too high") if n >= v => {
                    return Guard::OutOfBounds { reason: format!("{v} was too high, and {n} >= {v}") };
                }
                Some("too low") if n <= v => {
                    return Guard::OutOfBounds { reason: format!("{v} was too low, and {n} <= {v}") };
                }
                _ => {}
            }
        }
    }
    Guard::Submit
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rej(answer: &str, hint: Option<&str>) -> Rejected {
        Rejected { part: 1, answer: answer.into(), hint: hint.map(Into::into), at: None }
    }

    #[test]
    fn guard_logic() {
        let mut m = DataMeta::default();
        assert_eq!(guard(&m, 1, "5"), Guard::Submit);
        m.rejected = vec![rej("100", Some("too high")), rej("10", Some("too low")), rej("abc", None)];
        assert_eq!(guard(&m, 1, "abc"), Guard::AlreadyRejected { hint: None });
        assert!(matches!(guard(&m, 1, "150"), Guard::OutOfBounds { .. }));
        assert!(matches!(guard(&m, 1, "10"), Guard::AlreadyRejected { .. }));
        assert!(matches!(guard(&m, 1, "3"), Guard::OutOfBounds { .. }));
        assert_eq!(guard(&m, 1, "50"), Guard::Submit);
        assert_eq!(guard(&m, 2, "150"), Guard::Submit);
        m.answers.part1 = Some("42".into());
        assert_eq!(guard(&m, 1, "50"), Guard::Known { correct: "42".into() });
    }

    #[test]
    fn meta_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p: PathBuf = dir.path().join("meta.toml");
        let mut m = DataMeta::default();
        m.answers.part1 = Some("1".into());
        m.examples.push(Example { file: "examples/1.txt".into(), part1: Some("11".into()), ..Default::default() });
        m.rejected.push(rej("7", Some("too low")));
        m.save(&p).unwrap();
        assert_eq!(DataMeta::load(&p).unwrap(), m);
    }
}
