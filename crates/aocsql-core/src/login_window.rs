//! Sign in through a browser window aocsql opens itself, for when no browser on this machine
//! has an adventofcode.com session aocsql can read.
//!
//! The window is the user's own Chrome (or Brave, Edge, Vivaldi, Chromium, Firefox) with a
//! throwaway profile, at adventofcode.com's login page. Once the site has set its `session`
//! cookie, aocsql closes the window, reads that one cookie and deletes the profile, and with
//! it whatever GitHub, Google or Reddit login was typed there. No password passes through
//! aocsql, and no Keychain or Full Disk Access prompt is involved: the profile is ours.
//!
//! * The browser the user logs in with is an ordinary one, not a remote-controlled one.
//! * Firefox keeps cookies in plain SQLite, so the value is read straight from the profile.
//! * Chromium encrypts values in a format that changes between versions. Seeing that the
//!   cookie *exists* needs no key, so that is all the profile is read for; then the same
//!   profile is opened once more without a window, and the browser is asked for the cookie
//!   over its DevTools pipe (inherited file descriptors, so no port other programs could use).
//! * A small `sh` supervisor owns the window. If aocsql ends for any reason, its stdin
//!   closes, and it quits the browser and deletes the profile.

use crate::browser::{Kind, PrivateDir, Value, chromium, list_profiles, read_rows};
use anyhow::{Context, Result, bail};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(700);
/// A browser needs a moment to write its cookies and quit.
const QUIT_WITHIN: Duration = Duration::from_secs(12);
const READ_WITHIN: Duration = Duration::from_secs(20);

/// A browser that can open a login window.
pub struct LoginBrowser {
    pub name: &'static str,
    program: PathBuf,
    kind: Kind,
}

pub enum Outcome {
    /// The site set a session cookie; it has not been checked with the site yet.
    Session(String),
    /// The user closed the browser without logging in.
    Closed,
    Cancelled,
    TimedOut,
}

/// The first installed browser that can open a login window, if this machine has a screen.
pub fn find() -> Option<LoginBrowser> {
    if cfg!(target_os = "macos") {
        // Over SSH the window would open on a screen the user is not looking at.
        if std::env::var_os("SSH_CONNECTION").is_some() {
            return None;
        }
    } else if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    installed()
}

#[cfg(target_os = "macos")]
fn installed() -> Option<LoginBrowser> {
    const APPS: &[(&str, &str, bool)] = &[
        ("Chrome", "Google Chrome.app/Contents/MacOS/Google Chrome", true),
        ("Brave", "Brave Browser.app/Contents/MacOS/Brave Browser", true),
        ("Edge", "Microsoft Edge.app/Contents/MacOS/Microsoft Edge", true),
        ("Vivaldi", "Vivaldi.app/Contents/MacOS/Vivaldi", true),
        ("Chromium", "Chromium.app/Contents/MacOS/Chromium", true),
        ("Firefox", "Firefox.app/Contents/MacOS/firefox", false),
    ];
    let mut dirs = vec![PathBuf::from("/Applications")];
    dirs.extend(std::env::home_dir().map(|h| h.join("Applications")));
    APPS.iter().find_map(|&(name, rel, is_chromium)| {
        let program = dirs.iter().map(|d| d.join(rel)).find(|p| p.is_file())?;
        Some(LoginBrowser { name, program, kind: if is_chromium { chromium("", "") } else { Kind::Firefox } })
    })
}

#[cfg(not(target_os = "macos"))]
fn installed() -> Option<LoginBrowser> {
    const COMMANDS: &[(&str, &str, bool)] = &[
        ("Chrome", "google-chrome", true),
        ("Chrome", "google-chrome-stable", true),
        ("Brave", "brave-browser", true),
        ("Edge", "microsoft-edge", true),
        ("Edge", "microsoft-edge-stable", true),
        ("Vivaldi", "vivaldi", true),
        ("Chromium", "chromium", true),
        ("Chromium", "chromium-browser", true),
        ("Firefox", "firefox", false),
    ];
    let path = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).filter(|d| !d.starts_with("/snap")).collect();
    COMMANDS.iter().find_map(|&(name, command, is_chromium)| {
        // A snap sees its own private /tmp, so it could not use our profile. (Ubuntu's
        // /usr/bin/firefox and chromium-browser only start the snap.)
        let snap = command.trim_end_matches("-browser");
        if Path::new("/snap/bin").join(snap).exists() {
            return None;
        }
        let program = dirs.iter().map(|d| d.join(command)).find(|p| p.is_file())?;
        Some(LoginBrowser { name, program, kind: if is_chromium { chromium("", "") } else { Kind::Firefox } })
    })
}

