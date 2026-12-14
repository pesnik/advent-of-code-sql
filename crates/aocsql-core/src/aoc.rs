//! adventofcode.com client: inputs, puzzle pages, submissions.
//!
//! Follows the AoC automation guidelines: identifies itself via User-Agent (with the
//! repo URL from `aoc.toml`), caches everything it downloads, never refetches an
//! input, refuses to fetch locked puzzles, and keeps a ≥5 s gap between requests.

use crate::workspace::{DayId, LAST_DAY, Workspace};
use anyhow::{Context, Result, bail};
use regex::Regex;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

const BASE: &str = "https://adventofcode.com";

/// The site root. `AOCSQL_AOC_BASE` points it at a local mock in tests; never needed otherwise.
fn base() -> String {
    std::env::var("AOCSQL_AOC_BASE").unwrap_or_else(|_| BASE.to_string())
}

/// Gap between requests. Only a mock (`AOCSQL_AOC_BASE`) may shorten it, so tests stay fast
/// while adventofcode.com always gets ≥5 s.
fn min_gap() -> Duration {
    match std::env::var("AOCSQL_AOC_BASE") {
        Ok(_) => std::env::var("AOCSQL_AOC_MIN_GAP_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .map(Duration::from_millis)
            .unwrap_or(MIN_GAP),
        Err(_) => MIN_GAP,
    }
}
const MIN_GAP: Duration = Duration::from_secs(5);

/// Session token lookup order: `AOC_SESSION` env (a `.env` file counts), then
/// `$XDG_CONFIG_HOME/aocsql/session` or `~/.config/aocsql/session`.
pub fn session_token() -> Option<String> {
    if let Ok(t) = std::env::var("AOC_SESSION")
        && !t.trim().is_empty()
    {
        return Some(t.trim().trim_start_matches("session=").to_string());
    }
    let path = session_file()?;
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().trim_start_matches("session=").to_string())
        .filter(|s| !s.is_empty())
}

/// Where the session comes from, if anywhere: `"env"` (AOC_SESSION) or `"file"`.
pub fn session_source() -> Option<&'static str> {
    if std::env::var("AOC_SESSION").is_ok_and(|t| !t.trim().is_empty()) {
        return Some("env");
    }
    session_file().filter(|p| std::fs::read_to_string(p).is_ok_and(|s| !s.trim().is_empty())).map(|_| "file")
}

/// Normalize a pasted cookie (`session=…`, quotes, whitespace) and check its shape.
pub fn normalize_session(raw: &str) -> Result<String> {
    let t = raw.trim().trim_matches(['"', '\'']).trim().trim_start_matches("session=").trim().to_string();
    if t.len() < 64 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("that doesn't look like an AoC session cookie (expected a long hex string)");
    }
    Ok(t)
}

/// Store the session where every aocsql command finds it, readable only by the owner.
pub fn save_session(token: &str) -> Result<PathBuf> {
    let path = session_file().context("no home directory")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path)?;
        f.write_all(token.as_bytes())?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    std::fs::write(&path, token)?;
    Ok(path)
}

/// Remove the stored session. Returns whether there was one.
pub fn clear_session() -> Result<bool> {
    match session_file() {
        Some(p) if p.exists() => {
            std::fs::remove_file(p)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

pub fn session_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".config")))?;
    Some(base.join("aocsql").join("session"))
}

