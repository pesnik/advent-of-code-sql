//! Find your adventofcode.com session in a local browser profile, so signing in is one click.
//!
//! Advent of Code has no API sign-in: you log in on the site (GitHub, Google, Reddit, …) and
//! the site keeps you logged in with a `session` cookie. Your browser stores that cookie on
//! disk; this module reads it from there. Only cookies for adventofcode.com are read, and
//! nothing leaves the machine; the caller checks the token with adventofcode.com before
//! saving it.
//!
//! * Firefox and Firefox-based browsers (Zen, LibreWolf, Floorp, Waterfox), every OS: the
//!   cookie store is plain SQLite.
//! * Chromium-based browsers (Chrome, Brave, Edge, Arc, Vivaldi, Opera, Chromium) on macOS and
//!   Linux: values are AES-128-CBC encrypted with a key from the macOS Keychain or the Linux
//!   secret service. On macOS the request goes through `/usr/bin/security`, so the prompt names
//!   `security`; "Allow" (not "Always Allow") keeps other programs from reading the key silently.
//!   The Keychain is only asked when that browser actually has an adventofcode.com session.
//! * Not supported: Chromium browsers on Windows (since Chrome 127, app-bound encryption keeps
//!   other apps out) and Safari (its cookie file sits behind macOS Full Disk Access). Pasting
//!   the cookie still works there.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// A session found in a browser profile.
pub struct Found {
    pub browser: &'static str,
    pub profile: String,
    pub token: String,
    /// Unix seconds; None for a cookie without an expiry.
    pub expires: Option<i64>,
}

/// What a scan saw: sessions (newest expiry first, no duplicates), the browsers that were
/// installed, and anything that stopped a browser from being read.
#[derive(Default)]
pub struct Scan {
    pub found: Vec<Found>,
    pub searched: Vec<&'static str>,
    pub problems: Vec<String>,
}

#[derive(Clone, Copy)]
enum Kind {
    Firefox,
    /// Keychain service on macOS, secret-service `application` on Linux.
    Chromium {
        keychain: &'static str,
        secret_app: &'static str,
    },
}

struct Browser {
    name: &'static str,
    kind: Kind,
    /// Directories relative to the home directory, for the current OS.
    roots: &'static [&'static str],
}

const fn chromium(keychain: &'static str, secret_app: &'static str) -> Kind {
    Kind::Chromium { keychain, secret_app }
}

#[cfg(target_os = "macos")]
const BROWSERS: &[Browser] = &[
    Browser {
        name: "Chrome",
        kind: chromium("Chrome Safe Storage", ""),
        roots: &["Library/Application Support/Google/Chrome"],
    },
    Browser { name: "Firefox", kind: Kind::Firefox, roots: &["Library/Application Support/Firefox/Profiles"] },
    Browser {
        name: "Arc",
        kind: chromium("Arc Safe Storage", ""),
        roots: &["Library/Application Support/Arc/User Data"],
    },
    Browser {
        name: "Brave",
        kind: chromium("Brave Safe Storage", ""),
        roots: &["Library/Application Support/BraveSoftware/Brave-Browser"],
    },
    Browser {
        name: "Edge",
        kind: chromium("Microsoft Edge Safe Storage", ""),
        roots: &["Library/Application Support/Microsoft Edge"],
    },
    Browser {
        name: "Vivaldi",
        kind: chromium("Vivaldi Safe Storage", ""),
        roots: &["Library/Application Support/Vivaldi"],
    },
    Browser {
        name: "Opera",
        kind: chromium("Opera Safe Storage", ""),
        roots: &["Library/Application Support/com.operasoftware.Opera"],
    },
    Browser {
        name: "Chromium",
        kind: chromium("Chromium Safe Storage", ""),
        roots: &["Library/Application Support/Chromium"],
    },
    Browser { name: "Zen", kind: Kind::Firefox, roots: &["Library/Application Support/zen/Profiles"] },
    Browser { name: "LibreWolf", kind: Kind::Firefox, roots: &["Library/Application Support/librewolf/Profiles"] },
    Browser { name: "Floorp", kind: Kind::Firefox, roots: &["Library/Application Support/Floorp/Profiles"] },
    Browser { name: "Waterfox", kind: Kind::Firefox, roots: &["Library/Application Support/Waterfox/Profiles"] },
];

