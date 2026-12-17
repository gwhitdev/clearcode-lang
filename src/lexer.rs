//! ClearCode Lexer (v0.3, Rust)
//!
//! - Emits significant `Newline` tokens (SPEC §1.5)
//! - Reserves all 36 SPEC §2.3 keywords
//! - Supports scientific notation (`1e3`, `1.5e-2`) and durations (`150ms`, `30s`, `5m`)
//! - Rejects unclosed block comments (`/* ...`)
//! - Preserves escaped braces (`\{`, `\}`) in double-quoted strings for lossless interpolation

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Number(f64),
    /// Double-quoted string, after escapes are processed.
    Str {
        text: String,
        /// Char indices (in `text`) of escaped `{` / `}` that must stay literal.
        escaped_braces: Vec<usize>,
        /// Source byte offset of each char of `text`, plus one more entry: the
        /// offset of the closing quote. Lets `{expr}` parts get source spans.
        offsets: Vec<usize>,
    },
    RawStr(String),
    Ident(String),
    Kw(String),
    Op(String),
    Punct(char),
    Newline,
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

use crate::ast::Span;
use crate::source::{LineIndex, SyntaxError};

/// All 36 reserved keywords from SPEC §2.3
pub fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "let" | "live" | "auto" | "fn" | "return" | "if" | "else" | "for" | "in" | "by"
            | "match" | "when" | "load" | "stream" | "action" | "instant" | "reload" | "shape"
            | "wait" | "remember" | "before" | "after" | "group" | "layout" | "proxy" | "deny"
            | "reply" | "use" | "input" | "event" | "true" | "false" | "none" | "and" | "or"
            | "not"
    )
}

pub fn tokenize(source: &str) -> Result<Vec<Token>, SyntaxError> {
    let index = LineIndex::new(source);
    let mut offsets: Vec<usize> = source.char_indices().map(|(i, _)| i).collect();
    offsets.push(source.len());
    tokenize_mapped(source, &offsets, &index)
}

