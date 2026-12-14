//! How many puzzles an event has.
//!
//! When each puzzle unlocks is fixed (midnight US Eastern), so that is computed. How many
//! there are is not: 25 until 2024, 12 since 2025, and whatever adventofcode.com decides
//! next. [`DayId::expected_days`] is trusted until a day past it has unlocked; then the
//! event's public calendar page is read and what it lists is kept in
//! `<state_dir>/events.toml`. Once a day that unlocked an hour ago is missing from the
//! calendar, the event is over: its length is final and the site is not asked again.
//!
//! So a 12-day event costs one request, on the 13th or the first time after it; a longer
//! one costs one a day past the expected length. Offline, the expected length stands.

use crate::aoc::Client;
use crate::workspace::{DayId, LAST_DAY, Workspace};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Wait before a day counts as unlocked here, for a local clock a little ahead of the site's.
const UNLOCK_GRACE: SignedDuration = SignedDuration::from_mins(2);
/// How long an unlocked day may be missing from the calendar before the event counts as over.
const FINAL_GRACE: SignedDuration = SignedDuration::from_hours(1);
/// Least time between two looks at the calendar, failed ones included.
const RECHECK: SignedDuration = SignedDuration::from_mins(10);

/// What the calendar page showed for one year.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    /// The last day it linked to; 0 if it has not been read yet.
    days: u8,
    /// The event is over: `days` is its length.
    #[serde(rename = "final")]
    done: bool,
    /// Last look, successful or not, in seconds since the Unix epoch.
    checked: i64,
}

/// The number of puzzles `year` has, as far as is known. Instant: never asks the site.
pub fn days(ws: &Workspace, year: u16) -> u8 {
    known(year, load(&cache_path(ws)).get(&year.to_string()).copied())
}

/// Whether [`check`] would ask the site now.
pub fn check_due(ws: &Workspace, year: u16) -> bool {
    due(year, load(&cache_path(ws)).get(&year.to_string()).copied(), Timestamp::now())
}

/// Read `year`'s calendar page if it is due (see the module docs). Blocks for the request gap
/// and the request; never fails. True if the number of puzzles known changed.
pub fn check(ws: &Workspace, year: u16) -> bool {
    let path = cache_path(ws);
    let mut cache = load(&path);
    let seen = cache.get(&year.to_string()).copied();
    let now = Timestamp::now();
    if !due(year, seen, now) {
        return false;
    }
    let looked = look(year, seen, now, Client::anonymous(ws).calendar_days(year).ok());
    cache.insert(year.to_string(), looked);
    save(&path, &cache);
    known(year, Some(looked)) != known(year, seen)
}

/// Today's puzzle, if today is a day of Advent and the event has a puzzle for it. May read
/// the calendar page first ([`check`]).
pub fn today(ws: &Workspace) -> Option<DayId> {
    let day = DayId::advent_today()?;
    check(ws, day.year);
    (day.day <= days(ws, day.year)).then_some(day)
}

fn cache_path(ws: &Workspace) -> std::path::PathBuf {
    ws.state_dir().join("events.toml")
}

fn known(year: u16, seen: Option<Seen>) -> u8 {
    let expected = DayId::expected_days(year);
    match seen {
        Some(s) if s.done => s.days,
        Some(s) => s.days.max(expected),
        None => expected,
    }
}

/// Worth asking the site: a day past what is known has unlocked, and the last look was a while ago.
fn due(year: u16, seen: Option<Seen>, now: Timestamp) -> bool {
    let recent = seen.is_some_and(|s| s.done || now.as_second() - s.checked < RECHECK.as_secs());
    !recent && known(year, seen) < unlocked(year, now - UNLOCK_GRACE)
}

/// Record a look at the calendar: `listed` is its last day, or None if it could not be read.
fn look(year: u16, before: Option<Seen>, now: Timestamp, listed: Option<u8>) -> Seen {
    let checked = now.as_second();
    match listed {
        Some(days) => Seen { days, done: days < unlocked(year, now - FINAL_GRACE), checked },
        None => Seen { checked, ..before.unwrap_or_default() },
    }
}