/// The result of looking for a sign-in in the local browsers.
pub enum BrowserSignIn {
    /// A session adventofcode.com accepted; it has been saved for every aocsql command.
    SignedIn { user: String, browser: &'static str, profile: String, saved_to: PathBuf, token: String },
    /// Nothing usable. `rejected` counts sessions found but no longer accepted by the site;
    /// `blocked` lists installed browsers the OS would not let aocsql read.
    NotFound { searched: Vec<&'static str>, blocked: Vec<&'static str>, rejected: usize, problems: Vec<String> },
}

/// Sign in with the adventofcode.com session a local browser already has: every session found
/// is checked with the site (newest first) and the first one it accepts is saved.
pub fn sign_in_from_browser(ws: Option<&Workspace>) -> Result<BrowserSignIn> {
    #[cfg(feature = "browser-login")]
    {
        let home = browser_home().context("no home directory")?;
        let scan = crate::browser::scan(&home);
        let mut rejected = 0;
        for found in scan.found {
            let Ok(token) = normalize_session(&found.token) else { continue };
            let client = match ws {
                Some(ws) => Client::with_session(ws, token.clone()),
                None => Client::standalone(token.clone()),
            };
            match client.whoami(DayId::current_event_year())? {
                Some(user) => {
                    let saved_to = save_session(&token)?;
                    return Ok(BrowserSignIn::SignedIn {
                        user,
                        browser: found.browser,
                        profile: found.profile,
                        saved_to,
                        token,
                    });
                }
                None => rejected += 1,
            }
        }
        Ok(BrowserSignIn::NotFound {
            searched: scan.searched,
            blocked: scan.blocked,
            rejected,
            problems: scan.problems,
        })
    }
    #[cfg(not(feature = "browser-login"))]
    {
        let _ = ws;
        Ok(BrowserSignIn::NotFound {
            searched: vec![],
            blocked: vec![],
            rejected: 0,
            problems: vec!["this aocsql was built without the browser-login feature".into()],
        })
    }
}

/// The result of logging in through a window aocsql opened.
pub enum WindowSignIn {
    /// A session adventofcode.com accepted; it has been saved for every aocsql command.
    SignedIn {
        user: String,
        browser: &'static str,
        saved_to: PathBuf,
        token: String,
    },
    /// The window was closed before the login finished.
    Closed,
    Cancelled,
    TimedOut,
}

/// How long a login window stays open without a login.
#[cfg(all(unix, feature = "browser-login"))]
const LOGIN_WITHIN: Duration = Duration::from_secs(10 * 60);

/// The browser [`sign_in_with_window`] would open; None if it can't here (no supported
/// browser, no screen, or Windows).
pub fn login_window_browser() -> Option<&'static str> {
    #[cfg(all(unix, feature = "browser-login"))]
    return login_browser().map(|b| b.name);
    #[cfg(not(all(unix, feature = "browser-login")))]
    None
}

/// Against a mock site (`AOCSQL_AOC_BASE`) a real browser is never opened, only the stand-in
/// named by `AOCSQL_LOGIN_BROWSER`.
#[cfg(all(unix, feature = "browser-login"))]
fn login_browser() -> Option<crate::login_window::LoginBrowser> {
    if std::env::var_os("AOCSQL_AOC_BASE").is_some() {
        return std::env::var_os("AOCSQL_LOGIN_BROWSER")
            .map(|p| crate::login_window::LoginBrowser::firefox_at(PathBuf::from(p)));
    }
    crate::login_window::find()
}

/// Open adventofcode.com's login page in a browser window with a throwaway profile, wait for
/// the login, check the session with the site and save it. Blocks until then, until the
/// window is closed, or until `cancelled` says so.
pub fn sign_in_with_window(ws: Option<&Workspace>, cancelled: &dyn Fn() -> bool) -> Result<WindowSignIn> {
    #[cfg(all(unix, feature = "browser-login"))]
    {
        use crate::login_window::Outcome;
        let browser = login_browser().context("no browser here can open a login window")?;
        let raw = match browser.wait_for_session(&format!("{}/auth/login", base()), LOGIN_WITHIN, cancelled)? {
            Outcome::Session(raw) => raw,
            Outcome::Closed => return Ok(WindowSignIn::Closed),
            Outcome::Cancelled => return Ok(WindowSignIn::Cancelled),
            Outcome::TimedOut => return Ok(WindowSignIn::TimedOut),
        };
        let token = normalize_session(&raw)?;
        let client = match ws {
            Some(ws) => Client::with_session(ws, token.clone()),
            None => Client::standalone(token.clone()),
        };
        let user = client
            .whoami(DayId::current_event_year())?
            .context("adventofcode.com did not accept the new session; try again")?;
        let saved_to = save_session(&token)?;
        Ok(WindowSignIn::SignedIn { user, browser: browser.name, saved_to, token })
    }
    #[cfg(not(all(unix, feature = "browser-login")))]
    {
        let _ = (ws, cancelled);
        bail!("no browser here can open a login window")
    }
}

