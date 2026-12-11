//! The SQL side of aocsql, with no dependencies, so the native tool and the browser
//! edition (compiled to WebAssembly) share it exactly:
//!
//! * [`lexer`] — a forgiving SQL tokenizer (comments, strings, dollar quotes)
//! * [`sql`]   — statement splitting, quoting, mapping engine errors to source lines
//! * [`cte`]   — `WITH` analysis: per-CTE probes and recursive-CTE stepping plans
//! * [`techniques`] — the techniques a solution uses, detected from its tokens
//! * [`viz`]   — results that are grids, rendered as pictures

pub mod cte;
pub mod lexer;
pub mod sql;
pub mod techniques;
pub mod viz;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueryResult {
    pub columns: Vec<String>,
    /// Text rendering of each value; None is SQL NULL.
    pub rows: Vec<Vec<Option<String>>>,
    /// True when more rows existed than were fetched.
    pub truncated: bool,
}

impl QueryResult {
    pub fn scalar(&self) -> Option<&str> {
        self.rows.first().and_then(|r| r.first()).and_then(|v| v.as_deref())
    }
}