impl LoginBrowser {
    /// A stand-in for a Firefox-like browser (tests).
    pub(crate) fn firefox_at(program: PathBuf) -> LoginBrowser {
        LoginBrowser { name: "Firefox", program, kind: Kind::Firefox }
    }

    /// Open `url` in a throwaway profile and wait until adventofcode.com has signed the user in.
    /// The window and the profile are gone when this returns.
    pub fn wait_for_session(&self, url: &str, timeout: Duration, cancelled: &dyn Fn() -> bool) -> Result<Outcome> {
        let dir = PrivateDir::new("login")?;
        let profile = dir.0.join("profile");
        std::fs::create_dir(&profile)?;
        let mut window = Window::open(&dir.0, &self.program, &self.window_args(&profile, url)?)
            .with_context(|| format!("could not open {}", self.name))?;
        let started = Instant::now();
        loop {
            if cancelled() {
                return Ok(Outcome::Cancelled);
            }
            // Ask this first: a browser that has quit has also written its cookies.
            let closed = window.closed_within(POLL);
            if let Some(value) = self.session_cookie(&dir.0, &profile) {
                let token = match value {
                    Value::Plain(v) => v,
                    Value::Encrypted { .. } => {
                        if !closed {
                            window.quit()?;
                        }
                        self.ask_browser(&profile)?
                    }
                };
                return Ok(Outcome::Session(token));
            }
            if closed {
                return Ok(Outcome::Closed);
            }
            if started.elapsed() > timeout {
                return Ok(Outcome::TimedOut);
            }
        }
    }

    fn window_args(&self, profile: &Path, url: &str) -> Result<Vec<String>> {
        if let Kind::Firefox = self.kind {
            std::fs::write(
                profile.join("user.js"),
                "user_pref(\"browser.aboutwelcome.enabled\", false);\n\
                 user_pref(\"browser.shell.checkDefaultBrowser\", false);\n\
                 user_pref(\"datareporting.policy.dataSubmissionEnabled\", false);\n",
            )?;
            return Ok(vec!["-no-remote".into(), "-profile".into(), profile.display().to_string(), url.into()]);
        }
        let mut args = chromium_args(profile);
        args.extend(["--disable-search-engine-choice-screen".into(), "--new-window".into(), url.into()]);
        Ok(args)
    }

    /// The session row in the profile, if the site has set it. Errors mean "not yet": the
    /// browser may still be creating the database or be in the middle of a write.
    fn session_cookie(&self, dir: &Path, profile: &Path) -> Option<Value> {
        // A Firefox profile holds the database itself, a Chromium one in `Default/`.
        let root = if let Kind::Firefox = self.kind { dir } else { profile };
        let profiles = list_profiles(root, self.kind).ok()?;
        profiles.iter().filter_map(|(_, db)| read_rows(db, self.kind).ok()).flatten().map(|r| r.value).next()
    }