/// Where browser profiles live. Tests against a mock site (`AOCSQL_AOC_BASE`) point this at a
/// fixture with `AOCSQL_BROWSER_HOME`, so they never read the real browsers.
#[cfg(feature = "browser-login")]
fn browser_home() -> Option<PathBuf> {
    if std::env::var_os("AOCSQL_AOC_BASE").is_some()
        && let Some(h) = std::env::var_os("AOCSQL_BROWSER_HOME")
    {
        return Some(PathBuf::from(h));
    }
    std::env::home_dir()
}

pub struct Client {
    agent: ureq::Agent,
    /// None for pages anyone can read, such as an event's calendar.
    session: Option<String>,
    throttle_file: PathBuf,
}

impl Client {
    pub fn new(ws: &Workspace) -> Result<Client> {
        let session = session_token().context(
            "not signed in to adventofcode.com: run `aocsql login` (uses the sign-in your browser already has), \
             connect in `aocsql ui`, or set AOC_SESSION",
        )?;
        Ok(Self::with_session(ws, session))
    }

    /// A client for a specific session (e.g. one being verified before it is saved).
    pub fn with_session(ws: &Workspace, session: String) -> Client {
        Self::build(ws.user_agent(), Some(session), ws.state_dir().join("last-request"))
    }

    /// A client that sends no session, for public pages; it shares the workspace's request gap.
    pub fn anonymous(ws: &Workspace) -> Client {
        Self::build(ws.user_agent(), None, ws.state_dir().join("last-request"))
    }

    /// A client outside any workspace (e.g. `aocsql login`): the default User-Agent, and the
    /// request gap tracked next to the stored session.
    pub fn standalone(session: String) -> Client {
        let ua = format!("aocsql/{} (+{})", env!("CARGO_PKG_VERSION"), env!("CARGO_PKG_REPOSITORY"));
        let throttle = session_file()
            .and_then(|p| p.parent().map(|d| d.join("last-request")))
            .unwrap_or_else(|| std::env::temp_dir().join("aocsql-last-request"));
        Self::build(ua, Some(session), throttle)
    }

    fn build(user_agent: String, session: Option<String>, throttle_file: PathBuf) -> Client {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .user_agent(user_agent)
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build()
            .into();
        Client { agent, session, throttle_file }
    }

    /// The signed-in user's display name, or None if the session is not accepted.
    pub fn whoami(&self, year: u16) -> Result<Option<String>> {
        let html = self.get(&format!("/{year}"))?;
        Ok(USER.captures(&html).map(|c| {
            let name = strip_tags(&c[1]);
            name.split_whitespace().collect::<Vec<_>>().join(" ")
        }))
    }

