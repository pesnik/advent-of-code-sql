//! Structural view of `WITH` queries, built on the dialect-agnostic lexer.
//!
//! Used for two things nobody else seems to offer for SQL puzzle solving:
//! * **pipeline inspection** — run every CTE of a solution as its own query and
//!   show row counts, timings and samples (`aocsql inspect`);
//! * **recursive CTE stepping** — re-execute a recursive CTE one iteration at a
//!   time, materializing each working table (`aocsql inspect --steps <cte>`).

use crate::lexer::{Kind, Token, ident_key, significant, tokenize};
use crate::sql::quote_ident;

/// The tables and views every aocsql run provides (input, and the helper library), as
/// pipeline sources.
pub const AOCSQL_RELATIONS: &[&str] = &["input", "input_raw", "grid", "dirs4", "dirs8", "block_lines", "blocks"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cte {
    /// Name as written (quotes preserved), e.g. `grid` or `"My Grid"`.
    pub name: String,
    /// Normalized key for reference matching.
    pub key: String,
    /// Optional column list text, without parentheses: `a, b`.
    pub columns: Option<String>,
    /// Byte range of the whole definition: `name (...) AS (...)`.
    pub def: (usize, usize),
    /// Byte range of the body, inside the parentheses.
    pub body: (usize, usize),
}

#[derive(Debug, Clone)]
pub struct WithQuery {
    pub src: String,
    pub recursive: bool,
    pub ctes: Vec<Cte>,
    /// Byte offset where the main query (after the last CTE) starts.
    pub main_start: usize,
}

impl WithQuery {
    /// Parse the first top-level `WITH` clause in `src`. Works for plain
    /// `WITH ... SELECT`, and also `CREATE TABLE t AS WITH ...` / `INSERT ... WITH ...`.
    pub fn parse(src: &str) -> Option<WithQuery> {
        let tokens = tokenize(src);
        let sig = significant(&tokens);
        let at = |n: usize| sig.get(n).map(|&i| &tokens[i]);

        // Find a top-level WITH.
        let mut depth = 0i32;
        let mut n = None;
        for (k, &i) in sig.iter().enumerate() {
            let t = &tokens[i];
            if t.is_punct('(') {
                depth += 1;
            } else if t.is_punct(')') {
                depth -= 1;
            } else if depth == 0 && t.is_word(src, "with") {
                n = Some(k + 1);
                break;
            }
        }
        let mut n = n?;
        let mut recursive = false;
        if at(n)?.is_word(src, "recursive") {
            recursive = true;
            n += 1;
        }

        let mut ctes = Vec::new();
        loop {
            let name_tok = at(n)?;
            if !matches!(name_tok.kind, Kind::Word | Kind::QuotedIdent) {
                return None;
            }
            let def_start = name_tok.start;
            let key = ident_key(src, name_tok)?;
            n += 1;

            // Optional column list, then anything (e.g. DuckDB `USING KEY (..)`) up to AS.
            let mut columns = None;
            if at(n)?.is_punct('(') {
                let close = matching_paren(&tokens, &sig, n)?;
                columns = Some(src[at(n)?.end..at(close)?.start].trim().to_string());
                n = close + 1;
            }
            while !at(n)?.is_word(src, "as") {
                if at(n)?.is_punct('(') {
                    n = matching_paren(&tokens, &sig, n)? + 1;
                } else {
                    n += 1;
                }
            }
            n += 1; // AS
            if at(n)?.is_word(src, "not") {
                n += 1;
            }
            if at(n)?.is_word(src, "materialized") {
                n += 1;
            }
            if !at(n)?.is_punct('(') {
                return None;
            }
            let close = matching_paren(&tokens, &sig, n)?;
            let body = (at(n)?.end, at(close)?.start);
            ctes.push(Cte {
                name: name_tok.text(src).to_string(),
                key,
                columns,
                def: (def_start, at(close)?.end),
                body,
            });
            n = close + 1;
            match at(n) {
                Some(t) if t.is_punct(',') => n += 1,
                Some(t) => {
                    return Some(WithQuery { src: src.to_string(), recursive, ctes, main_start: t.start });
                }
                None => return Some(WithQuery { src: src.to_string(), recursive, ctes, main_start: src.len() }),
            }
        }
    }

    fn with_kw(&self) -> &'static str {
        if self.recursive { "WITH RECURSIVE" } else { "WITH" }
    }

    /// The WITH prefix containing CTEs `0..upto` (exclusive), or empty.
    fn prefix(&self, upto: usize) -> Vec<String> {
        self.ctes[..upto].iter().map(|c| self.src[c.def.0..c.def.1].to_string()).collect()
    }

    /// A query that makes CTE `idx` the result: `WITH <ctes 0..=idx> SELECT * FROM <cte>`.
    /// `tail` replaces `SELECT * FROM <cte>` when given (use `{cte}` as placeholder).
    pub fn probe(&self, idx: usize, tail: &str) -> String {
        let defs = self.prefix(idx + 1);
        let tail = tail.replace("{cte}", &self.ctes[idx].name);
        format!("{} {}\n{}", self.with_kw(), defs.join(",\n"), tail)
    }

    /// The CTEs CTE `idx` reads (itself excluded: that's recursion), in definition order.
    pub fn depends(&self, idx: usize) -> Vec<usize> {
        let (a, b) = self.ctes[idx].body;
        self.reads(a, b).into_iter().filter(|&k| k != idx).collect()
    }

    /// The CTEs the main query reads.
    pub fn main_depends(&self) -> Vec<usize> {
        self.reads(self.main_start, self.src.len())
    }

    /// Which of `relations` (e.g. `input`, `grid`) CTE `idx` reads, or the main query when
    /// `idx` is `None`. A CTE of the same name shadows the relation.
    pub fn reads_relations(&self, idx: Option<usize>, relations: &[&str]) -> Vec<String> {
        let (a, b) = idx.map_or((self.main_start, self.src.len()), |i| self.ctes[i].body);
        let mut out = Vec::new();
        for key in self.idents(a, b) {
            if relations.contains(&key.as_str()) && !self.ctes.iter().any(|c| c.key == key) && !out.contains(&key) {
                out.push(key);
            }
        }
        out
    }

    fn idents(&self, a: usize, b: usize) -> Vec<String> {
        let text = &self.src[a..b];
        let toks = tokenize(text);
        (0..toks.len())
            .filter(|&k| !is_qualified_member(&toks, k) && !is_call(&toks, k))
            .filter_map(|k| ident_key(text, &toks[k]))
            .collect()
    }

    fn reads(&self, a: usize, b: usize) -> Vec<usize> {
        let keys = self.idents(a, b);
        (0..self.ctes.len()).filter(|&k| keys.contains(&self.ctes[k].key)).collect()
    }

    pub fn main_query(&self) -> &str {
        &self.src[self.main_start..]
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        let key = name.trim_matches('"').to_lowercase();
        self.ctes.iter().position(|c| c.key == key)
    }

    /// Plan step-by-step execution of a recursive CTE. Returns None if the CTE is
    /// not of the shape `anchor UNION [ALL] recursive_term` referencing itself.
    pub fn step_plan(&self, idx: usize) -> Option<StepPlan> {
        let cte = &self.ctes[idx];
        let body = &self.src[cte.body.0..cte.body.1];
        let tokens = tokenize(body);
        let sig = significant(&tokens);

        // Find the first top-level UNION.
        let mut depth = 0i32;
        let mut union_at = None;
        for (k, &i) in sig.iter().enumerate() {
            let t = &tokens[i];
            if t.is_punct('(') {
                depth += 1;
            } else if t.is_punct(')') {
                depth -= 1;
            } else if depth == 0 && t.is_word(body, "union") {
                union_at = Some(k);
                break;
            }
        }
        let u = union_at?;
        let mut after = u + 1;
        let mut distinct = true;
        if let Some(&i) = sig.get(after) {
            if tokens[i].is_word(body, "all") {
                distinct = false;
                after += 1;
            } else if tokens[i].is_word(body, "distinct") {
                after += 1;
            }
        }
        // DuckDB: `UNION [ALL] BY NAME` is not supported by the stepper.
        let anchor = body[..tokens[sig[u]].start].trim().to_string();
        let step_start = tokens[*sig.get(after)?].start;
        let step_src = &body[step_start..];

        // Rewrite self references in the recursive term to a placeholder.
        let step_tokens = tokenize(step_src);
        let mut step = String::new();
        let mut last = 0;
        let mut refs = 0;
        for (k, t) in step_tokens.iter().enumerate() {
            if ident_key(step_src, t).as_deref() == Some(cte.key.as_str()) && !is_qualified_member(&step_tokens, k) {
                step.push_str(&step_src[last..t.start]);
                step.push_str("{prev}");
                last = t.end;
                refs += 1;
            }
        }
        step.push_str(&step_src[last..]);
        if refs == 0 {
            return None;
        }

        let using_key = {
            let def = &self.src[cte.def.0..cte.body.0];
            def.to_lowercase().contains("using key")
        };

        Some(StepPlan {
            with_kw: self.with_kw(),
            prefix: self.prefix(idx),
            columns: cte.columns.clone(),
            anchor,
            step,
            distinct,
            using_key,
        })
    }
}

