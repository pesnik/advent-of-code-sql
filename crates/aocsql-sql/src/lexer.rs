//! A small, dialect-agnostic SQL lexer.
//!
//! It deliberately does *not* try to understand SQL grammar: it only needs to know
//! where strings, quoted identifiers, comments and punctuation are, so that the
//! statement splitter, the CTE inspector and the recursive-CTE stepper can work on
//! DuckDB, PostgreSQL, SQLite (and whatever syntax those engines add next) without
//! a full parser that would lag behind the engines.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Identifier or keyword.
    Word,
    /// `"ident"` or `` `ident` ``.
    QuotedIdent,
    /// `'...'`, `E'...'`, `$tag$...$tag$`.
    Str,
    Number,
    Comment,
    Space,
    Punct(char),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

impl Token {
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }

    pub fn is_trivia(&self) -> bool {
        matches!(self.kind, Kind::Space | Kind::Comment)
    }

    pub fn is_word(&self, src: &str, word: &str) -> bool {
        self.kind == Kind::Word && self.text(src).eq_ignore_ascii_case(word)
    }

    pub fn is_punct(&self, c: char) -> bool {
        self.kind == Kind::Punct(c)
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || (!c.is_ascii() && !c.is_whitespace())
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$' || (!c.is_ascii() && !c.is_whitespace())
}

pub fn tokenize(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;

    let char_at = |i: usize| src[i..].chars().next();

    while i < src.len() {
        let start = i;
        let c = char_at(i).unwrap();
        let kind;

        if c.is_whitespace() {
            while let Some(c) = char_at(i) {
                if !c.is_whitespace() {
                    break;
                }
                i += c.len_utf8();
            }
            kind = Kind::Space;
        } else if src[i..].starts_with("--") {
            i = src[i..].find('\n').map_or(src.len(), |n| i + n);
            kind = Kind::Comment;
        } else if src[i..].starts_with("/*") {
            // Nested block comments (PostgreSQL and DuckDB allow nesting).
            let mut depth = 0usize;
            while i < src.len() {
                if src[i..].starts_with("/*") {
                    depth += 1;
                    i += 2;
                } else if src[i..].starts_with("*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += char_at(i).unwrap().len_utf8();
                }
            }
            kind = Kind::Comment;
        } else if c == '\'' {
            i = scan_quoted(src, i, b'\'', false);
            kind = Kind::Str;
        } else if c == '"' || c == '`' {
            i = scan_quoted(src, i, c as u8, false);
            kind = Kind::QuotedIdent;
        } else if c == '$' {
            if let Some(end) = scan_dollar(src, i) {
                i = end;
                kind = Kind::Str;
            } else {
                i += 1;
                kind = Kind::Punct('$');
            }
        } else if c.is_ascii_digit() || (c == '.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            while i < src.len() {
                let b = bytes[i];
                if b.is_ascii_alphanumeric() || b == b'.' || b == b'_' {
                    // exponent sign: 1e-5
                    if (b == b'e' || b == b'E')
                        && matches!(bytes.get(i + 1), Some(b'+' | b'-'))
                        && bytes.get(i + 2).is_some_and(u8::is_ascii_digit)
                    {
                        i += 2;
                    }
                    i += 1;
                } else {
                    break;
                }
            }
            kind = Kind::Number;
        } else if is_ident_start(c) {
            while let Some(c) = char_at(i) {
                if !is_ident_continue(c) {
                    break;
                }
                i += c.len_utf8();
            }
            let word = &src[start..i];
            // Prefixed string literals: E'..' (backslash escapes), X'..', B'..', N'..', U&'..'
            if bytes.get(i) == Some(&b'\'') && word.len() == 1 {
                let backslash = word.eq_ignore_ascii_case("e");
                i = scan_quoted(src, i, b'\'', backslash);
                kind = Kind::Str;
            } else {
                kind = Kind::Word;
            }
        } else {
            i += c.len_utf8();
            kind = Kind::Punct(c);
        }

        tokens.push(Token { kind, start, end: i });
    }
    tokens
}