    fn throttle(&self) {
        if let Ok(meta) = std::fs::metadata(&self.throttle_file)
            && let Ok(modified) = meta.modified()
            && let Ok(age) = modified.elapsed()
            && age < min_gap()
        {
            std::thread::sleep(min_gap() - age);
        }
        if let Some(dir) = self.throttle_file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.throttle_file, b"");
    }

    /// The puzzles an event's calendar page links to: its last day number.
    pub fn calendar_days(&self, year: u16) -> Result<u8> {
        parse_calendar_days(&self.get(&format!("/{year}"))?, year)
            .with_context(|| format!("the {year} calendar page lists no puzzles"))
    }

    fn get(&self, path: &str) -> Result<String> {
        self.throttle();
        let mut req = self.agent.get(format!("{}{path}", base()));
        if let Some(session) = &self.session {
            req = req.header("Cookie", format!("session={session}"));
        }
        let mut resp = req.call().with_context(|| format!("GET {path}"))?;
        let status = resp.status().as_u16();
        let body = resp.body_mut().read_to_string()?;
        match status {
            200 => Ok(body),
            404 => bail!("GET {path}: 404 (no such puzzle, or not unlocked yet?)"),
            400 | 500 => bail!("GET {path}: {status} (is the session token valid/expired?)"),
            s => bail!("GET {path}: HTTP {s}"),
        }
    }

    pub fn input(&self, day: DayId) -> Result<String> {
        ensure_unlocked(day)?;
        self.get(&format!("/{}/day/{}/input", day.year, day.day))
    }

    pub fn puzzle(&self, day: DayId) -> Result<String> {
        ensure_unlocked(day)?;
        self.get(&format!("/{}/day/{}", day.year, day.day))
    }

    pub fn submit(&self, day: DayId, part: u8, answer: &str) -> Result<Submission> {
        self.throttle();
        let path = format!("/{}/day/{}/answer", day.year, day.day);
        let level = part.to_string();
        let session = self.session.as_deref().context("submitting an answer needs a session")?;
        let mut resp = self
            .agent
            .post(format!("{}{path}", base()))
            .header("Cookie", format!("session={session}"))
            .send_form([("level", level.as_str()), ("answer", answer)])
            .with_context(|| format!("POST {path}"))?;
        let status = resp.status().as_u16();
        let body = resp.body_mut().read_to_string()?;
        if status != 200 {
            bail!("POST {path}: HTTP {status}");
        }
        Ok(classify_submission(&body))
    }
}

/// The highest `/<year>/day/<n>` the page links to, if any.
pub fn parse_calendar_days(html: &str, year: u16) -> Option<u8> {
    let link = Regex::new(&format!(r#"href="/{year}/day/(\d+)""#)).ok()?;
    link.captures_iter(html).filter_map(|c| c[1].parse::<u8>().ok()).filter(|&d| (1..=LAST_DAY).contains(&d)).max()
}

pub fn ensure_unlocked(day: DayId) -> Result<()> {
    if !day.is_unlocked() {
        let wait = jiff::Timestamp::now().until(day.unlock_time()).unwrap_or_default();
        bail!("{day} unlocks at {} (in {wait:#}); use `--wait` to wait for it", day.unlock_time());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submission {
    Correct,
    Incorrect { hint: Option<String>, wait: Option<String> },
    TooSoon { wait: Option<String> },
    AlreadySolved,
    Unknown(String),
}

static ARTICLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<article[^>]*>(.*?)</article>").unwrap());
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").unwrap());
static WAIT_LEFT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"You have ([^.]*?) left to wait").unwrap());
static WAIT_PLEASE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)please wait ([^.]*?) before trying").unwrap());

pub fn classify_submission(html: &str) -> Submission {
    let text = ARTICLE.captures(html).map(|c| strip_tags(&c[1])).unwrap_or_else(|| strip_tags(html));
    let wait = WAIT_LEFT.captures(&text).or_else(|| WAIT_PLEASE.captures(&text)).map(|c| c[1].trim().to_string());
    if text.contains("That's the right answer") {
        Submission::Correct
    } else if text.contains("That's not the right answer") {
        let hint = if text.contains("too high") {
            Some("too high".to_string())
        } else if text.contains("too low") {
            Some("too low".to_string())
        } else {
            None
        };
        Submission::Incorrect { hint, wait }
    } else if text.contains("You gave an answer too recently") {
        Submission::TooSoon { wait }
    } else if text.contains("You don't seem to be solving the right level") {
        Submission::AlreadySolved
    } else {
        Submission::Unknown(text.trim().to_string())
    }
}

pub fn strip_tags(html: &str) -> String {
    html_escape::decode_html_entities(&TAGS.replace_all(html, "")).into_owned()
}

/// What we can learn from a puzzle page without redistributing it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PuzzlePage {
    pub title: Option<String>,
    /// `<pre><code>` blocks per part (part 2 present only after solving part 1).
    pub code_blocks: Vec<Vec<String>>,
    /// Best guess of each part's example answer: the last `<code><em>…</em></code>` in it.
    pub answer_guesses: Vec<Option<String>>,
    /// Answers shown as "Your puzzle answer was …" (once solved).
    pub solved_answers: Vec<String>,
}

