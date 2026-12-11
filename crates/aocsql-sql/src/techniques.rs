//! SQL techniques: one vocabulary for what a solution uses, so a season of solutions becomes
//! a cookbook ("which days used a recursive CTE?").
//!
//! Some techniques show in the SQL itself and are [`detect`]ed from its tokens (comments and
//! strings never count). Algorithms don't: BFS, dynamic programming or cycle detection are
//! written as `tags` in a day's `day.toml`.

use crate::lexer::{Kind, Token, tokenize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Technique {
    pub id: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    /// Found in the SQL automatically (otherwise only by tag).
    pub detected: bool,
}

const fn t(id: &'static str, title: &'static str, about: &'static str, detected: bool) -> Technique {
    Technique { id, title, about, detected }
}

pub const CATALOG: &[Technique] = &[
    // In the SQL
    t("recursive-cte", "Recursive CTE", "WITH RECURSIVE: iterate until nothing new appears", true),
    t("using-key", "USING KEY", "DuckDB recursive CTEs that update state by key instead of only appending", true),
    t("window", "Window functions", "OVER (...): running totals, previous/next rows, ranks", true),
    t("qualify", "QUALIFY", "filter on a window function without a subquery", true),
    t("lateral", "LATERAL", "a subquery that sees the row it's joined to", true),
    t("unnest", "UNNEST", "one row per list element", true),
    t("string-split", "Splitting strings", "string_split, split_part, regexp_split_to_table", true),
    t("regex", "Regular expressions", "regexp_matches, regexp_extract, regexp_replace", true),
    t("lists", "Lists and lambdas", "list_transform, list_filter, list_reduce, lambdas", true),
    t("series", "Number series", "generate_series and range to make rows from nothing", true),
    t("grid", "Grids as tables", "the grid as (r, c, ch) rows; neighbours from dirs4/dirs8", true),
    t("pivot", "PIVOT", "turn rows into columns or back", true),
    t("asof", "ASOF join", "join to the nearest earlier row", true),
    t("bits", "Bit operations", "xor, shifts, bit_count", true),
    t("number-theory", "Number theory", "gcd and lcm", true),
    t("arg-max", "arg_max / max_by", "the row that has the largest value, without a self-join", true),
    t("aggregate-lists", "Aggregating to lists", "string_agg, array_agg, list", true),
    t("macros", "Macros and functions", "CREATE MACRO / CREATE FUNCTION for reusable pieces", true),
    // Algorithms (tag them in day.toml)
    t("bfs", "Breadth-first search", "explore level by level; the frontier as a set of rows", false),
    t("shortest-path", "Shortest paths", "Dijkstra or Bellman-Ford over weighted edges", false),
    t("flood-fill", "Flood fill", "grow regions of connected cells", false),
    t("components", "Connected components", "union-find, or label propagation in SQL", false),
    t("dynamic-programming", "Dynamic programming", "build answers from smaller ones; counting ways", false),
    t("memoization", "Memoization", "reuse sub-results instead of recomputing them", false),
    t("simulation", "Simulation", "step a system forward, state in rows", false),
    t("cycle-detection", "Cycle detection", "find where states repeat, then skip ahead", false),
    t("intervals", "Intervals", "merge, intersect or count ranges", false),
    t("geometry", "Geometry", "shoelace formula, Pick's theorem, Manhattan distance", false),
    t("topological-sort", "Topological sort", "order by dependencies", false),
    t("combinatorics", "Combinatorics", "permutations, combinations, counting", false),
    t("binary-search", "Binary search", "halve the range until the answer is pinned", false),
    t("parsing", "Parsing", "turning tricky input formats into rows", false),
    t("brute-force", "Brute force", "try everything; SQL is fast at sets", false),
];

pub fn find(id: &str) -> Option<&'static Technique> {
    CATALOG.iter().find(|t| t.id == id)
}

/// A tag must be a lowercase slug: `bfs`, `dynamic-programming`.
pub fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 40
        && tag.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !tag.starts_with('-')
        && !tag.ends_with('-')
}

