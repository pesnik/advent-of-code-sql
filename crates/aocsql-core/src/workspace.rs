//! Workspace discovery, configuration (`aoc.toml`) and path conventions.
//!
//! ```text
//! aoc.toml                         workspace marker + config
//! solutions/<year>/<dd>/           committed: day.toml, setup[.engine].sql, part{1,2}[.engine].sql
//! lib/<engine>/*.sql               committed: helper macros/functions loaded before every run
//! inputs/<year>/<dd>/              PRIVATE (gitignored or a private submodule):
//!     input.txt, examples/*.txt, meta.toml (answers, examples, rejected guesses), puzzle.html
//! .aocsql/                         local state: run history (DuckDB), embedded Postgres data
//! ```

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

pub const CONFIG_FILE: &str = "aoc.toml";

/// Advent ends on the 25th: no event has a puzzle after it.
pub const LAST_DAY: u8 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DayId {
    pub year: u16,
    pub day: u8,
}

impl DayId {
    pub fn new(year: u16, day: u8) -> Result<Self> {
        if !(2015..=2100).contains(&year) {
            bail!("year {year} is out of range (2015..)");
        }
        if !(1..=LAST_DAY).contains(&day) {
            bail!("day {day} is out of range (1..={LAST_DAY})");
        }
        Ok(Self { year, day })
    }

    /// The puzzles an event is expected to have before adventofcode.com is asked: 25 until
    /// 2024, 12 from 2025 on. [`crate::event::days`] corrects it from the site.
    pub fn expected_days(year: u16) -> u8 {
        if year >= 2025 { 12 } else { 25 }
    }

    /// The latest event that has started (December of this year, else last year), Eastern time.
    pub fn current_event_year() -> u16 {
        let now = jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::fixed(jiff::tz::offset(-5)));
        if now.month() == 12 { now.year() as u16 } else { now.year() as u16 - 1 }
    }

    /// Puzzles unlock at midnight US Eastern (UTC-5, no DST in December).
    pub fn unlock_time(&self) -> jiff::Timestamp {
        let civil = jiff::civil::date(self.year as i16, 12, self.day as i8).at(5, 0, 0, 0);
        civil.to_zoned_datetime(jiff::tz::TimeZone::UTC).map(|z| z.timestamp()).unwrap_or(jiff::Timestamp::UNIX_EPOCH)
    }

    pub fn is_unlocked(&self) -> bool {
        jiff::Timestamp::now() >= self.unlock_time()
    }

    /// Today's date as a day of Advent (December 1–25, Eastern time). Whether it has a puzzle
    /// depends on the event's length: [`crate::event::today`] answers that.
    pub fn advent_today() -> Option<DayId> {
        let now = jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::fixed(jiff::tz::offset(-5)));
        let day = now.day() as u8;
        (now.month() == 12 && day <= LAST_DAY).then(|| DayId { year: now.year() as u16, day })
    }

    pub fn url(&self) -> String {
        format!("https://adventofcode.com/{}/day/{}", self.year, self.day)
    }
}

impl fmt::Display for DayId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{:02}", self.year, self.day)
    }
}

