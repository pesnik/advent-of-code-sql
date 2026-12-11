//! Terminal presentation helpers.

use aocsql_core::engine::QueryResult;
use aocsql_core::viz;
use comfy_table::{ContentArrangement, Table, presets};
use owo_colors::{OwoColorize, Stream::Stdout};
use std::fmt::Display;
use std::time::Duration;

pub fn green(s: impl Display) -> String {
    format!("{}", s.if_supports_color(Stdout, |t| t.green()))
}
pub fn red(s: impl Display) -> String {
    format!("{}", s.if_supports_color(Stdout, |t| t.red()))
}
pub fn yellow(s: impl Display) -> String {
    format!("{}", s.if_supports_color(Stdout, |t| t.yellow()))
}
pub fn cyan(s: impl Display) -> String {
    format!("{}", s.if_supports_color(Stdout, |t| t.cyan()))
}
pub fn dim(s: impl Display) -> String {
    format!("{}", s.if_supports_color(Stdout, |t| t.dimmed()))
}
pub fn bold(s: impl Display) -> String {
    format!("{}", s.if_supports_color(Stdout, |t| t.bold()))
}

pub const PASS: &str = "✓";
pub const FAIL: &str = "✗";
pub const UNKNOWN: &str = "?";

pub fn ms(d: Duration) -> String {
    let ms = d.as_secs_f64() * 1000.0;
    if ms < 1.0 {
        format!("{:.0} µs", ms * 1000.0)
    } else if ms < 1000.0 {
        format!("{ms:.2} ms")
    } else {
        format!("{:.2} s", ms / 1000.0)
    }
}

pub fn table(res: &QueryResult) -> String {
    let mut t = Table::new();
    t.load_style(presets::UTF8_FULL_CONDENSED).set_content_arrangement(ContentArrangement::Dynamic);
    t.set_header(res.columns.clone());
    for row in &res.rows {
        t.add_row(row.iter().map(|v| v.clone().unwrap_or_else(|| "NULL".into())).collect::<Vec<_>>());
    }
    let mut s = t.to_string();
    if res.truncated {
        s.push_str(&dim(format!("\n… more rows (showing {})", res.rows.len())));
    }
    s
}

/// Grid if asked and possible, else a table.
pub fn result(res: &QueryResult, grid: bool) -> String {
    if grid && let Some(g) = viz::as_grid(res) {
        return g.render();
    }
    table(res)
}

pub fn heading(s: impl Display) {
    println!("{}", bold(s));
}

pub fn clear_screen() {
    print!("\x1b[2J\x1b[H");
}