/// Tokenize `text`, whose char `i` is at source byte offset `offsets[i]`
/// (`offsets` has one extra entry for the end). For the whole source this is
/// just the char offsets; for an interpolated `{expr}` it maps the expression,
/// after escape processing, back to where it is written in the source.
pub(crate) fn tokenize_mapped(
    text: &str,
    offsets: &[usize],
    index: &LineIndex,
) -> Result<Vec<Token>, SyntaxError> {
    let chars: Vec<char> = text.chars().collect();
    debug_assert_eq!(offsets.len(), chars.len() + 1);
    let len = chars.len();
    let span = |from: usize, to: usize| Span::new(offsets[from], offsets[to]);
    let err = |msg: String, from: usize, to: usize| SyntaxError::new(msg, Span::new(offsets[from], offsets[to]), index);
    let mut i = 0;
    let mut tokens: Vec<Token> = Vec::new();

    while i < len {
        let ch = chars[i];
        let start = i;

        if matches!(ch, ' ' | '\t' | '\r') {
            i += 1;
            continue;
        }

        // Significant statement terminators: `\n` and `;`
        if ch == '\n' || ch == ';' {
            i += 1;
            if !matches!(tokens.last().map(|t| &t.kind), Some(TokenKind::Newline)) {
                tokens.push(Token { kind: TokenKind::Newline, span: span(start, i) });
            }
            continue;
        }

        // Line comment (do not consume `\n` so statement termination is preserved)
        if ch == '/' && i + 1 < len && chars[i + 1] == '/' {
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        // Block comment — must be properly closed with `*/`
        if ch == '/' && i + 1 < len && chars[i + 1] == '*' {
            i += 2;
            let mut closed = false;
            let mut saw_newline = false;
            while i + 1 < len {
                if chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    closed = true;
                    break;
                }
                if chars[i] == '\n' {
                    saw_newline = true;
                }
                i += 1;
            }
            if !closed {
                return Err(err("Unclosed block comment".into(), start, start + 2));
            }
            if saw_newline && !matches!(tokens.last().map(|t| &t.kind), Some(TokenKind::Newline)) {
                tokens.push(Token { kind: TokenKind::Newline, span: span(i, i) });
            }
            continue;
        }

        // Strings
        if ch == '"' || ch == '\'' {
            let quote = ch;
            i += 1;
            let mut raw = String::new();
            let mut escaped_braces = Vec::new();
            let mut char_offsets = Vec::new();
            while i < len && chars[i] != quote {
                char_offsets.push(offsets[i]);
                if chars[i] == '\\' {
                    i += 1;
                    if i < len {
                        let esc = chars[i];
                        i += 1;
                        match esc {
                            'n' => raw.push('\n'),
                            't' => raw.push('\t'),
                            'r' => raw.push('\r'),
                            '"' => raw.push('"'),
                            '\'' => raw.push('\''),
                            '\\' => raw.push('\\'),
                            '{' | '}' if quote == '"' => {
                                escaped_braces.push(char_offsets.len() - 1);
                                raw.push(esc);
                            }
                            other => raw.push(other),
                        }
                    } else {
                        // A lone trailing backslash: nothing to escape.
                        char_offsets.pop();
                    }
                } else {
                    raw.push(chars[i]);
                    i += 1;
                }
            }
            if i >= len || chars[i] != quote {
                return Err(err("Unclosed string".into(), start, start + 1));
            }
            char_offsets.push(offsets[i]); // closing quote
            i += 1;
            let kind = if quote == '"' {
                TokenKind::Str { text: raw, escaped_braces, offsets: char_offsets }
            } else {
                TokenKind::RawStr(raw)
            };
            tokens.push(Token { kind, span: span(start, i) });
            continue;
        }

        // Numbers (including scientific notation `1e3`, `1.5e-2`) & Durations (`150ms`, `30s`, `5m`)
        if ch.is_ascii_digit() {
            let mut num_str = String::new();
            let mut seen_dot = false;
            while i < len {
                if chars[i].is_ascii_digit() {
                    num_str.push(chars[i]);
                    i += 1;
                } else if chars[i] == '.' && !seen_dot && i + 1 < len && chars[i + 1].is_ascii_digit() {
                    seen_dot = true;
                    num_str.push(chars[i]);
                    i += 1;
                } else {
                    break;
                }
            }
            // Optional scientific notation exponent `e[+-]?digits`
            if i < len && (chars[i] == 'e' || chars[i] == 'E') {
                let mut look = i + 1;
                if look < len && (chars[look] == '+' || chars[look] == '-') {
                    look += 1;
                }
                if look < len && chars[look].is_ascii_digit() {
                    num_str.push(chars[i]); // e/E
                    i += 1;
                    if i < len && (chars[i] == '+' || chars[i] == '-') {
                        num_str.push(chars[i]);
                        i += 1;
                    }
                    while i < len && chars[i].is_ascii_digit() {
                        num_str.push(chars[i]);
                        i += 1;
                    }
                }
            }

            let base: f64 = num_str
                .parse()
                .map_err(|_| err(format!("Invalid number '{num_str}'"), start, i))?;
            let ends_word = |at: usize| at >= len || !(chars[at].is_ascii_alphanumeric() || chars[at] == '_');
            let val = if i + 1 < len && chars[i] == 'm' && chars[i + 1] == 's' && ends_word(i + 2) {
                i += 2;
                base
            } else if i < len && chars[i] == 's' && ends_word(i + 1) {
                i += 1;
                base * 1000.0
            } else if i < len && chars[i] == 'm' && ends_word(i + 1) {
                i += 1;
                base * 60_000.0
            } else {
                base
            };
            tokens.push(Token { kind: TokenKind::Number(val), span: span(start, i) });
            continue;
        }

        // Identifiers & Keywords
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let mut id = String::new();
            while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                id.push(chars[i]);
                i += 1;
            }
            let kind = if is_keyword(&id) { TokenKind::Kw(id) } else { TokenKind::Ident(id) };
            tokens.push(Token { kind, span: span(start, i) });
            continue;
        }

        // Two-character operators
        if i + 1 < len {
            let two: String = [ch, chars[i + 1]].iter().collect();
            if matches!(
                two.as_str(),
                "==" | "!=" | "<=" | ">=" | "&&" | "||" | "??" | "?." | "=>" | "+=" | "-=" | "*=" | "/="
            ) {
                i += 2;
                tokens.push(Token { kind: TokenKind::Op(two), span: span(start, i) });
                continue;
            }
        }

        // Single-character punctuation/operators
        if "+-*/%<>=!?:.,()[]{}".contains(ch) {
            i += 1;
            tokens.push(Token { kind: TokenKind::Punct(ch), span: span(start, i) });
            continue;
        }

        return Err(err(format!("Unexpected character '{ch}'"), start, start + 1));
    }

    tokens.push(Token { kind: TokenKind::Eof, span: span(len, len) });
    Ok(tokens)
}

/// A short description of a token for error messages.
pub fn describe(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Number(_) => "a number".into(),
        TokenKind::Str { .. } | TokenKind::RawStr(_) => "a string".into(),
        TokenKind::Ident(name) => format!("'{name}'"),
        TokenKind::Kw(k) => format!("keyword '{k}'"),
        TokenKind::Op(op) => format!("'{op}'"),
        TokenKind::Punct(c) => format!("'{c}'"),
        TokenKind::Newline => "end of line".into(),
        TokenKind::Eof => "end of file".into(),
    }
}