impl FromStr for DayId {
    type Err = anyhow::Error;
    /// Accepts `2024/1`, `2024-01`, `2024:01`, `2024 1`.
    fn from_str(s: &str) -> Result<Self> {
        let parts: Vec<&str> = s.split(['/', '-', ':', ' ']).filter(|p| !p.is_empty()).collect();
        let [y, d] = parts.as_slice() else { bail!("expected <year>/<day>, got {s:?}") };
        DayId::new(y.parse().context("bad year")?, d.parse().context("bad day")?)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Engine used when none is given (`duckdb`, `postgres`, `sqlite`, or an `[engines.<name>]`).
    pub default_engine: String,
    pub solutions_dir: PathBuf,
    pub data_dir: PathBuf,
    pub lib_dir: PathBuf,
    pub state_dir: PathBuf,
    pub templates_dir: PathBuf,
    pub aoc: AocConfig,
    pub postgres: PostgresConfig,
    pub git: GitConfig,
    pub ui: UiConfig,
    /// External engines driven through a CLI (stdin script -> stdout), e.g. clickhouse-local.
    pub engines: BTreeMap<String, ExternalEngineConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_engine: "duckdb".into(),
            solutions_dir: "solutions".into(),
            data_dir: "inputs".into(),
            lib_dir: "lib".into(),
            state_dir: ".aocsql".into(),
            templates_dir: "templates".into(),
            aoc: AocConfig::default(),
            postgres: PostgresConfig::default(),
            git: GitConfig::default(),
            ui: UiConfig::default(),
            engines: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AocConfig {
    /// Public URL of this repository; sent in the User-Agent as AoC asks automated tools to do.
    pub repo: Option<String>,
    /// Full User-Agent override.
    pub user_agent: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiConfig {
    /// Default theme of `aocsql ui` (each browser can still pick its own): auto, aocsql,
    /// aocsql-light, 0x7a69, papercolor-light, papercolor-dark, github-light, github-dark,
    /// gruvbox-light, gruvbox, rosepine-dawn, rosepine, rosepine-moon, catppuccin-latte,
    /// catppuccin-frappe, catppuccin-macchiato, catppuccin-mocha.
    pub theme: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitConfig {
    /// Commit the solution (with provenance trailers) when AoC accepts an answer.
    pub auto_commit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PostgresConfig {
    /// `embedded` (aocsql downloads and runs a pinned server) or `external` (use `url`).
    pub mode: String,
    /// Version requirement for the embedded server, e.g. `=18` or `=18.1.0`.
    pub version: String,
    /// Connection string for `external` mode. `DATABASE_URL` overrides it.
    pub url: Option<String>,
}

impl Default for PostgresConfig {
    fn default() -> Self {
        Self { mode: "embedded".into(), version: "=18".into(), url: None }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalEngineConfig {
    /// Command + args; the generated script is written to stdin.
    pub command: Vec<String>,
    /// Command printing the engine version (optional).
    #[serde(default)]
    pub version_command: Option<Vec<String>>,
    /// DDL used to create the input tables.
    #[serde(default = "default_input_ddl")]
    pub input_ddl: String,
    /// Separator of the output columns (default tab).
    #[serde(default = "default_sep")]
    pub separator: String,
    /// Whether the output's first line is a header row.
    #[serde(default)]
    pub header: bool,
}

fn default_input_ddl() -> String {
    "CREATE TABLE input (lineno INTEGER, line VARCHAR);\nCREATE TABLE input_raw (content VARCHAR);".into()
}
fn default_sep() -> String {
    "\t".into()
}

#[derive(Debug, Clone)]
pub struct Workspace {
    pub root: PathBuf,
    pub config: Config,
}

impl Workspace {
    /// Walk up from `start` looking for `aoc.toml`.
    pub fn discover(start: &Path) -> Result<Workspace> {
        let start = start.canonicalize().unwrap_or_else(|_| start.to_path_buf());
        for dir in start.ancestors() {
            let cfg = dir.join(CONFIG_FILE);
            if cfg.is_file() {
                return Self::open(dir);
            }
        }
        bail!("no {CONFIG_FILE} found in {} or any parent directory (create one with `aocsql init`)", start.display())
    }

    pub fn open(root: &Path) -> Result<Workspace> {
        let path = root.join(CONFIG_FILE);
        let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        let config: Config = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        Ok(Workspace { root: root.to_path_buf(), config })
    }

    fn abs(&self, p: &Path) -> PathBuf {
        if p.is_absolute() { p.to_path_buf() } else { self.root.join(p) }
    }

    pub fn solutions_dir(&self) -> PathBuf {
        self.abs(&self.config.solutions_dir)
    }
    pub fn data_dir(&self) -> PathBuf {
        self.abs(&self.config.data_dir)
    }
    pub fn lib_dir(&self) -> PathBuf {
        self.abs(&self.config.lib_dir)
    }
    pub fn state_dir(&self) -> PathBuf {
        self.abs(&self.config.state_dir)
    }
    pub fn templates_dir(&self) -> PathBuf {
        self.abs(&self.config.templates_dir)
    }

    /// `p` relative to the workspace root, with `/` between parts on every OS: for showing to
    /// people and agents. A path outside the workspace is shown as it is.
    pub fn rel(&self, p: &Path) -> String {
        match p.strip_prefix(&self.root) {
            Ok(r) => r.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"),
            Err(_) => p.display().to_string(),
        }
    }

    pub fn day_dir(&self, d: DayId) -> PathBuf {
        self.solutions_dir().join(d.year.to_string()).join(format!("{:02}", d.day))
    }
    pub fn day_data_dir(&self, d: DayId) -> PathBuf {
        self.data_dir().join(d.year.to_string()).join(format!("{:02}", d.day))
    }
    pub fn input_path(&self, d: DayId) -> PathBuf {
        self.day_data_dir(d).join("input.txt")
    }
    pub fn meta_path(&self, d: DayId) -> PathBuf {
        self.day_data_dir(d).join("meta.toml")
    }
    pub fn puzzle_cache(&self, d: DayId) -> PathBuf {
        self.day_data_dir(d).join("puzzle.html")
    }

    /// `part1.duckdb.sql` if present, else `part1.sql`.
    pub fn part_file(&self, d: DayId, part: u8, engine: &str) -> Option<PathBuf> {
        self.engine_file(d, &format!("part{part}"), engine)
    }

    pub fn setup_file(&self, d: DayId, engine: &str) -> Option<PathBuf> {
        self.engine_file(d, "setup", engine)
    }

    fn engine_file(&self, d: DayId, stem: &str, engine: &str) -> Option<PathBuf> {
        let dir = self.day_dir(d);
        let specific = dir.join(format!("{stem}.{engine}.sql"));
        if specific.is_file() {
            return Some(specific);
        }
        let generic = dir.join(format!("{stem}.sql"));
        generic.is_file().then_some(generic)
    }

    /// Helper library files for an engine, in load order (sorted by file name).
    pub fn lib_files(&self, engine: &str) -> Vec<PathBuf> {
        let dir = self.lib_dir().join(engine);
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.extension().is_some_and(|x| x == "sql"))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        files
    }

    /// All days that have a solution directory, sorted.
    pub fn days(&self) -> Vec<DayId> {
        let mut out = Vec::new();
        let Ok(years) = std::fs::read_dir(self.solutions_dir()) else { return out };
        for y in years.flatten() {
            let Some(year) = y.file_name().to_str().and_then(|s| s.parse::<u16>().ok()) else { continue };
            let Ok(days) = std::fs::read_dir(y.path()) else { continue };
            for d in days.flatten() {
                if let Some(day) = d.file_name().to_str().and_then(|s| s.parse::<u8>().ok())
                    && let Ok(id) = DayId::new(year, day)
                {
                    out.push(id);
                }
            }
        }
        out.sort();
        out
    }

    /// Set `[git] auto_commit` in aoc.toml, keeping the rest of the file (and its comments).
    pub fn set_auto_commit(&self, on: bool) -> Result<()> {
        let path = self.root.join(CONFIG_FILE);
        let text = std::fs::read_to_string(&path)?;
        let line = format!("auto_commit = {on}");
        let re = regex::Regex::new(r"(?m)^[ \t]*#?[ \t]*auto_commit[ \t]*=[ \t]*(true|false)[ \t]*$").unwrap();
        let new = if re.is_match(&text) {
            re.replace(&text, line.as_str()).into_owned()
        } else if let Some(i) = text.find("[git]") {
            let end = text[i..].find('\n').map(|n| i + n + 1).unwrap_or(text.len());
            format!("{}{line}\n{}", &text[..end], &text[end..])
        } else {
            format!("{}\n[git]\n{line}\n", text.trim_end())
        };
        toml::from_str::<Config>(&new).context("aoc.toml would no longer parse; not changing it")?;
        std::fs::write(&path, new)?;
        Ok(())
    }

    /// Infer a day from a path inside `solutions/<year>/<dd>` or `inputs/<year>/<dd>`.
    pub fn day_from_path(&self, path: &Path) -> Option<DayId> {
        let path = path.canonicalize().ok()?;
        for base in [self.solutions_dir(), self.data_dir()] {
            let base = base.canonicalize().unwrap_or(base);
            if let Ok(rel) = path.strip_prefix(&base) {
                let mut it = rel.components().filter_map(|c| c.as_os_str().to_str());
                let year = it.next()?.parse().ok()?;
                let day = it.next()?.parse().ok()?;
                return DayId::new(year, day).ok();
            }
        }
        None
    }

    pub fn user_agent(&self) -> String {
        if let Some(ua) = &self.config.aoc.user_agent {
            return ua.clone();
        }
        let repo = self.config.aoc.repo.as_deref().unwrap_or(env!("CARGO_PKG_REPOSITORY"));
        format!("aocsql/{} (+{repo})", env!("CARGO_PKG_VERSION"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_auto_commit_edits_in_place_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let ws_at = |toml: &str| {
            std::fs::write(dir.path().join(CONFIG_FILE), toml).unwrap();
            Workspace::open(dir.path()).unwrap()
        };
        let read = || std::fs::read_to_string(dir.path().join(CONFIG_FILE)).unwrap();

        // A commented default is switched on, and comments elsewhere survive.
        let ws = ws_at("# my notes\n[git]\n# auto_commit = false\n");
        ws.set_auto_commit(true).unwrap();
        assert_eq!(read(), "# my notes\n[git]\nauto_commit = true\n");
        assert!(Workspace::open(dir.path()).unwrap().config.git.auto_commit);
        ws.set_auto_commit(false).unwrap();
        assert!(!Workspace::open(dir.path()).unwrap().config.git.auto_commit);

        // A [git] table without the key gets it; no [git] table gets one.
        ws_at("[git]\n").set_auto_commit(true).unwrap();
        assert_eq!(read(), "[git]\nauto_commit = true\n");
        ws_at("[ui]\ntheme = \"gruvbox\"\n").set_auto_commit(true).unwrap();
        assert!(read().ends_with("[git]\nauto_commit = true\n"));
        assert!(Workspace::open(dir.path()).unwrap().config.git.auto_commit);
    }

    #[test]
    fn day_id_parsing() {
        assert_eq!("2024/1".parse::<DayId>().unwrap(), DayId { year: 2024, day: 1 });
        assert_eq!("2024-07".parse::<DayId>().unwrap().to_string(), "2024/07");
        assert!("2024/26".parse::<DayId>().is_err());
        assert!("x".parse::<DayId>().is_err());
    }

    #[test]
    fn unlock_is_5am_utc() {
        let t = DayId::new(2025, 3).unwrap().unlock_time();
        assert_eq!(t.to_string(), "2025-12-03T05:00:00Z");
    }

    #[test]
    fn config_defaults_and_overrides() {
        let c: Config = toml::from_str("default_engine = \"postgres\"\n[postgres]\nmode = \"external\"").unwrap();
        assert_eq!(c.default_engine, "postgres");
        assert_eq!(c.postgres.version, "=18");
        assert_eq!(c.data_dir, PathBuf::from("inputs"));
        assert!(toml::from_str::<Config>("bogus = 1").is_err());
    }
}