/// Scan a quoted run starting at `i` (which holds the quote). Doubling the quote escapes it.
fn scan_quoted(src: &str, mut i: usize, quote: u8, backslash: bool) -> usize {
    let bytes = src.as_bytes();
    i += 1;
    while i < bytes.len() {
        let b = bytes[i];
        if backslash && b == b'\\' {
            i += 2;
            continue;
        }
        if b == quote {
            if bytes.get(i + 1) == Some(&quote) {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    bytes.len().min(i)
}

/// `$tag$ ... $tag$` (tag may be empty). Returns None if this `$` doesn't open one.
fn scan_dollar(src: &str, i: usize) -> Option<usize> {
    let rest = &src[i + 1..];
    let tag_len = rest
        .char_indices()
        .take_while(|&(n, c)| if n == 0 { c.is_alphabetic() || c == '_' } else { c.is_alphanumeric() || c == '_' })
        .map(|(n, c)| n + c.len_utf8())
        .last()
        .unwrap_or(0);
    if !rest[tag_len..].starts_with('$') {
        return None;
    }
    let delim = &src[i..i + tag_len + 2];
    let body_start = i + delim.len();
    let end = src[body_start..].find(delim).map_or(src.len(), |n| body_start + n + delim.len());
    Some(end)
}

/// Indices (into `tokens`) of non-trivia tokens.
pub fn significant(tokens: &[Token]) -> Vec<usize> {
    tokens.iter().enumerate().filter(|(_, t)| !t.is_trivia()).map(|(i, _)| i).collect()
}

/// Normalize an identifier token for comparison: unquote quoted identifiers,
/// lowercase bare words (SQL folds unquoted identifiers).
pub fn ident_key(src: &str, tok: &Token) -> Option<String> {
    match tok.kind {
        Kind::Word => Some(tok.text(src).to_lowercase()),
        Kind::QuotedIdent => {
            let t = tok.text(src);
            let q = &t[..1];
            let inner = t.get(1..t.len().saturating_sub(1)).unwrap_or("");
            Some(inner.replace(&format!("{q}{q}"), q).to_lowercase())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<(Kind, &str)> {
        tokenize(src).iter().filter(|t| t.kind != Kind::Space).map(|t| (t.kind, t.text(src))).collect()
    }

    #[test]
    fn strings_comments_and_idents() {
        let src = "SELECT 'a;''b', \"x\"\"y\", E'\\';' -- c;\n/* a /* nested; */ b */ $$;$$, $f$ ; $f$, $1";
        let k = kinds(src);
        assert_eq!(k[0], (Kind::Word, "SELECT"));
        assert_eq!(k[1], (Kind::Str, "'a;''b'"));
        assert_eq!(k[3], (Kind::QuotedIdent, "\"x\"\"y\""));
        assert_eq!(k[5], (Kind::Str, "E'\\';'"));
        assert_eq!(k[6].0, Kind::Comment);
        assert_eq!(k[7], (Kind::Comment, "/* a /* nested; */ b */"));
        assert_eq!(k[8], (Kind::Str, "$$;$$"));
        assert_eq!(k[10], (Kind::Str, "$f$ ; $f$"));
        assert_eq!(k[12], (Kind::Punct('$'), "$"));
        assert_eq!(k[13], (Kind::Number, "1"));
    }

    #[test]
    fn numbers_and_unicode() {
        let k = kinds("1.5e-3 .5 0xff naïve λ");
        assert_eq!(k[0], (Kind::Number, "1.5e-3"));
        assert_eq!(k[1], (Kind::Number, ".5"));
        assert_eq!(k[2], (Kind::Number, "0xff"));
        assert_eq!(k[3], (Kind::Word, "naïve"));
        assert_eq!(k[4], (Kind::Word, "λ"));
    }

    #[test]
    fn unterminated_is_lenient() {
        let k = kinds("SELECT 'abc");
        assert_eq!(k[1], (Kind::Str, "'abc"));
    }
}