#[cfg(all(unix, not(target_os = "macos")))]
const BROWSERS: &[Browser] = &[
    Browser {
        name: "Firefox",
        kind: Kind::Firefox,
        roots: &[
            ".mozilla/firefox",
            "snap/firefox/common/.mozilla/firefox",
            ".var/app/org.mozilla.firefox/.mozilla/firefox",
        ],
    },
    Browser { name: "Chrome", kind: chromium("", "chrome"), roots: &[".config/google-chrome"] },
    Browser {
        name: "Chromium",
        kind: chromium("", "chromium"),
        roots: &[".config/chromium", "snap/chromium/common/chromium"],
    },
    Browser { name: "Brave", kind: chromium("", "brave"), roots: &[".config/BraveSoftware/Brave-Browser"] },
    Browser { name: "Edge", kind: chromium("", "chromium"), roots: &[".config/microsoft-edge"] },
    Browser { name: "Vivaldi", kind: chromium("", "chrome"), roots: &[".config/vivaldi"] },
    Browser { name: "Opera", kind: chromium("", "chromium"), roots: &[".config/opera"] },
    Browser { name: "Zen", kind: Kind::Firefox, roots: &[".zen"] },
    Browser { name: "LibreWolf", kind: Kind::Firefox, roots: &[".librewolf"] },
    Browser { name: "Floorp", kind: Kind::Firefox, roots: &[".floorp"] },
    Browser { name: "Waterfox", kind: Kind::Firefox, roots: &[".waterfox"] },
];

#[cfg(windows)]
const BROWSERS: &[Browser] = &[
    Browser { name: "Firefox", kind: Kind::Firefox, roots: &["AppData/Roaming/Mozilla/Firefox/Profiles"] },
    Browser { name: "Zen", kind: Kind::Firefox, roots: &["AppData/Roaming/zen/Profiles"] },
    Browser { name: "LibreWolf", kind: Kind::Firefox, roots: &["AppData/Roaming/librewolf/Profiles"] },
    Browser { name: "Floorp", kind: Kind::Firefox, roots: &["AppData/Roaming/Floorp/Profiles"] },
    Browser { name: "Waterfox", kind: Kind::Firefox, roots: &["AppData/Roaming/Waterfox/Profiles"] },
];

/// Chromium browsers that Windows keeps closed to other apps; only used to explain.
#[cfg(windows)]
const UNREADABLE: &[(&str, &str)] = &[
    ("Chrome", "AppData/Local/Google/Chrome/User Data"),
    ("Edge", "AppData/Local/Microsoft/Edge/User Data"),
    ("Brave", "AppData/Local/BraveSoftware/Brave-Browser/User Data"),
];

/// Look for adventofcode.com sessions in every supported browser under `home`.
pub fn scan(home: &Path) -> Scan {
    let mut scan = Scan::default();
    for b in BROWSERS {
        let profiles: Vec<(String, PathBuf)> = b.roots.iter().flat_map(|r| profiles(&home.join(r), b.kind)).collect();
        if profiles.is_empty() {
            continue;
        }
        scan.searched.push(b.name);
        let mut key: Option<Result<Vec<u8>, String>> = None;
        for (profile, db) in profiles {
            let rows = match read_rows(&db, b.kind) {
                Ok(rows) => rows,
                Err(e) => {
                    scan.problems.push(format!("{} ({profile}): {e:#}", b.name));
                    continue;
                }
            };
            for row in rows {
                let token = match row.value {
                    Value::Plain(v) => v,
                    Value::Encrypted { blob, strip_host_hash } => {
                        let Kind::Chromium { keychain, secret_app } = b.kind else { continue };
                        let key = key.get_or_insert_with(|| chromium_key(b.name, keychain, secret_app));
                        match key {
                            Ok(k) => match decrypt(&blob, k, strip_host_hash) {
                                Ok(v) => v,
                                Err(e) => {
                                    scan.problems.push(format!("{} ({profile}): {e:#}", b.name));
                                    continue;
                                }
                            },
                            Err(e) => {
                                if !scan.problems.contains(e) {
                                    scan.problems.push(e.clone());
                                }
                                continue;
                            }
                        }
                    }
                };
                let token = token.trim().to_string();
                if token.is_empty() || row.expires.is_some_and(|t| t < jiff::Timestamp::now().as_second()) {
                    continue;
                }
                if !scan.found.iter().any(|f| f.token == token) {
                    scan.found.push(Found { browser: b.name, profile: profile.clone(), token, expires: row.expires });
                }
            }
        }
    }
    #[cfg(windows)]
    for (name, root) in UNREADABLE {
        if home.join(root).is_dir() {
            scan.problems.push(format!(
                "{name} on Windows encrypts cookies so other apps can't read them; use Firefox, or paste the cookie"
            ));
        }
    }
    scan.found.sort_by_key(|f| std::cmp::Reverse(f.expires.unwrap_or(0)));
    scan
}