/// How many days of `year` had unlocked by `at`.
fn unlocked(year: u16, at: Timestamp) -> u8 {
    (1..=LAST_DAY).take_while(|&day| DayId { year, day }.unlock_time() <= at).count() as u8
}

fn load(path: &std::path::Path) -> BTreeMap<String, Seen> {
    std::fs::read_to_string(path).ok().and_then(|text| toml::from_str(&text).ok()).unwrap_or_default()
}

fn save(path: &std::path::Path, cache: &BTreeMap<String, Seen>) {
    if let (Some(dir), Ok(text)) = (path.parent(), toml::to_string_pretty(cache)) {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(path, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `day` of December `year` at `hh:mm` UTC (puzzles unlock at 05:00 UTC).
    fn at(year: i16, day: i8, hh: i8, mm: i8) -> Timestamp {
        jiff::civil::date(year, 12, day)
            .at(hh, mm, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
    }

    #[test]
    fn counts_unlocked_days() {
        assert_eq!(unlocked(2026, at(2026, 1, 4, 59)), 0);
        assert_eq!(unlocked(2026, at(2026, 1, 5, 0)), 1);
        assert_eq!(unlocked(2026, at(2026, 13, 4, 59)), 12);
        assert_eq!(unlocked(2026, at(2026, 31, 0, 0)), 25);
    }

    #[test]
    fn expected_length_stands_until_a_day_past_it_unlocks() {
        assert!(!due(2026, None, at(2026, 12, 23, 0)));
        assert!(!due(2026, None, at(2026, 13, 5, 1)), "inside the unlock grace");
        assert!(due(2026, None, at(2026, 13, 5, 5)));
        assert!(!due(2024, None, at(2024, 31, 0, 0)), "25 days is the most there can be");
    }

    #[test]
    fn a_twelve_day_event_costs_one_look() {
        let now = at(2026, 14, 9, 0);
        let seen = look(2026, None, now, Some(12));
        assert_eq!(seen, Seen { days: 12, done: true, checked: now.as_second() });
        assert_eq!(known(2026, Some(seen)), 12);
        assert!(!due(2026, Some(seen), at(2026, 25, 6, 0)));
    }

    #[test]
    fn a_longer_event_grows_a_day_at_a_time() {
        let day13 = at(2026, 13, 5, 30);
        let seen = look(2026, None, day13, Some(13));
        assert!(!seen.done);
        assert_eq!(known(2026, Some(seen)), 13);
        assert!(!due(2026, Some(seen), at(2026, 13, 23, 0)), "nothing new until the 14th unlocks");
        assert!(due(2026, Some(seen), at(2026, 14, 5, 5)));
    }

    #[test]
    fn a_day_just_unlocked_but_not_listed_does_not_end_the_event() {
        let seen = look(2026, None, at(2026, 13, 5, 3), Some(12));
        assert!(!seen.done, "the site may lag a minute behind the clock");
        assert!(!due(2026, Some(seen), at(2026, 13, 5, 8)), "waits RECHECK before asking again");
        assert!(due(2026, Some(seen), at(2026, 13, 5, 14)));
    }

    #[test]
    fn a_failed_look_keeps_what_was_known_and_backs_off() {
        let before = Seen { days: 13, done: false, checked: 0 };
        let now = at(2026, 14, 6, 0);
        let seen = look(2026, Some(before), now, None);
        assert_eq!(seen, Seen { days: 13, done: false, checked: now.as_second() });
        assert!(!due(2026, Some(seen), at(2026, 14, 6, 5)));
        assert_eq!(known(2026, Some(look(2026, None, now, None))), 12, "offline: the expected length");
    }

    #[test]
    fn a_shorter_event_is_believed_once_over() {
        let seen = look(2030, None, at(2030, 20, 0, 0), Some(10));
        assert!(seen.done);
        assert_eq!(known(2030, Some(seen)), 10);
    }
}
