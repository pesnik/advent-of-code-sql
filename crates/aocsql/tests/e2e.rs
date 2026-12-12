//! End-to-end tests of the `aocsql` binary on a throw-away workspace.
//!
//! The puzzle here is made up (AoC content must not be redistributed):
//!   input: one integer per line
//!   part 1: the sum
//!   part 2: start at 1 and keep doubling; how many doublings until the value
//!           reaches the input's maximum? (a recursive CTE)
//!
//! PostgreSQL is exercised only when `AOCSQL_TEST_POSTGRES=1` (it may download a
//! pinned server on first use) or `DATABASE_URL` is set.

use assert_cmd::Command;
use predicates::prelude::*;
use std::path::Path;

const INPUT: &str = "3\n10\n7\n100\n";
const EXAMPLE: &str = "1\n2\n5\n";

const PART1: &str = "-- portable\nSELECT sum(cast(line AS BIGINT)) AS answer FROM input;\n";
const PART2: &str = "\
WITH RECURSIVE target AS (
    SELECT max(cast(line AS BIGINT)) AS t FROM input
),
doubling (n, v) AS (
    SELECT 0, 1
    UNION ALL
    SELECT n + 1, v * 2 FROM doubling, target WHERE v < t
)
SELECT max(n) AS answer FROM doubling;
";

fn aocsql(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("aocsql").unwrap();
    c.arg("-C").arg(dir).arg("--no-history").env_remove("AOC_SESSION").env("NO_COLOR", "1");
    c
}

fn workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    aocsql(d).arg("init").assert().success();
    aocsql(d).args(["new", "2015", "1", "--no-fetch"]).assert().success();
    let sol = d.join("solutions/2015/01");
    std::fs::write(sol.join("part1.sql"), PART1).unwrap();
    std::fs::write(sol.join("part2.sql"), PART2).unwrap();
    std::fs::write(sol.join("day.toml"), "title = \"Fixture\"\nengines = [\"duckdb\", \"sqlite\"]\n").unwrap();
    let data = d.join("inputs/2015/01");
    std::fs::write(data.join("input.txt"), INPUT).unwrap();
    std::fs::write(data.join("examples/1.txt"), EXAMPLE).unwrap();
    std::fs::write(
        data.join("meta.toml"),
        "[answers]\npart1 = \"120\"\npart2 = \"7\"\n\n[[example]]\nfile = \"examples/1.txt\"\npart1 = \"8\"\npart2 = \"3\"\n",
    )
    .unwrap();
    dir
}

fn postgres_enabled() -> bool {
    std::env::var("AOCSQL_TEST_POSTGRES").is_ok_and(|v| v == "1") || std::env::var("DATABASE_URL").is_ok()
}

#[test]
fn init_creates_workspace_files() {
    let ws = workspace();
    for f in ["aoc.toml", ".gitignore", "lib/duckdb/00_core.sql", "lib/sqlite/00_core.sql", "templates/part.sql"] {
        assert!(ws.path().join(f).is_file(), "{f} missing");
    }
}