/// Profile name and cookie database for each profile under a browser's root.
fn profiles(root: &Path, kind: Kind) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(root) else { return vec![] };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let dir = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let db = match kind {
                Kind::Firefox => Some(dir.join("cookies.sqlite")),
                Kind::Chromium { .. } => {
                    [dir.join("Cookies"), dir.join("Network/Cookies")].into_iter().find(|p| p.is_file())
                }
            }?;
            db.is_file().then_some((name, db))
        })
        .collect();
    out.sort();
    out
}

enum Value {
    Plain(String),
    Encrypted { blob: Vec<u8>, strip_host_hash: bool },
}

struct Row {
    value: Value,
    expires: Option<i64>,
}

const HOSTS: &str = "('adventofcode.com', '.adventofcode.com')";

/// The session rows of one cookie database. The browser may hold a lock on it, so a copy is
/// read instead, from a directory only this user can open, and deleted right after.
fn read_rows(db: &Path, kind: Kind) -> Result<Vec<Row>> {
    let tmp = PrivateDir::new()?;
    let copy = tmp.0.join("cookies.sqlite");
    std::fs::copy(db, &copy).context("could not copy the cookie database")?;
    let wal = PathBuf::from(format!("{}-wal", db.display()));
    if wal.is_file() {
        std::fs::copy(&wal, tmp.0.join("cookies.sqlite-wal")).context("could not copy the cookie journal")?;
    }
    let conn = rusqlite::Connection::open(&copy)?;
    let mut rows = vec![];
    match kind {
        Kind::Firefox => {
            let mut st = conn.prepare(&format!(
                "SELECT value, expiry FROM moz_cookies WHERE name = 'session' AND host IN {HOSTS} ORDER BY expiry DESC"
            ))?;
            for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)))? {
                let (value, expiry) = r?;
                // Seconds in older Firefox versions, milliseconds in newer ones.
                let expires = expiry.filter(|&e| e > 0).map(|e| if e > 100_000_000_000 { e / 1000 } else { e });
                rows.push(Row { value: Value::Plain(value), expires });
            }
        }
        Kind::Chromium { .. } => {
            let version: i64 = conn
                .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0))
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let mut st = conn.prepare(&format!(
                "SELECT value, encrypted_value, expires_utc FROM cookies WHERE name = 'session' AND host_key IN {HOSTS} \
                 ORDER BY expires_utc DESC"
            ))?;
            for r in st.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<Vec<u8>>>(1)?, r.get::<_, Option<i64>>(2)?))
            })? {
                let (value, blob, expires_utc) = r?;
                // Microseconds since 1601-01-01; 0 means "until the browser closes".
                let expires = expires_utc.filter(|&e| e > 0).map(|e| e / 1_000_000 - 11_644_473_600);
                let value = match blob {
                    Some(blob) if !blob.is_empty() => Value::Encrypted { blob, strip_host_hash: version >= 24 },
                    _ => Value::Plain(value),
                };
                rows.push(Row { value, expires });
            }
        }
    }
    Ok(rows)
}

/// Decrypt a Chromium `v10`/`v11` cookie value with an AES-128 key.
fn decrypt(blob: &[u8], key: &[u8], strip_host_hash: bool) -> Result<String> {
    use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
    let Some(body) = blob.strip_prefix(b"v10").or_else(|| blob.strip_prefix(b"v11")) else {
        bail!("cookie uses an encryption this version of aocsql does not know");
    };
    let mut buf = body.to_vec();
    let dec =
        cbc::Decryptor::<aes::Aes128>::new_from_slices(key, &[b' '; 16]).map_err(|_| anyhow::anyhow!("bad key"))?;
    let plain = dec.decrypt_padded::<Pkcs7>(&mut buf).map_err(|_| anyhow::anyhow!("could not decrypt the cookie"))?;
    // Since Chrome 130 (database version 24) the value is prefixed with SHA-256(host).
    let plain = if strip_host_hash && plain.len() >= 32 { &plain[32..] } else { plain };
    String::from_utf8(plain.to_vec()).context("could not decrypt the cookie")
}

/// The AES key a Chromium browser derives from its stored password.
fn derive_key(password: &[u8], iterations: u32) -> [u8; 16] {
    let mut key = [0u8; 16];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, b"saltysalt", iterations, &mut key);
    key
}