/// `t.col` — the `col` part shouldn't be treated as a table reference.
fn is_qualified_member(tokens: &[Token], k: usize) -> bool {
    tokens[..k].iter().rev().find(|t| !t.is_trivia()).is_some_and(|t| t.is_punct('.'))
}

/// `name(` — a function call, not a relation.
fn is_call(tokens: &[Token], k: usize) -> bool {
    tokens[k + 1..].iter().find(|t| !t.is_trivia()).is_some_and(|t| t.is_punct('('))
}

fn matching_paren(tokens: &[Token], sig: &[usize], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &i) in sig.iter().enumerate().skip(open) {
        let t = &tokens[i];
        if t.is_punct('(') {
            depth += 1;
        } else if t.is_punct(')') {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// How to execute a recursive CTE one iteration at a time with plain temp tables.
#[derive(Debug, Clone)]
pub struct StepPlan {
    with_kw: &'static str,
    prefix: Vec<String>,
    columns: Option<String>,
    pub anchor: String,
    /// Recursive term with `{prev}` where the CTE referenced itself.
    pub step: String,
    /// `UNION` (dedupe against everything produced so far) vs `UNION ALL`.
    pub distinct: bool,
    /// DuckDB `USING KEY` semantics are not emulated (rows are not replaced by key).
    pub using_key: bool,
}

pub const STEP_ALL: &str = "__aocsql_all";

impl StepPlan {
    fn wrap(&self, body: &str, into: &str, distinct_against_all: bool) -> String {
        let cols = self.columns.as_deref().map(|c| format!("({c})")).unwrap_or_default();
        let mut defs = self.prefix.clone();
        defs.push(format!("__aocsql_q{cols} AS (\n{body}\n)"));
        let select = if distinct_against_all {
            format!("SELECT DISTINCT * FROM __aocsql_q EXCEPT SELECT * FROM {STEP_ALL}")
        } else {
            "SELECT * FROM __aocsql_q".to_string()
        };
        format!(
            "DROP TABLE IF EXISTS {into};\nCREATE TEMP TABLE {into} AS {} {}\n{select}",
            self.with_kw,
            defs.join(",\n")
        )
    }

    /// Statements creating iteration 0 (the anchor) as table `into`, plus the
    /// accumulator table.
    pub fn anchor_sql(&self, into: &str) -> String {
        let body = if self.distinct {
            format!("SELECT DISTINCT * FROM (\n{}\n) AS __aocsql_a", self.anchor)
        } else {
            self.anchor.clone()
        };
        format!(
            "{};\nDROP TABLE IF EXISTS {STEP_ALL};\nCREATE TEMP TABLE {STEP_ALL} AS SELECT * FROM {into}",
            self.wrap(&body, into, false)
        )
    }

    /// Statements computing the next iteration from `prev` into `into`.
    pub fn step_sql(&self, prev: &str, into: &str) -> String {
        let body = self.step.replace("{prev}", prev);
        self.wrap(&body, into, self.distinct)
    }

    pub fn accumulate_sql(&self, from: &str) -> String {
        format!("INSERT INTO {STEP_ALL} SELECT * FROM {from}")
    }
}

/// Helper used by callers that need an identifier for a CTE in a probe.
pub fn ident(name: &str) -> String {
    if name.starts_with('"') { name.to_string() } else { quote_ident(name) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const Q: &str = "-- solve\nWITH RECURSIVE parsed(a, b) AS (\n  SELECT 1, 'x(' FROM input\n),\n\"Walk\" AS MATERIALIZED (\n  SELECT a, 0 AS step FROM parsed\n  UNION ALL\n  SELECT w.a + 1, step + 1 FROM \"Walk\" w WHERE step < 3\n), done AS (SELECT count(*) FROM \"Walk\")\nSELECT * FROM done";

    #[test]
    fn parses_ctes() {
        let w = WithQuery::parse(Q).unwrap();
        assert!(w.recursive);
        let names: Vec<_> = w.ctes.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["parsed", "\"Walk\"", "done"]);
        assert_eq!(w.ctes[0].columns.as_deref(), Some("a, b"));
        assert_eq!(w.main_query(), "SELECT * FROM done");
        assert_eq!(w.find("walk"), Some(1));
    }

    #[test]
    fn probe_includes_previous_ctes() {
        let w = WithQuery::parse(Q).unwrap();
        let p = w.probe(1, "SELECT count(*) FROM {cte}");
        assert!(p.starts_with("WITH RECURSIVE parsed(a, b) AS"));
        assert!(p.contains("\"Walk\" AS MATERIALIZED"));
        assert!(!p.contains("done AS"));
        assert!(p.ends_with("SELECT count(*) FROM \"Walk\""));
    }

    #[test]
    fn step_plan_rewrites_self_refs() {
        let w = WithQuery::parse(Q).unwrap();
        let plan = w.step_plan(1).unwrap();
        assert!(!plan.distinct);
        assert_eq!(plan.anchor, "SELECT a, 0 AS step FROM parsed");
        assert!(plan.step.contains("FROM {prev} w"));
        assert!(plan.step.contains("w.a + 1"));
        assert!(w.step_plan(0).is_none());
    }

    #[test]
    fn create_table_as_with_and_using_key() {
        let src = "CREATE TABLE t AS WITH RECURSIVE r(k, v) USING KEY (k) AS (SELECT 1, 1 UNION SELECT k, v + 1 FROM r WHERE v < 5) SELECT * FROM r";
        let w = WithQuery::parse(src).unwrap();
        assert_eq!(w.ctes.len(), 1);
        let plan = w.step_plan(0).unwrap();
        assert!(plan.using_key && plan.distinct);
    }

    #[test]
    fn dependencies_between_ctes_and_relations() {
        let src = "WITH RECURSIVE parsed AS (SELECT lineno, ints(line) AS v FROM input),\n\
                   walk(r, c) AS (SELECT r, c FROM grid WHERE ch = '0' UNION ALL SELECT w.r, w.c FROM walk w JOIN dirs4 d ON true),\n\
                   total AS (SELECT count(*) AS n, max(p.lineno) FROM walk, parsed AS p)\n\
                   SELECT n FROM total";
        let wq = WithQuery::parse(src).unwrap();
        assert_eq!(wq.depends(0), Vec::<usize>::new());
        assert_eq!(wq.depends(1), Vec::<usize>::new(), "self-reference is recursion, not a dependency");
        assert_eq!(wq.depends(2), [0, 1]);
        assert_eq!(wq.main_depends(), [2]);
        let rel = ["input", "grid", "dirs4", "ints"];
        assert_eq!(wq.reads_relations(Some(0), &rel), ["input"], "ints(...) is a call");
        assert_eq!(wq.reads_relations(Some(1), &rel), ["grid", "dirs4"]);
        assert!(wq.reads_relations(None, &rel).is_empty());
    }

    #[test]
    fn no_with() {
        assert!(WithQuery::parse("SELECT (WITH x AS (SELECT 1) SELECT * FROM x)").is_none());
    }
}