/// Techniques visible in `src`, in catalog order.
pub fn detect(src: &str) -> Vec<&'static str> {
    let toks: Vec<Token> = tokenize(src).into_iter().filter(|t| !t.is_trivia()).collect();
    let word = |i: usize| -> Option<String> {
        toks.get(i).filter(|t| t.kind == Kind::Word).map(|t| t.text(src).to_ascii_lowercase())
    };
    let punct = |i: usize, c: char| toks.get(i).is_some_and(|t| t.is_punct(c));
    let call = |i: usize| punct(i + 1, '(');
    let mut found = std::collections::BTreeSet::new();
    for i in 0..toks.len() {
        if punct(i, '-') && punct(i + 1, '>') && toks[i].end == toks[i + 1].start {
            found.insert("lists");
        }
        if punct(i, '<') && punct(i + 1, '<') && toks[i].end == toks[i + 1].start
            || punct(i, '>') && punct(i + 1, '>') && toks[i].end == toks[i + 1].start
        {
            found.insert("bits");
        }
        let Some(w) = word(i) else { continue };
        let next = word(i + 1);
        let id = match w.as_str() {
            "with" if next.as_deref() == Some("recursive") => "recursive-cte",
            "using" if next.as_deref() == Some("key") => "using-key",
            "over" if punct(i + 1, '(') || next.is_some() => "window",
            "qualify" => "qualify",
            "lateral" => "lateral",
            "unnest" | "generate_subscripts" => "unnest",
            "string_split"
            | "str_split"
            | "string_split_regex"
            | "split_part"
            | "string_to_array"
            | "regexp_split_to_table"
            | "regexp_split_to_array" => "string-split",
            "similar" if next.as_deref() == Some("to") => "regex",
            "generate_series" => "series",
            "range" if call(i) => "series",
            "grid" | "dirs4" | "dirs8" => "grid",
            "pivot" | "unpivot" => "pivot",
            "asof" if next.as_deref() == Some("join") => "asof",
            "xor" | "bit_count" | "bit_xor" | "bit_and" | "bit_or" | "bit_length" => "bits",
            "gcd" | "lcm" | "greatest_common_divisor" | "least_common_multiple" => "number-theory",
            "arg_max" | "arg_min" | "max_by" | "min_by" | "argmax" | "argmin" => "arg-max",
            "string_agg" | "group_concat" | "array_agg" | "listagg" => "aggregate-lists",
            "list" if call(i) => "aggregate-lists",
            "lambda" => "lists",
            "macro" | "function" if i > 0 && toks[..i].iter().rev().take(4).any(|t| t.is_word(src, "create")) => {
                "macros"
            }
            w if w.starts_with("regexp") => "regex",
            w if call(i)
                && (w.starts_with("list_") || w.starts_with("array_"))
                && !matches!(w, "array_agg" | "array_length" | "list_value") =>
            {
                "lists"
            }
            _ => continue,
        };
        found.insert(id);
    }
    CATALOG.iter().map(|t| t.id).filter(|id| found.contains(id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_what_the_sql_uses_and_ignores_comments_and_strings() {
        let src = "-- WITH RECURSIVE in a comment, grid(r, c, ch), regexp_matches\n\
                   SELECT 'string_split in a string', list_transform(l, x -> x + 1),\n\
                     sum(v) OVER (ORDER BY i), arg_max(a, b), 1 << 3\n\
                   FROM t, LATERAL (SELECT unnest(l)) QUALIFY row_number() OVER w = 1;\n\
                   WITH RECURSIVE r(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM r USING KEY (n))\n\
                   SELECT * FROM range(3), dirs4;\n\
                   CREATE OR REPLACE MACRO m(x) AS x;";
        assert_eq!(
            detect(src),
            [
                "recursive-cte",
                "using-key",
                "window",
                "qualify",
                "lateral",
                "unnest",
                "lists",
                "series",
                "grid",
                "bits",
                "arg-max",
                "macros"
            ]
        );
        assert!(detect("SELECT count(*) FROM input").is_empty());
        assert_eq!(detect("SELECT regexp_extract_all(line, '\\d+') FROM input"), ["regex"]);
        assert_eq!(detect("SELECT * FROM t WINDOW w AS (ORDER BY x)"), Vec::<&str>::new());
    }

    #[test]
    fn the_catalog_is_consistent() {
        let mut ids: Vec<_> = CATALOG.iter().map(|t| t.id).collect();
        assert!(ids.iter().all(|id| valid_tag(id)));
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), CATALOG.len(), "duplicate ids");
        assert!(!valid_tag("Has Space") && !valid_tag("-x") && !valid_tag(""));
        assert_eq!(find("bfs").map(|t| t.detected), Some(false));
    }
}
