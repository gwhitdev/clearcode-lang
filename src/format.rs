//! A conservative formatter: it changes only whitespace that cannot change
//! what a program means.
//!
//! - Each line is indented by its bracket depth, plus one level for a line
//!   that continues the previous one (it starts with `.`, `?.`, `?` or `:`,
//!   or the previous line ends with an operator).
//! - Trailing whitespace is removed, runs of blank lines become one blank
//!   line, blank lines at the start are removed, and the file ends with
//!   exactly one newline.
//! - Spacing inside a line is left as written.
//! - Lines inside a multi-line string or block comment are left exactly as
//!   written: in a string, whitespace is part of the value.
//!
//! The result always has the same tokens as the input; `format` checks this
//! and refuses to change anything if it ever does not.

use crate::ast::Span;
use crate::lexer::{tokenize, Token, TokenKind};
use crate::parser::parse;
use crate::source::SyntaxError;

#[derive(Debug, Clone, PartialEq)]
pub struct FormatOptions {
    /// One level of indentation, e.g. two spaces or a tab.
    pub indent: String,
}

impl Default for FormatOptions {
    fn default() -> Self {
        FormatOptions { indent: "  ".into() }
    }
}

/// Format a program. Code that does not parse is an error: the formatter does
/// not guess at the layout of broken code.
pub fn format(source: &str, options: &FormatOptions) -> Result<String, SyntaxError> {
    parse(source)?;
    let tokens = tokenize(source)?;
    let formatted = layout(source, &tokens, options);
    // Safety net: whitespace changes must never change the tokens.
    match tokenize(&formatted) {
        Ok(after) if same_tokens(&tokens, &after) => Ok(formatted),
        _ => Ok(source.to_string()),
    }
}

/// The same tokens, apart from line breaks at the start and end of the file
/// (which have no meaning: removing leading blank lines and adding a final
/// newline is allowed).
fn same_tokens(a: &[Token], b: &[Token]) -> bool {
    fn core(t: &[Token]) -> &[Token] {
        let is_edge = |t: &Token| matches!(t.kind, TokenKind::Newline | TokenKind::Eof);
        let start = t.iter().position(|t| !is_edge(t)).unwrap_or(t.len());
        let end = t.iter().rposition(|t| !is_edge(t)).map_or(start, |i| i + 1);
        &t[start..end]
    }
    // String tokens hold source offsets, which move when indentation
    // changes: compare their text, not their positions.
    fn same(x: &TokenKind, y: &TokenKind) -> bool {
        match (x, y) {
            (
                TokenKind::Str { text: a, escaped_braces: ea, .. },
                TokenKind::Str { text: b, escaped_braces: eb, .. },
            ) => a == b && ea == eb,
            _ => x == y,
        }
    }
    let (a, b) = (core(a), core(b));
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(&x.kind, &y.kind))
}

/// Spans of the text that must not be touched: multi-line strings and block
/// comments. Comments sit in the gaps between tokens, where only whitespace
/// and comments can be.
fn verbatim_spans(source: &str, tokens: &[Token]) -> Vec<Span> {
    let mut spans: Vec<Span> = tokens
        .iter()
        .filter(|t| matches!(t.kind, TokenKind::Str { .. } | TokenKind::RawStr(_)))
        .map(|t| t.span)
        .collect();
    let mut gap_start = 0;
    for t in tokens {
        let gap = &source[gap_start..t.span.start];
        let mut i = 0;
        while let Some(found) = gap[i..].find("/*").map(|j| i + j) {
            // A `/*` after `//` on the same line is part of the line comment.
            let line_start = gap[..found].rfind('\n').map_or(0, |n| n + 1);
            if gap[line_start..found].contains("//") {
                i = found + 2;
                continue;
            }
            let end = gap[found + 2..].find("*/").map_or(gap.len(), |j| found + 2 + j + 2);
            spans.push(Span::new(gap_start + found, gap_start + end));
            i = end;
        }
        gap_start = gap_start.max(t.span.end);
    }
    spans
}

/// Whether a line ending in this token continues on the next line.
fn continues(kind: &TokenKind) -> bool {
    match kind {
        TokenKind::Op(op) => op != "?.",
        TokenKind::Punct(c) => "+-*/%<>=!?:".contains(*c),
        TokenKind::Kw(k) => k == "and" || k == "or" || k == "not",
        _ => false,
    }
}

/// Whether a line starting with this token continues the previous line.
fn continuation_start(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Punct('.' | '?' | ':')) || matches!(kind, TokenKind::Op(o) if o == "?.")
}