static USER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<div class="user">(.*?)(?:<span class="star-count">|</div>)"#).unwrap());
static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<h2>--- Day \d+: (.*?) ---</h2>").unwrap());
static DESC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<article class="day-desc">(.*?)</article>"#).unwrap());
static PRE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<pre><code>(.*?)</code></pre>").unwrap());
static EM_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<code><em>([^<]*?)</em></code>|<em><code>([^<]*?)</code></em>").unwrap());
static SOLVED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Your puzzle answer was <code>(.*?)</code>").unwrap());

pub fn parse_puzzle(html: &str) -> PuzzlePage {
    let title = TITLE.captures(html).map(|c| strip_tags(&c[1]));
    let mut code_blocks = Vec::new();
    let mut answer_guesses = Vec::new();
    for art in DESC.captures_iter(html) {
        let body = &art[1];
        code_blocks.push(PRE.captures_iter(body).map(|c| strip_tags(&c[1])).collect());
        answer_guesses.push(
            EM_CODE
                .captures_iter(body)
                .filter_map(|c| c.get(1).or(c.get(2)).map(|m| strip_tags(m.as_str()).trim().to_string()))
                .filter(|s| !s.is_empty() && !s.contains('\n'))
                .last(),
        );
    }
    let solved_answers = SOLVED.captures_iter(html).map(|c| strip_tags(&c[1])).collect();
    PuzzlePage { title, code_blocks, answer_guesses, solved_answers }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_days_is_the_last_day_linked() {
        let html = r#"<a href="/2026/day/2">2</a><a href="/2026/day/12">12</a><a href="/2026/day/9">9</a>
                      <a href="/2025/day/20">old</a><a href="/2026/leaderboard">lb</a>"#;
        assert_eq!(parse_calendar_days(html, 2026), Some(12));
        assert_eq!(parse_calendar_days("<p>no puzzles yet</p>", 2026), None);
    }

    const PAGE: &str = r#"<main><article class="day-desc"><h2>--- Day 1: Historian &amp; Hysteria ---</h2>
<p>For example:</p><pre><code>3   4
4   3
</code></pre><p>The answer is <code><em>2</em></code> then <code><em>11</em></code>.</p></article>
<p>Your puzzle answer was <code>1234</code>.</p>
<article class="day-desc"><h2 id="part2">--- Part Two ---</h2><pre><code>x &lt; y</code></pre><p>Total: <em><code>31</code></em>.</p></article>
<p>Your puzzle answer was <code>5678</code>.</p></main>"#;

    #[test]
    fn parses_page() {
        let p = parse_puzzle(PAGE);
        assert_eq!(p.title.as_deref(), Some("Historian & Hysteria"));
        assert_eq!(p.code_blocks[0], vec!["3   4\n4   3\n"]);
        assert_eq!(p.code_blocks[1], vec!["x < y"]);
        assert_eq!(p.answer_guesses, vec![Some("11".into()), Some("31".into())]);
        assert_eq!(p.solved_answers, vec!["1234", "5678"]);
    }

    #[test]
    fn classifies_submissions() {
        let a = |s: &str| format!("<main><article><p>{s}</p></article></main>");
        assert_eq!(
            classify_submission(&a("That's the right answer! You are one gold star closer.")),
            Submission::Correct
        );
        assert_eq!(
            classify_submission(&a(
                "That's not the right answer; your answer is too high. Please wait one minute before trying again."
            )),
            Submission::Incorrect { hint: Some("too high".into()), wait: Some("one minute".into()) }
        );
        assert_eq!(
            classify_submission(&a(
                "You gave an answer too recently; you have to wait after submitting an answer before trying again.  You have 32s left to wait."
            )),
            Submission::TooSoon { wait: Some("32s".into()) }
        );
        assert_eq!(
            classify_submission(&a("You don't seem to be solving the right level.  Did you already complete it?")),
            Submission::AlreadySolved
        );
    }
}