#[cfg(target_os = "macos")]
fn chromium_key(name: &str, keychain: &str, _secret_app: &str) -> Result<Vec<u8>, String> {
    let out = std::process::Command::new("/usr/bin/security")
        .args(["find-generic-password", "-w", "-s", keychain])
        .output()
        .map_err(|e| format!("{name}: could not ask the Keychain ({e})"))?;
    if !out.status.success() {
        return Err(format!("{name}: access to its key in the Keychain was not allowed"));
    }
    let password = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(derive_key(password.as_bytes(), 1003).to_vec())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn chromium_key(_name: &str, _keychain: &str, secret_app: &str) -> Result<Vec<u8>, String> {
    // The keyring password when there is one (`v11`); Chromium's fixed fallback otherwise (`v10`).
    let password = std::process::Command::new("secret-tool")
        .args(["lookup", "application", secret_app])
        .output()
        .ok()
        .filter(|o| o.status.success() && !o.stdout.is_empty())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "peanuts".into());
    Ok(derive_key(password.as_bytes(), 1).to_vec())
}

#[cfg(windows)]
fn chromium_key(name: &str, _keychain: &str, _secret_app: &str) -> Result<Vec<u8>, String> {
    Err(format!("{name}: not readable on Windows"))
}

/// A temporary directory only the current user can open, removed on drop.
struct PrivateDir(PathBuf);

impl PrivateDir {
    fn new() -> Result<PrivateDir> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aocsql-cookies-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let mut b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&dir).context("could not create a private temporary directory")?;
        Ok(PrivateDir(dir))
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "53616c7465645f5f0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn decrypts_chromium_values_with_and_without_host_hash() {
        use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};

        let key = derive_key(b"peanuts", 1);
        // Encrypt in place: copy the plaintext into a padded buffer first.
        for strip in [false, true] {
            let mut plain = if strip { vec![7u8; 32] } else { vec![] };
            plain.extend_from_slice(TOKEN.as_bytes());
            let n = plain.len();
            plain.resize(n + 16, 0);
            let ct = cbc::Encryptor::<aes::Aes128>::new_from_slices(&key, &[b' '; 16])
                .unwrap()
                .encrypt_padded::<Pkcs7>(&mut plain, n)
                .unwrap()
                .to_vec();
            let blob = [b"v10".as_slice(), &ct].concat();
            assert_eq!(decrypt(&blob, &key, strip).unwrap(), TOKEN);
        }
        assert!(decrypt(b"v99abc", &key, false).is_err());
    }

    #[test]
    fn finds_firefox_sessions_newest_first_and_skips_expired_and_other_sites() {
        let home = tempfile::tempdir().unwrap();
        let root = BROWSERS.iter().find(|b| b.name == "Firefox").unwrap().roots[0];
        let now = jiff::Timestamp::now().as_second();
        let older = TOKEN.replace("0123", "aaaa");
        let expired = TOKEN.replace("0123", "bbbb");
        for (profile, rows) in [
            ("a.default", vec![(".adventofcode.com", "session", older.as_str(), now + 1000)]),
            (
                "b.work",
                vec![
                    (".adventofcode.com", "session", TOKEN, (now + 9000) * 1000), // milliseconds
                    (".adventofcode.com", "session", expired.as_str(), now - 10),
                    (".example.com", "session", "ffff", now + 9000),
                    (".adventofcode.com", "_ga", "x", now + 9000),
                ],
            ),
        ] {
            let dir = home.path().join(root).join(profile);
            std::fs::create_dir_all(&dir).unwrap();
            let c = rusqlite::Connection::open(dir.join("cookies.sqlite")).unwrap();
            c.execute_batch(
                "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, name TEXT, value TEXT, host TEXT, expiry INTEGER)",
            )
            .unwrap();
            for (host, name, value, expiry) in rows {
                c.execute(
                    "INSERT INTO moz_cookies (name, value, host, expiry) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![name, value, host, expiry],
                )
                .unwrap();
            }
        }
        let scan = scan(home.path());
        assert_eq!(scan.searched, ["Firefox"]);
        assert!(scan.problems.is_empty(), "{:?}", scan.problems);
        let got: Vec<_> = scan.found.iter().map(|f| (f.profile.as_str(), f.token.as_str())).collect();
        assert_eq!(got, [("b.work", TOKEN), ("a.default", older.as_str())]);
        // Nothing is left behind in the temporary directory.
        let leftovers = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(&format!("aocsql-cookies-{}-", std::process::id())))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn an_empty_home_finds_nothing() {
        let home = tempfile::tempdir().unwrap();
        let scan = scan(home.path());
        assert!(scan.found.is_empty() && scan.searched.is_empty() && scan.problems.is_empty());
    }
}