#[test]
fn run_verifies_known_answers() {
    let ws = workspace();
    aocsql(ws.path())
        .args(["run", "2015", "1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("120").and(predicate::str::contains("verified")));
    aocsql(ws.path())
        .args(["run", "2015", "1", "-x", "1", "-e", "sqlite"])
        .assert()
        .success()
        .stdout(predicate::str::contains("8"));
}

#[test]
fn test_passes_on_declared_engines() {
    let ws = workspace();
    aocsql(ws.path())
        .args(["test", "2015", "1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("8 passed · 0 failed"));
}

#[test]
fn test_fails_and_reports_wrong_answers() {
    let ws = workspace();
    std::fs::write(ws.path().join("solutions/2015/01/part1.sql"), "SELECT 41 AS answer;").unwrap();
    aocsql(ws.path())
        .args(["test", "2015", "1", "-e", "duckdb"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("expected 120, got 41"));
}

#[test]
fn errors_point_at_file_and_line() {
    let ws = workspace();
    std::fs::write(ws.path().join("solutions/2015/01/part1.sql"), "-- comment\n\nSELECT nope FROM input;").unwrap();
    aocsql(ws.path()).args(["run", "2015", "1", "-p", "1"]).assert().stdout(predicate::str::contains("part1.sql:3"));
}

#[test]
fn paranoid_catches_order_dependence() {
    let ws = workspace();
    std::fs::write(ws.path().join("inputs/2015/01/input.txt"), "1\n2\n3\n4\n5\n6\n7\n8\n9\n").unwrap();
    std::fs::write(ws.path().join("solutions/2015/01/part1.sql"), "SELECT string_agg(line, ',') AS answer FROM input;")
        .unwrap();
    std::fs::remove_file(ws.path().join("solutions/2015/01/part2.sql")).unwrap();
    std::fs::write(ws.path().join("inputs/2015/01/meta.toml"), "").unwrap();
    aocsql(ws.path())
        .args(["test", "2015", "1", "-e", "duckdb", "--paranoid"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("depends on row order"));
}

#[test]
fn inspect_shows_every_cte() {
    let ws = workspace();
    aocsql(ws.path()).args(["inspect", "2015", "1", "-p", "2"]).assert().success().stdout(
        predicate::str::contains("target")
            .and(predicate::str::contains("doubling"))
            .and(predicate::str::contains("recursive")),
    );
}

#[test]
fn stepper_matches_engine_semantics_on_every_engine() {
    let ws = workspace();
    let mut engines = vec!["duckdb", "sqlite"];
    if postgres_enabled() {
        engines.push("postgres");
    }
    for e in engines {
        // 1 → 128 takes 7 doublings: iterations 0..=7, one row each, 8 rows total.
        aocsql(ws.path())
            .args(["inspect", "2015", "1", "-p", "2", "--steps", "doubling", "--sample", "0", "-e", e])
            .assert()
            .success()
            .stdout(predicate::str::contains("converged doubling · 8 iterations · 8 rows total"));
    }
}

#[test]
fn query_and_grid() {
    let ws = workspace();
    aocsql(ws.path())
        .args(["query", "2015", "1", "SELECT 0 AS r, 0 AS c, '#' AS ch UNION ALL SELECT 1, 2, '@'", "--grid"])
        .assert()
        .success()
        .stdout(predicate::str::contains("#..\n..@"));
}

#[test]
fn helper_library_is_consistent_across_engines() {
    let ws = workspace();
    std::fs::write(ws.path().join("inputs/2015/01/input.txt"), "ab\ncd\n\nef\n").unwrap();
    for e in ["duckdb", "sqlite"] {
        aocsql(ws.path())
            .args([
                "query",
                "2015",
                "1",
                "-e",
                e,
                "SELECT count(*) AS n, max(block) AS b, pmod(-7, 5) AS m FROM grid, block_lines WHERE grid.r = 0",
            ])
            .assert()
            .success()
            .stdout(
                predicate::str::contains("6").and(predicate::str::contains("2")).and(predicate::str::contains("3")),
            );
    }
}

#[test]
fn export_sql_is_self_contained() {
    let ws = workspace();
    aocsql(ws.path()).args(["export", "2015", "1", "-p", "2", "--with-input"]).assert().success().stdout(
        predicate::str::contains("INSERT INTO input VALUES").and(predicate::str::contains("WITH RECURSIVE target")),
    );
}

#[test]
fn export_html_embeds_pinned_wasm() {
    let ws = workspace();
    let out = ws.path().join("out.html");
    aocsql(ws.path()).args(["export", "2015", "1", "--html", "-o"]).arg(&out).assert().success();
    let html = std::fs::read_to_string(out).unwrap();
    assert!(html.contains(&format!("duckdb-wasm@{}", aocsql_core_wasm())));
    assert!(html.contains("WITH RECURSIVE target"));
}

fn aocsql_core_wasm() -> &'static str {
    "1.33.1-dev57.0"
}

#[test]
fn commit_records_provenance_and_ledger_reads_it() {
    let ws = workspace();
    let d = ws.path();
    let git = |args: &[&str]| {
        let s = std::process::Command::new("git").args(args).current_dir(d).output().unwrap();
        assert!(s.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&s.stderr));
        String::from_utf8_lossy(&s.stdout).into_owned()
    };
    git(&["config", "user.name", "test"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["commit", "--allow-empty", "-q", "-m", "init"]);
    aocsql(d).args(["commit", "2015", "1"]).assert().success().stdout(predicate::str::contains("verified"));
    let log = git(&["log", "-1", "--format=%B"]);
    assert!(log.contains("Aocsql-Day: 2015/01"));
    assert!(!log.contains("\n7\n"), "answer must not appear in clear");
    aocsql(d).arg("ledger").assert().success().stdout(predicate::str::contains("2015/01"));

    // A wrong solution must not be committed.
    std::fs::write(d.join("solutions/2015/01/part1.sql"), "SELECT 1 AS answer;").unwrap();
    aocsql(d)
        .args(["commit", "2015", "1", "-p", "1"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("not committing"));
}

#[test]
fn bisect_skips_when_nothing_to_run() {
    let ws = workspace();
    std::fs::remove_file(ws.path().join("solutions/2015/01/part1.sql")).unwrap();
    std::fs::remove_file(ws.path().join("solutions/2015/01/part2.sql")).unwrap();
    aocsql(ws.path()).args(["test", "2015", "1", "--bisect", "-q"]).assert().code(125);
}

#[test]
fn external_engine_via_cli() {
    // Any CLI that reads SQL on stdin works; use sqlite3 if it is installed.
    if std::process::Command::new("sqlite3").arg("--version").output().is_err() {
        return;
    }
    let ws = workspace();
    let cfg = ws.path().join("aoc.toml");
    let mut text = std::fs::read_to_string(&cfg).unwrap();
    text.push_str("\n[engines.sqlite3cli]\ncommand = [\"sqlite3\", \"-batch\"]\nseparator = \"|\"\n");
    std::fs::write(&cfg, text).unwrap();
    aocsql(ws.path())
        .args(["run", "2015", "1", "-p", "1", "-e", "sqlite3cli"])
        .assert()
        .success()
        .stdout(predicate::str::contains("120"));
}

#[test]
fn postgres_when_enabled() {
    if !postgres_enabled() {
        return;
    }
    let ws = workspace();
    aocsql(ws.path()).args(["test", "2015", "1", "-e", "postgres"]).assert().success();
}

#[test]
fn doctor_json_lists_pinned_engines() {
    let ws = workspace();
    aocsql(ws.path()).args(["doctor", "--json", "--skip-postgres"]).assert().success().stdout(
        predicate::str::contains("\"duckdb\": \"DuckDB v").and(predicate::str::contains("\"sqlite\": \"SQLite 3.")),
    );
}

#[test]
fn mcp_server_speaks_json_rpc() {
    let ws = workspace();
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aoc_run","arguments":{"year":2015,"day":1,"part":1}}}"#,
        "\n"
    );
    aocsql(ws.path())
        .arg("mcp")
        .write_stdin(input)
        .assert()
        .success()
        .stdout(predicate::str::contains("\"serverInfo\"").and(predicate::str::contains(r#"\"answer\": \"120\""#)));
}

// ---------------------------------------------------------------- aocsql ui

struct Server(std::process::Child, u16);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn ui_server(ws: &Path) -> Server {
    ui_server_env(ws, &[])
}

fn ui_server_env(ws: &Path, envs: &[(&str, String)]) -> Server {
    use std::io::BufRead;
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("aocsql"))
        .arg("-C")
        .arg(ws)
        .args(["--no-history", "ui", "--no-open", "--port", "17878"])
        .env("NO_COLOR", "1")
        .env_remove("AOC_SESSION")
        .envs(envs.iter().map(|(k, v)| (*k, v.as_str())))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port = line.split("127.0.0.1:").nth(1).and_then(|r| r.split('/').next()).unwrap().parse().unwrap();
    Server(child, port)
}

fn http(port: u16, method: &str, path: &str, host: &str, token: Option<&str>, body: &str) -> (u16, String) {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let auth = token.map(|t| format!("X-Aocsql-Token: {t}\r\n")).unwrap_or_default();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let out = String::from_utf8_lossy(&raw).into_owned();
    let status = out.split(' ').nth(1).unwrap().parse().unwrap();
    (status, out.split_once("\r\n\r\n").map(|x| x.1.to_string()).unwrap_or_default())
}

#[test]
fn ui_server_is_local_token_guarded_and_runs_unsaved_sql() {
    let ws = workspace();
    let srv = ui_server(ws.path());
    let host = format!("127.0.0.1:{}", srv.1);

    let (status, page) = http(srv.1, "GET", "/", &host, None, "");
    assert_eq!(status, 200);
    let token = page.split("const TOKEN = \"").nth(1).unwrap().split('"').next().unwrap().to_string();
    assert_eq!(token.len(), 32, "token is injected into the page");

    // No token, wrong token, foreign Host (DNS rebinding): refused.
    assert_eq!(http(srv.1, "GET", "/api/meta", &host, None, "").0, 401);
    assert_eq!(http(srv.1, "GET", "/api/meta", &host, Some("nope"), "").0, 401);
    assert_eq!(http(srv.1, "GET", "/", "evil.example:80", None, "").0, 403);

    let (_, meta) = http(srv.1, "GET", "/api/meta", &host, Some(&token), "");
    assert!(meta.contains(r#""capabilities":["run","test","inspect","steps","explain","grid"]"#), "{meta}");

    // The editor buffer is run without touching the file on disk.
    let req = r#"{"year":2015,"day":1,"part":1,"engine":"sqlite","input":"input","sql":"SELECT 41 AS answer;"}"#;
    let (_, run) = http(srv.1, "POST", "/api/run", &host, Some(&token), req);
    assert!(
        run.contains(r#""answer":"41""#) && run.contains(r#""verdict":"fail""#) && run.contains(r#""expected":"120""#),
        "{run}"
    );
    assert_eq!(std::fs::read_to_string(ws.path().join("solutions/2015/01/part1.sql")).unwrap(), PART1);

    let req = r#"{"year":2015,"day":1,"part":2,"input":"input","cte":"doubling"}"#;
    let (_, steps) = http(srv.1, "POST", "/api/steps", &host, Some(&token), req);
    assert!(steps.contains(r#""total_rows":8"#) && steps.contains(r#""converged":true"#), "{steps}");

    // Writes are limited to the day's SQL files.
    let req = r#"{"year":2015,"day":1,"name":"../../aoc.toml","content":"x"}"#;
    let (_, save) = http(srv.1, "POST", "/api/save", &host, Some(&token), req);
    assert!(save.contains("refusing"), "{save}");
}

// ---------------------------------------------------------------- adventofcode.com (mocked)

const MOCK_TOKEN: &str = "abababababababababababababababababababababababababababababababababababababababababababababababababababababababababababababababab";

/// A stand-in for adventofcode.com: account page, input, puzzle (part 2 after part 1), answers.
fn aoc_mock() -> (u16, std::thread::JoinHandle<()>) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let handle = std::thread::spawn(move || {
        let mut solved = std::collections::HashSet::new();
        for mut req in server.incoming_requests() {
            let authed = req.headers().iter().any(|h| h.field.equiv("Cookie") && h.value.as_str().contains(MOCK_TOKEN));
            let url = req.url().to_string();
            let account_page = url.len() == 5 && url[1..].bytes().all(|c| c.is_ascii_digit());
            let body = if account_page {
                if authed {
                    r#"<div class="user">mock-elf <span class="star-count">0*</span></div>"#
                } else {
                    "[Log In]"
                }
                .to_string()
            } else if !authed {
                let _ = req.respond(tiny_http::Response::from_string("log in").with_status_code(400));
                continue;
            } else if url == "/2015/day/1/input" {
                INPUT.to_string()
            } else if url == "/2015/day/1" && req.method() == &tiny_http::Method::Get {
                let mut page = r#"<main><article class="day-desc"><h2>--- Day 1: Sum Fun ---</h2><pre><code>1
2
5
</code></pre><p>The sum is <code><em>8</em></code>.</p></article>"#
                    .to_string();
                if solved.contains("1") {
                    page += r#"<p>Your puzzle answer was <code>120</code>.</p><article class="day-desc"><h2>--- Part Two ---</h2><p>It takes <code><em>3</em></code>.</p></article>"#;
                }
                page + "</main>"
            } else if url == "/2015/day/1/answer" {
                let mut form = String::new();
                std::io::Read::read_to_string(req.as_reader(), &mut form).unwrap();
                let level = if form.contains("level=1") { "1" } else { "2" };
                let right =
                    (level == "1" && form.contains("answer=120")) || (level == "2" && form.contains("answer=7"));
                if right {
                    solved.insert(level);
                    "<main><article><p>That's the right answer! You are one gold star closer.</p></article></main>"
                        .to_string()
                } else {
                    "<main><article><p>That's not the right answer; your answer is too low.  Please wait one minute before trying again.</p></article></main>".to_string()
                }
            } else {
                let _ = req.respond(tiny_http::Response::from_string("nope").with_status_code(404));
                continue;
            };
            let _ = req.respond(tiny_http::Response::from_string(body));
        }
    });
    (port, handle)
}

fn bare_workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    aocsql(dir.path()).arg("init").assert().success();
    dir
}

/// Environment for running against the mock: its own config dir, and browser profiles read
/// from `<xdg>/browsers` (a fixture), never from the real home directory.
fn mock_env(port: u16, xdg: &Path) -> Vec<(&'static str, String)> {
    vec![
        ("AOCSQL_AOC_BASE", format!("http://127.0.0.1:{port}")),
        ("AOCSQL_AOC_MIN_GAP_MS", "0".into()),
        ("XDG_CONFIG_HOME", xdg.display().to_string()),
        ("AOCSQL_BROWSER_HOME", xdg.join("browsers").display().to_string()),
    ]
}

/// A Firefox profile under the fixture home holding adventofcode.com `session` cookies.
fn firefox_profile(xdg: &Path, profile: &str, sessions: &[&str]) {
    let root = if cfg!(target_os = "macos") {
        "Library/Application Support/Firefox/Profiles"
    } else if cfg!(windows) {
        "AppData/Roaming/Mozilla/Firefox/Profiles"
    } else {
        ".mozilla/firefox"
    };
    let dir = xdg.join("browsers").join(root).join(profile);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("cookies.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS moz_cookies (id INTEGER PRIMARY KEY, name TEXT, value TEXT, host TEXT, expiry INTEGER)",
    )
    .unwrap();
    for (i, token) in sessions.iter().enumerate() {
        db.execute(
            "INSERT INTO moz_cookies (name, value, host, expiry) VALUES ('session', ?1, '.adventofcode.com', ?2)",
            rusqlite::params![token, 4_000_000_000i64 - i as i64],
        )
        .unwrap();
    }
}

#[test]
fn login_uses_the_browser_sign_in_and_skips_stale_sessions() {
    let (port, _mock) = aoc_mock();
    let xdg = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap(); // no workspace needed
    let env = mock_env(port, xdg.path());
    let login = || {
        let mut c = assert_cmd::Command::cargo_bin("aocsql").unwrap();
        c.current_dir(elsewhere.path()).env("NO_COLOR", "1").env_remove("AOC_SESSION");
        c.envs(env.iter().map(|(k, v)| (*k, v.as_str()))).arg("login");
        c
    };
    login().assert().failure().stdout(predicate::str::contains("no sign-in found"));

    // An expired session (newest) and the live one: the live one is chosen.
    let stale = "cd".repeat(64);
    firefox_profile(xdg.path(), "x1.default-release", &[&stale, MOCK_TOKEN]);
    login().assert().success().stdout(predicate::str::contains("signed in").and(predicate::str::contains("mock-elf")));
    let stored = xdg.path().join("aocsql/session");
    assert_eq!(std::fs::read_to_string(&stored).unwrap(), MOCK_TOKEN);

    let mut out = assert_cmd::Command::cargo_bin("aocsql").unwrap();
    out.current_dir(elsewhere.path()).envs(env.iter().map(|(k, v)| (*k, v.as_str()))).arg("logout");
    out.assert().success();
    assert!(!stored.exists());
}

/// A stand-in browser: a script that "logs in" by putting a cookie database in the profile
/// it is given, then stays open until it is told to quit.
#[cfg(unix)]
fn login_browser(dir: &Path, cookies: Option<&Path>) -> String {
    use std::os::unix::fs::PermissionsExt;
    let d = dir.display();
    let log_in = cookies.map(|c| format!("cp '{}' \"$3/cookies.sqlite\"", c.display())).unwrap_or_default();
    let program = dir.join("fake-browser");
    let script = format!(
        "#!/bin/sh\necho \"$3\" > '{d}/profile-path'\necho \"$4\" > '{d}/url'\n{log_in}\n\
         trap 'echo > \"{d}/quit\"; exit' TERM\nwhile :; do sleep 0.1; done\n"
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program.display().to_string()
}

#[cfg(unix)]
#[test]
fn login_window_signs_in_and_leaves_nothing_behind() {
    let (port, _mock) = aoc_mock();
    let xdg = tempfile::tempdir().unwrap();
    firefox_profile(xdg.path(), "fixture", &[MOCK_TOKEN]);
    let find = |name: &str| {
        let root = xdg.path().join("browsers");
        let mut dirs = vec![root];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.file_name() == name {
                    return e.path();
                }
                if e.path().is_dir() {
                    dirs.push(e.path());
                }
            }
        }
        panic!("no {name}");
    };
    let read = |f: &str| std::fs::read_to_string(xdg.path().join(f)).unwrap().trim().to_string();
    let mut env = mock_env(port, xdg.path());
    env.push(("AOCSQL_LOGIN_BROWSER", login_browser(xdg.path(), Some(&find("cookies.sqlite")))));

    let mut c = assert_cmd::Command::cargo_bin("aocsql").unwrap();
    c.current_dir(xdg.path()).env("NO_COLOR", "1").env_remove("AOC_SESSION");
    c.envs(env.iter().map(|(k, v)| (*k, v.as_str()))).args(["login", "--window"]);
    c.assert().success().stdout(predicate::str::contains("mock-elf").and(predicate::str::contains(MOCK_TOKEN).not()));
    assert_eq!(read("aocsql/session"), MOCK_TOKEN);
    assert_eq!(read("url"), format!("http://127.0.0.1:{port}/auth/login"));
    assert!(xdg.path().join("quit").exists(), "the window was closed");
    assert!(!Path::new(&read("profile-path")).exists(), "the profile was deleted");
}

#[cfg(unix)]
#[test]
fn ui_login_window_can_be_cancelled_and_dies_with_the_server() {
    let wait_for = |what: &str, done: &dyn Fn() -> bool| {
        let t = std::time::Instant::now();
        while !done() {
            assert!(t.elapsed() < std::time::Duration::from_secs(15), "timed out: {what}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    let (port, _mock) = aoc_mock();
    let ws = bare_workspace();
    let xdg = tempfile::tempdir().unwrap();
    let mut env = mock_env(port, xdg.path());
    env.push(("AOCSQL_LOGIN_BROWSER", login_browser(xdg.path(), None)));
    let srv = ui_server_env(ws.path(), &env);
    let port = srv.1;
    let host = format!("127.0.0.1:{port}");
    let (_, page) = http(port, "GET", "/", &host, None, "");
    let token = page.split("const TOKEN = \"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let call = |path: &str| http(port, "POST", path, &host, Some(&token), "{}").1;
    assert!(call("/api/aoc/status").contains(r#""login_window":"Firefox""#));

    let opened = xdg.path().join("profile-path");
    let profile = || std::path::PathBuf::from(std::fs::read_to_string(&opened).unwrap().trim());
    let is_open = || std::fs::read_to_string(&opened).is_ok_and(|p| p.ends_with('\n'));
    std::thread::scope(|s| {
        let window = s.spawn(|| call("/api/aoc/window"));
        wait_for("the window to open", &is_open);
        // The rest of the UI keeps working while the window waits for a person.
        assert!(call("/api/aoc/import").contains(r#""found":false"#));
        call("/api/aoc/window/cancel");
        let r = window.join().unwrap();
        assert!(r.contains(r#""signed_in":false"#) && r.contains("cancelled"), "{r}");
    });
    assert!(!profile().exists());

    // Killing the server outright must not leave a logged-in browser or its profile around.
    std::fs::remove_file(&opened).unwrap();
    let _ = std::fs::remove_file(xdg.path().join("quit"));
    let body = format!(
        "POST /api/aoc/window HTTP/1.1\r\nHost: {host}\r\nX-Aocsql-Token: {token}\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    let mut conn = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    std::io::Write::write_all(&mut conn, body.as_bytes()).unwrap();
    wait_for("the second window to open", &is_open);
    drop(srv);
    wait_for("the browser to quit", &|| xdg.path().join("quit").exists());
    wait_for("the profile to be deleted", &|| !profile().exists());
}

#[test]
fn cli_fetches_and_submits_through_the_shared_flow() {
    let (port, _mock) = aoc_mock();
    let ws = bare_workspace();
    let xdg = tempfile::tempdir().unwrap();
    let env = mock_env(port, xdg.path());
    let run = |args: &[&str]| {
        let mut c = aocsql(ws.path());
        c.envs(env.iter().map(|(k, v)| (*k, v.as_str()))).env("AOC_SESSION", MOCK_TOKEN).args(args);
        c
    };
    run(&["new", "2015", "1"]).assert().success().stdout(predicate::str::contains("4 lines"));
    let data = ws.path().join("inputs/2015/01");
    assert_eq!(std::fs::read_to_string(data.join("input.txt")).unwrap().trim_end(), INPUT.trim_end());
    assert!(std::fs::read_to_string(ws.path().join("solutions/2015/01/day.toml")).unwrap().contains("Sum Fun"));
    assert!(std::fs::read_to_string(data.join("meta.toml")).unwrap().contains(r#"part1 = "8""#));

    std::fs::write(ws.path().join("solutions/2015/01/part1.sql"), PART1).unwrap();
    run(&["submit", "2015", "1", "-p", "1"]).assert().success().stdout(predicate::str::contains("correct"));
    let meta = std::fs::read_to_string(data.join("meta.toml")).unwrap();
    assert!(meta.contains(r#"part1 = "120""#), "{meta}");
    // Part 2's example arrived with the refreshed page.
    assert!(meta.contains(r#"part2 = "3""#), "{meta}");
}

#[test]
fn ui_connects_starts_and_submits_with_guard() {
    let (port, _mock) = aoc_mock();
    let ws = bare_workspace();
    let xdg = tempfile::tempdir().unwrap();
    let srv = ui_server_env(ws.path(), &mock_env(port, xdg.path()));
    let host = format!("127.0.0.1:{}", srv.1);
    let (_, page) = http(srv.1, "GET", "/", &host, None, "");
    let token = page.split("const TOKEN = \"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let call = |path: &str, body: &str| http(srv.1, "POST", path, &host, Some(&token), body).1;

    assert!(call("/api/aoc/status", "{}").contains(r#""session":null"#));
    let wrong = format!(r#"{{"session":"{}"}}"#, "cd".repeat(64));
    assert!(call("/api/aoc/connect", &wrong).contains("did not accept"));
    let r = call("/api/aoc/connect", &format!(r#"{{"session":"session={MOCK_TOKEN}"}}"#));
    assert!(r.contains(r#""user":"mock-elf""#), "{r}");
    let stored = xdg.path().join("aocsql/session");
    assert_eq!(std::fs::read_to_string(&stored).unwrap(), MOCK_TOKEN);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&stored).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let status = call("/api/aoc/status", "{}");
    assert!(
        status.contains(r#""session":"file""#) && status.contains("mock-elf") && !status.contains(MOCK_TOKEN),
        "{status}"
    );

    let r = call("/api/aoc/start", r#"{"year":2015,"day":1}"#);
    assert!(r.contains(r#""fetched":true"#) && r.contains(r#""input_lines":4"#), "{r}");
    let cal = call("/api/calendar?year=2015", "");
    assert!(cal.contains(r#""title":"Sum Fun""#) && cal.contains(r#""has_input":true"#), "{cal}");
    let puzzle = call("/api/puzzle", r#"{"year":2015,"day":1}"#);
    assert!(puzzle.contains("Sum Fun"), "{puzzle}");

    let submit =
        |answer: &str| call("/api/aoc/submit", &format!(r#"{{"year":2015,"day":1,"part":1,"answer":"{answer}"}}"#));
    assert!(submit("119").contains(r#""status":"incorrect""#));
    assert!(submit("119").contains(r#""status":"blocked""#), "an answer AoC rejected is never resent");
    assert!(submit("100").contains(r#""status":"blocked""#), "below a known too-low answer");
    assert!(submit("120").contains(r#""status":"correct""#));
    assert!(submit("120").contains(r#""status":"known""#));

    let r = call("/api/aoc/logout", "{}");
    assert!(r.contains(r#""removed":true"#) && !stored.exists(), "{r}");

    // Signing in from the browser: nothing there yet, then a profile with the session.
    let r = call("/api/aoc/import", "{}");
    assert!(r.contains(r#""found":false"#), "{r}");
    firefox_profile(xdg.path(), "abc.default", &[MOCK_TOKEN]);
    let r = call("/api/aoc/import", "{}");
    assert!(r.contains(r#""found":true"#) && r.contains(r#""browser":"Firefox""#) && r.contains("mock-elf"), "{r}");
    assert!(!r.contains(MOCK_TOKEN), "the token never goes back to the page");
    assert_eq!(std::fs::read_to_string(&stored).unwrap(), MOCK_TOKEN);
}

#[test]
fn starter_parts_are_not_started_and_examples_can_be_managed() {
    let ws = bare_workspace();
    let d = ws.path();
    aocsql(d).args(["new", "2024", "3", "--no-fetch"]).assert().success();

    // CLI: add an example from stdin, then correct it.
    aocsql(d)
        .args(["example", "add", "2024", "3", "--part1", "6"])
        .write_stdin("1\n2\n3\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("added example 1"));
    aocsql(d)
        .args(["example", "set", "2024", "3", "-x", "1", "--part2", "3"])
        .assert()
        .success()
        .stdout(predicate::str::contains("part 1 6").and(predicate::str::contains("part 2 3")));
    // Untouched parts are "not started", which is not a failure.
    aocsql(d)
        .args(["test", "2024", "3"])
        .assert()
        .success()
        .stdout(predicate::str::contains("not started").and(predicate::str::contains("2 parts not started")));

    // UI: the same, through the server.
    let xdg = tempfile::tempdir().unwrap();
    let srv = ui_server_env(d, &[("XDG_CONFIG_HOME", xdg.path().display().to_string())]);
    let host = format!("127.0.0.1:{}", srv.1);
    let (_, page) = http(srv.1, "GET", "/", &host, None, "");
    let token = page.split("const TOKEN = \"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let call = |path: &str, body: &str| http(srv.1, "POST", path, &host, Some(&token), body).1;
    let day = r#""year":2024,"day":3"#;

    let t = call("/api/test", &format!("{{{day}}}"));
    assert!(t.contains(r#""verdict":"todo""#) && !t.contains(r#""verdict":"fail""#), "{t}");
    assert!(call("/api/day", &format!("{{{day}}}")).contains(r#""starter":[true,true]"#));

    let sum = "SELECT sum(line::INTEGER) AS answer FROM input;\n";
    std::fs::write(d.join("solutions/2024/03/part1.sql"), sum).unwrap();
    let t = call("/api/test", &format!("{{{day}}}"));
    assert!(t.contains(r#""answer":"6""#) && t.contains(r#""verdict":"pass""#), "{t}");

    let r = call("/api/example/save", &format!(r#"{{{day},"input":"4\n5\n","part1":"9"}}"#));
    assert!(r.contains(r#""n":2"#), "{r}");
    assert!(call("/api/example/save", &format!(r#"{{{day},"input":"  ","part1":"1"}}"#)).contains("empty"));
    let r = call("/api/example/save", &format!(r#"{{{day},"n":2,"part1":"10"}}"#));
    assert!(r.contains(r#""ok":true"#), "{r}");
    let t = call("/api/test", &format!("{{{day}}}"));
    assert!(t.contains(r#""expected":"10""#) && t.contains(r#""verdict":"fail""#), "{t}");
    assert!(call("/api/example/delete", &format!(r#"{{{day},"n":2}}"#)).contains(r#""ok":true"#));
    assert!(!d.join("inputs/2024/03/examples/2.txt").exists());
    let ex = call("/api/examples", &format!("{{{day}}}"));
    assert!(ex.contains(r#""n":1"#) && !ex.contains(r#""n":2"#), "{ex}");

    let r = call("/api/day/engines", &format!(r#"{{{day},"engines":["duckdb","sqlite"]}}"#));
    assert!(r.contains(r#""engines":["duckdb","sqlite"]"#), "{r}");
    assert!(call("/api/day/engines", &format!(r#"{{{day},"engines":[]}}"#)).contains("at least one"));

    // The theme choice is kept in the config dir, so it survives a new port or browser.
    assert!(call("/api/prefs", r#"{"theme":"../x"}"#).contains("not a theme"));
    assert!(call("/api/prefs", r#"{"theme":"gruvbox"}"#).contains(r#""ok":true"#));
    assert!(std::fs::read_to_string(xdg.path().join("aocsql/ui.json")).unwrap().contains("gruvbox"));
    assert!(call("/api/meta", "{}").contains(r#""theme":"gruvbox""#));
}

#[test]
fn notes_live_beside_the_solution_and_agents_can_add_to_them() {
    let ws = workspace();
    let d = ws.path();
    let public = d.join("solutions/2015/01/notes.md");
    let private = d.join("inputs/2015/01/notes.md");

    // CLI: add under a section; the template's other sections stay.
    aocsql(d)
        .args(["notes", "2015", "1", "--add", "- a running sum is a window function", "--section", "SQL techniques"])
        .assert()
        .success();
    let t = std::fs::read_to_string(&public).unwrap();
    assert!(t.starts_with("# 2015 day 1: Fixture\n"), "{t}");
    assert!(t.contains("## SQL techniques\n\n- a running sum is a window function\n\n## Pitfalls"), "{t}");
    aocsql(d)
        .args(["notes", "2015", "1", "--print"])
        .assert()
        .success()
        .stdout(predicate::str::contains("window function"));
    // An editor that changes nothing leaves no file behind.
    aocsql(d).args(["notes", "2015", "1", "--private"]).env("EDITOR", "true").assert().success();
    assert!(!private.exists());

    // UI
    let srv = ui_server(d);
    let host = format!("127.0.0.1:{}", srv.1);
    let (_, page) = http(srv.1, "GET", "/", &host, None, "");
    let token = page.split("const TOKEN = \"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let call = |path: &str, body: &str| http(srv.1, "POST", path, &host, Some(&token), body).1;
    let n = call("/api/notes", r#"{"year":2015,"day":1}"#);
    assert!(n.contains("window function") && n.contains(r#""path":"inputs/2015/01/notes.md""#), "{n}");
    let r = call("/api/notes/save", r#"{"year":2015,"day":1,"which":"private","content":"quotes the puzzle"}"#);
    assert!(r.contains(r#""exists":true"#), "{r}");
    assert_eq!(std::fs::read_to_string(&private).unwrap(), "quotes the puzzle\n");
    assert!(
        call("/api/notes/save", r#"{"year":2015,"day":1,"which":"elsewhere","content":"x"}"#)
            .contains("public or private")
    );
    call("/api/notes/save", r#"{"year":2015,"day":1,"which":"private","content":""}"#);
    assert!(!private.exists());
    drop(srv);

    // MCP
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aoc_notes_write","arguments":{"year":2015,"day":1,"section":"Pitfalls","text":"- parentheses past the end"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"aoc_notes_read","arguments":{"year":2015,"day":1}}}"#,
        "\n"
    );
    aocsql(d).arg("mcp").write_stdin(input).assert().success().stdout(
        predicate::str::contains("saved solutions/2015/01/notes.md")
            .and(predicate::str::contains("parentheses past the end")),
    );
    assert!(std::fs::read_to_string(&public).unwrap().contains("## Pitfalls\n\n- parentheses past the end"));
}

#[test]
fn techniques_are_detected_tagged_and_indexed() {
    let ws = workspace();
    let d = ws.path();
    aocsql(d)
        .args(["tag", "simulation", "My-Trick", "-d", "2015/1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("tags [simulation, my-trick]").and(predicate::str::contains("recursive-cte")));
    assert!(
        std::fs::read_to_string(d.join("solutions/2015/01/day.toml"))
            .unwrap()
            .contains(r#"tags = ["simulation", "my-trick"]"#)
    );
    aocsql(d).args(["tag", "bad tag", "-d", "2015/1"]).assert().failure().stderr(predicate::str::contains("not a tag"));
    aocsql(d).args(["tag", "my-trick", "--remove", "-d", "2015/1"]).assert().success();
    aocsql(d)
        .args(["techniques"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Recursive CTE").and(predicate::str::contains("2015/01*")));
    aocsql(d).args(["techniques", "--write"]).assert().success();
    let md = std::fs::read_to_string(d.join("TECHNIQUES.md")).unwrap();
    assert!(md.contains("| **Recursive CTE** |") && md.contains("| **Simulation** |"), "{md}");

    let srv = ui_server(d);
    let host = format!("127.0.0.1:{}", srv.1);
    let (_, page) = http(srv.1, "GET", "/", &host, None, "");
    let token = page.split("const TOKEN = \"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let call = |path: &str, body: &str| http(srv.1, "POST", path, &host, Some(&token), body).1;
    let t = call("/api/techniques", r#"{"year":2015,"day":1}"#);
    assert!(t.contains(r#""day":{"detected":["recursive-cte"],"tags":["simulation"]}"#), "{t}");
    let r = call("/api/day/tags", r#"{"year":2015,"day":1,"tags":["simulation","bfs"]}"#);
    assert!(r.contains(r#""tags":["simulation","bfs"]"#), "{r}");
    assert!(call("/api/day/tags", r#"{"year":2015,"day":1,"tags":["<x>"]}"#).contains("not a tag"));
}