fn layout(source: &str, tokens: &[Token], options: &FormatOptions) -> String {
    let verbatim = verbatim_spans(source, tokens);
    let eol = if source.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(source.len());
    let mut blank_run = 0usize;
    let mut wrote_line = false;
    let mut depth: usize = 0;
    let mut next_token = 0usize;
    let mut prev_line_last: Option<&TokenKind> = None;

    let mut line_start = 0;
    for raw_line in source.split_inclusive('\n') {
        let line_end = line_start + raw_line.len();
        let line = raw_line.trim_end_matches(['\n', '\r']);
        // Tokens that start on this line (newline tokens excluded).
        let first = next_token;
        while next_token < tokens.len() && tokens[next_token].span.start < line_end {
            next_token += 1;
        }
        let line_tokens: Vec<&Token> = tokens[first..next_token]
            .iter()
            .filter(|t| !matches!(t.kind, TokenKind::Newline | TokenKind::Eof))
            .collect();

        let inside_verbatim = verbatim.iter().any(|s| s.start < line_start && line_start < s.end);
        if inside_verbatim {
            // Part of a multi-line string or block comment: keep it exactly.
            out.push_str(line);
            out.push_str(eol);
            blank_run = 0;
            wrote_line = true;
        } else if line.trim().is_empty() {
            blank_run += 1;
        } else {
            if wrote_line && blank_run > 0 {
                out.push_str(eol);
            }
            blank_run = 0;
            let mut level = depth;
            if let Some(t) = line_tokens.first() {
                if matches!(t.kind, TokenKind::Punct(')' | ']' | '}')) {
                    level = level.saturating_sub(1);
                } else if continuation_start(&t.kind) || prev_line_last.is_some_and(continues) {
                    level += 1;
                }
            }
            for _ in 0..level {
                out.push_str(&options.indent);
            }
            // A line whose end is inside a multi-line string or comment keeps
            // its trailing whitespace: it is part of that string or comment.
            let ends_inside = verbatim.iter().any(|s| s.start < line_start + line.len() && line_start + line.len() < s.end);
            let body = line.trim_start();
            out.push_str(if ends_inside { body } else { body.trim_end() });
            out.push_str(eol);
            wrote_line = true;
        }

        for t in &line_tokens {
            match t.kind {
                TokenKind::Punct('(' | '[' | '{') => depth += 1,
                TokenKind::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if let Some(t) = line_tokens.last() {
            prev_line_last = Some(&t.kind);
        }
        line_start = line_end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(src: &str) -> String {
        format(src, &FormatOptions::default()).unwrap()
    }

    #[test]
    fn indents_by_bracket_depth_and_continuation() {
        let src = "\n\nfn f(list) {\nlet t = [\n1,\n2\n]\n    return list\n.filter(x => x > 1)\n.length +\n1\n}   \n\n\n\nlet m = match 1 {\n1 => \"one\"\n_ => \"other\"\n}";
        let want = "fn f(list) {\n  let t = [\n    1,\n    2\n  ]\n  return list\n    .filter(x => x > 1)\n    .length +\n    1\n}\n\nlet m = match 1 {\n  1 => \"one\"\n  _ => \"other\"\n}\n";
        assert_eq!(fmt(src), want);
        assert_eq!(fmt(want), want, "formatting is idempotent");
    }

    #[test]
    fn keeps_multi_line_strings_and_block_comments_exactly() {
        let src = "if true {\nlet s = \"line one   \n   line two\"\n/* a\n      b   */\nlet t = 1 // keep   /* not a block */\n}\n";
        let want = "if true {\n  let s = \"line one   \n   line two\"\n  /* a\n      b   */\n  let t = 1 // keep   /* not a block */\n}\n";
        assert_eq!(fmt(src), want);
    }

    #[test]
    fn uses_the_indent_option_and_keeps_crlf() {
        let opts = FormatOptions { indent: "\t".into() };
        assert_eq!(format("if true {\r\nprint(1)\r\n}", &opts).unwrap(), "if true {\r\n\tprint(1)\r\n}\r\n");
    }

    #[test]
    fn refuses_code_that_does_not_parse() {
        assert!(format("let x = (1", &FormatOptions::default()).is_err());
    }

    #[test]
    fn the_example_programs_are_formatted() {
        let src = include_str!("../examples/hello.clear");
        assert_eq!(fmt(src), src);
    }
}
