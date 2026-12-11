//! Statement splitting that is safe across dialects (strings, dollar quotes,
//! comments, trigger / `BEGIN ATOMIC` bodies).

use crate::lexer::{Kind, Token, tokenize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub text: String,
    /// Byte offset of the statement's first real token in the source (for error locations).
    pub offset: usize,
    /// Byte offset where `text` starts in the source (engines count lines from here).
    pub text_offset: usize,
}

/// The 1-based line of `source` an engine error points at: the engine's own `LINE n:`
/// when it reports one (DuckDB and PostgreSQL count from the start of the statement's
/// text), else the statement's first line.
pub fn error_line(source: &str, s: &Statement, msg: &str) -> usize {
    let line_of = |offset: usize| source[..offset.min(source.len())].matches('\n').count() + 1;
    msg.split("LINE ")
        .skip(1)
        .find_map(|rest| rest.split_once(':').and_then(|(n, _)| n.trim().parse::<usize>().ok()))
        .filter(|&n| n >= 1)
        .map(|n| line_of(s.text_offset) + n - 1)
        .filter(|&l| l <= source.lines().count().max(1))
        .unwrap_or_else(|| line_of(s.offset))
}

/// Split a SQL script into statements. Empty and comment-only statements are dropped.
pub fn split_statements(src: &str) -> Vec<Statement> {
    split_inner(src).0
}

/// Statements, and whether the text ends in an unterminated statement.
fn split_inner(src: &str) -> (Vec<Statement>, bool) {
    let tokens = tokenize(src);
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut block_depth = 0i32; // BEGIN..END / CASE..END depth inside CREATE TRIGGER/FUNCTION
    let mut stmt_tokens: Vec<&Token> = Vec::new();

    let flush = |from: usize, to: usize, toks: &mut Vec<&Token>, out: &mut Vec<Statement>| {
        if let Some(first) = toks.iter().find(|t| !t.is_trivia()) {
            // Text keeps leading comments; the offset points at the first real token
            // so error locations land on the statement, not on its comment header.
            let raw = &src[from..to];
            let text_offset = from + (raw.len() - raw.trim_start().len());
            out.push(Statement { text: raw.trim().to_string(), offset: first.start, text_offset });
        }
        toks.clear();
    };

    for tok in &tokens {
        if tok.is_punct(';') && block_depth <= 0 {
            flush(start, tok.start, &mut stmt_tokens, &mut out);
            start = tok.end;
            block_depth = 0;
            continue;
        }
        stmt_tokens.push(tok);
        if tok.kind == Kind::Word && needs_block_tracking(src, &stmt_tokens) {
            let w = tok.text(src);
            if w.eq_ignore_ascii_case("begin") || w.eq_ignore_ascii_case("case") {
                block_depth += 1;
            } else if w.eq_ignore_ascii_case("end") {
                block_depth -= 1;
            }
        }
    }
    let before = out.len();
    flush(start, src.len(), &mut stmt_tokens, &mut out);
    let open = out.len() > before;
    (out, open)
}

/// True when the statement so far is a `CREATE ... TRIGGER|FUNCTION|PROCEDURE`, whose
/// bodies may contain semicolons inside BEGIN ... END.
fn needs_block_tracking(src: &str, toks: &[&Token]) -> bool {
    let mut words = toks.iter().filter(|t| t.kind == Kind::Word);
    match words.next() {
        Some(t) if t.text(src).eq_ignore_ascii_case("create") => {}
        _ => return false,
    }
    toks.iter().filter(|t| t.kind == Kind::Word).take(8).any(|t| {
        let w = t.text(src);
        w.eq_ignore_ascii_case("trigger") || w.eq_ignore_ascii_case("function") || w.eq_ignore_ascii_case("procedure")
    })
}

/// Whether the text ends with a top-level `;` (used by the REPL to know when a
/// multi-line statement is complete).
pub fn is_complete(src: &str) -> bool {
    !split_inner(src).1
}

/// Quote a string as a SQL literal (`'` doubled). Valid in every engine we target.
pub fn quote_literal(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Quote an identifier with double quotes.
pub fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        split_statements(src).into_iter().map(|s| s.text).collect()
    }

    #[test]
    fn splits_basic() {
        assert_eq!(texts("SELECT 1; SELECT 2;\n-- trailing\n"), vec!["SELECT 1", "SELECT 2"]);
        assert_eq!(texts("SELECT 'a;b'; SELECT $$x;y$$"), vec!["SELECT 'a;b'", "SELECT $$x;y$$"]);
        assert_eq!(texts("  ;; -- nothing\n; "), Vec::<String>::new());
    }

    #[test]
    fn keeps_trigger_bodies_whole() {
        let src = "CREATE TRIGGER t AFTER INSERT ON x BEGIN INSERT INTO y VALUES (CASE WHEN 1 THEN 2 END); UPDATE z SET a = 1; END; SELECT 1;";
        let t = texts(src);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[0].ends_with("END"));
    }

    #[test]
    fn case_outside_create_is_ignored() {
        assert_eq!(texts("SELECT CASE WHEN 1 THEN 2 END; SELECT 3").len(), 2);
    }

    #[test]
    fn completeness() {
        assert!(is_complete("SELECT 1;"));
        assert!(is_complete("SELECT 1; -- done"));
        assert!(!is_complete("SELECT 1"));
        assert!(!is_complete("SELECT ';'"));
        assert!(!is_complete("CREATE TRIGGER t AFTER INSERT ON x BEGIN SELECT 1;"));
    }

    #[test]
    fn offsets_point_at_statement() {
        let src = "SELECT 1;\n\n  -- why\n  SELECT 2";
        let s = split_statements(src);
        assert_eq!(&src[s[1].offset..s[1].offset + 8], "SELECT 2");
        assert!(s[1].text.starts_with("-- why"));
    }
}