    /// Open the (closed) Chromium profile without a window and ask for the cookie.
    fn ask_browser(&self, profile: &Path) -> Result<String> {
        // `--remote-debugging-pipe` reads commands on fd 3 and answers on fd 4; `sh` puts our
        // pipes there. Messages are JSON, each ended by a NUL byte.
        let mut child = Command::new("/bin/sh")
            .args(["-c", r#"exec "$@" 3<&0 4>&1 </dev/null >/dev/null 2>&1"#, "sh"])
            .arg(&self.program)
            .args(chromium_args(profile))
            .args(["--headless=new", "--remote-debugging-pipe", "about:blank"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("could not start {}", self.name))?;
        let reply = (|| {
            let mut to = child.stdin.take().context("no pipe")?;
            let from = child.stdout.take().context("no pipe")?;
            to.write_all(b"{\"id\":1,\"method\":\"Storage.getCookies\"}\0")?;
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                for message in BufReader::new(from).split(0) {
                    let Ok(message) = message else { break };
                    if tx.send(message).is_err() {
                        break;
                    }
                }
            });
            let deadline = Instant::now() + READ_WITHIN;
            let reply = loop {
                let message = rx
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .map_err(|_| anyhow::anyhow!("{} did not hand over the cookie", self.name))?;
                let v: serde_json::Value = serde_json::from_slice(&message)?;
                if v["id"] == 1 {
                    break v;
                }
            };
            let _ = to.write_all(b"{\"id\":2,\"method\":\"Browser.close\"}\0");
            anyhow::Ok(reply)
        })();
        if reply.is_err() || !wait(&mut child, QUIT_WITHIN) {
            let _ = child.kill();
            let _ = child.wait();
        }
        session_in(&reply?).with_context(|| format!("{} did not hand over the cookie", self.name))
    }
}

/// What both runs on a Chromium profile need. The mock keychain keeps it off the real one:
/// no prompt, and the second run can read what the first one wrote.
fn chromium_args(profile: &Path) -> Vec<String> {
    vec![
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--use-mock-keychain".into(),
        "--password-store=basic".into(),
    ]
}

/// The adventofcode.com session in a `Storage.getCookies` reply.
fn session_in(reply: &serde_json::Value) -> Option<String> {
    reply["result"]["cookies"].as_array()?.iter().find(|c| {
        c["name"] == "session" && c["domain"].as_str().is_some_and(|d| d.trim_start_matches('.') == "adventofcode.com")
    })?["value"]
        .as_str()
        .map(str::to_string)
}

fn wait(child: &mut Child, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return true,
            Ok(None) if Instant::now() >= deadline => return false,
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// `$1` is our private directory, the rest the browser's command line. A line on stdin quits
/// the browser; the end of stdin (aocsql is done, or died) also deletes the directory.
const SUPERVISOR: &str = r#"
trap : INT TERM HUP
dir=$1; shift
exec 3<&0
"$@" </dev/null >/dev/null 2>&1 3<&- &
browser=$!
# If aocsql died, nobody reads our "closed" any more; that must not end us before the cleanup.
trap '' PIPE
(
  read -r _ <&3
  [ -e "$dir/closed" ] && exit
  kill "$browser" 2>/dev/null
  sleep 8
  [ -e "$dir" ] && [ ! -e "$dir/closed" ] && kill -9 "$browser" 2>/dev/null
) >/dev/null 2>&1 &
while kill -0 "$browser" 2>/dev/null; do wait "$browser"; done
: >"$dir/closed"
echo closed
cat <&3 >/dev/null
rm -rf "$dir" || { sleep 1; rm -rf "$dir"; }
"#;

struct Window {
    supervisor: Child,
    stdin: Option<ChildStdin>,
    closed: Receiver<()>,
    is_closed: bool,
}

impl Window {
    fn open(dir: &Path, program: &Path, args: &[String]) -> Result<Window> {
        let mut supervisor = Command::new("/bin/sh")
            .args(["-c", SUPERVISOR, "aocsql-login"])
            .arg(dir)
            .arg(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = supervisor.stdin.take();
        let stdout = supervisor.stdout.take().context("no pipe")?;
        let (tx, closed) = channel();
        std::thread::spawn(move || {
            // "closed", or the end of the stream if the supervisor itself is gone.
            let _ = BufReader::new(stdout).read_line(&mut String::new());
            let _ = tx.send(());
        });
        Ok(Window { supervisor, stdin, closed, is_closed: false })
    }

    /// Wait up to `t` for the browser to quit.
    fn closed_within(&mut self, t: Duration) -> bool {
        if !self.is_closed {
            self.is_closed = !matches!(self.closed.recv_timeout(t), Err(RecvTimeoutError::Timeout));
        }
        self.is_closed
    }

    /// Quit the browser, which makes it write its cookies; the profile stays.
    fn quit(&mut self) -> Result<()> {
        if let Some(stdin) = &mut self.stdin {
            let _ = stdin.write_all(b"quit\n");
        }
        if !self.closed_within(QUIT_WITHIN) {
            bail!("the login window did not close");
        }
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        drop(self.stdin.take());
        if !wait(&mut self.supervisor, QUIT_WITHIN) {
            let _ = self.supervisor.kill();
            let _ = self.supervisor.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, body: &str) -> LoginBrowser {
        let program = dir.join("browser");
        std::fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        LoginBrowser::firefox_at(program)
    }

    /// The profile directory the fake browser was given (its third argument).
    fn used_profile(dir: &Path) -> PathBuf {
        PathBuf::from(std::fs::read_to_string(dir.join("profile-path")).unwrap().trim())
    }

    #[test]
    fn reads_only_the_adventofcode_session() {
        let reply = serde_json::json!({"id": 1, "result": {"cookies": [
            {"name": "session", "domain": ".example.com", "value": "no"},
            {"name": "session", "domain": ".notadventofcode.com", "value": "no"},
            {"name": "other", "domain": ".adventofcode.com", "value": "no"},
            {"name": "session", "domain": ".adventofcode.com", "value": "yes"},
        ]}});
        assert_eq!(session_in(&reply).as_deref(), Some("yes"));
        assert_eq!(session_in(&serde_json::json!({"id": 1, "error": {}})), None);
    }

    #[test]
    fn closing_the_window_ends_the_wait_and_deletes_the_profile() {
        let t = tempfile::tempdir().unwrap();
        let b = script(t.path(), &format!("echo \"$3\" > '{}/profile-path'", t.path().display()));
        let out = b.wait_for_session("http://x/", Duration::from_secs(30), &|| false).unwrap();
        assert!(matches!(out, Outcome::Closed));
        assert!(!used_profile(t.path()).parent().unwrap().exists());
    }

    #[test]
    fn cancelling_and_timing_out_quit_the_browser() {
        for cancel in [true, false] {
            let t = tempfile::tempdir().unwrap();
            let d = t.path().display().to_string();
            let b = script(
                t.path(),
                &format!(
                    "echo \"$3\" > '{d}/profile-path'; trap 'echo quit > \"{d}/quit\"; exit' TERM; while :; do sleep 0.1; done"
                ),
            );
            let opened = t.path().join("profile-path");
            let timeout = if cancel { Duration::from_secs(30) } else { Duration::from_secs(2) };
            let out = b.wait_for_session("http://x/", timeout, &|| cancel && opened.exists()).unwrap();
            assert!(matches!((cancel, out), (true, Outcome::Cancelled) | (false, Outcome::TimedOut)));
            assert!(t.path().join("quit").exists(), "the browser was asked to quit");
            assert!(!used_profile(t.path()).parent().unwrap().exists());
        }
    }

    /// The whole round with the installed Chromium browser against a local stand-in for the
    /// site. Opens a real window for up to a minute: `cargo test -p aocsql-core -- --ignored`.
    #[test]
    #[ignore = "opens a browser window"]
    fn a_real_chromium_hands_over_the_session() {
        let Some(real) = installed().filter(|b| matches!(b.kind, Kind::Chromium { .. })) else { return };
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for conn in server.incoming().flatten() {
                let mut line = String::new();
                let _ = BufReader::new(&conn).read_line(&mut line);
                let _ = (&conn).write_all(
                    b"HTTP/1.1 200 OK\r\nSet-Cookie: session=abc123; Domain=.adventofcode.com; Path=/; Max-Age=99999; HttpOnly\r\n\
                      Content-Type: text/html\r\nContent-Length: 9\r\nConnection: close\r\n\r\nlogged in",
                );
            }
        });
        let t = tempfile::tempdir().unwrap();
        let mut b = script(
            t.path(),
            &format!(
                "exec '{}' --host-resolver-rules='MAP adventofcode.com 127.0.0.1:{port}' \"$@\"",
                real.program.display()
            ),
        );
        b.kind = real.kind;
        let out = b.wait_for_session("http://adventofcode.com/", Duration::from_secs(60), &|| false).unwrap();
        assert!(matches!(out, Outcome::Session(s) if s == "abc123"));
    }
}
