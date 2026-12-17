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
    /// Double-quoted string + char indices of escaped `{` / `}` that must stay literal
    Str(String, Vec<usize>),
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
    pub line: usize,
    pub col: usize,
}

/// All 36 reserved keywords from SPEC §2.3
fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "let" | "live" | "auto" | "fn" | "return" | "if" | "else" | "for" | "in" | "by"
            | "match" | "when" | "load" | "stream" | "action" | "instant" | "reload" | "shape"
            | "wait" | "remember" | "before" | "after" | "group" | "layout" | "proxy" | "deny"
            | "reply" | "use" | "input" | "event" | "true" | "false" | "none" | "and" | "or"
            | "not"
    )
}

pub fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    tokenize_at(source, 1, 1)
}

pub fn tokenize_at(source: &str, start_line: usize, start_col: usize) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = source.chars().collect();
    let len = chars.len();
    let mut i = 0;
    let mut line = start_line;
    let mut col = start_col;
    let mut tokens = Vec::new();

    let advance = |i: &mut usize, line: &mut usize, col: &mut usize| -> char {
        let ch = chars[*i];
        *i += 1;
        if ch == '\n' {
            *line += 1;
            *col = 1;
        } else {
            *col += 1;
        }
        ch
    };

    while i < len {
        let ch = chars[i];
        let sl = line;
        let sc = col;

        if matches!(ch, ' ' | '\t' | '\r') {
            advance(&mut i, &mut line, &mut col);
            continue;
        }

        // Significant statement terminators: `\n` and `;`
        if ch == '\n' || ch == ';' {
            advance(&mut i, &mut line, &mut col);
            if !matches!(tokens.last().map(|t: &Token| &t.kind), Some(TokenKind::Newline)) {
                tokens.push(Token { kind: TokenKind::Newline, line: sl, col: sc });
            }
            continue;
        }

        // Line comment (do not consume `\n` so statement termination is preserved)
        if ch == '/' && i + 1 < len && chars[i + 1] == '/' {
            while i < len && chars[i] != '\n' {
                advance(&mut i, &mut line, &mut col);
            }
            continue;
        }

        // Block comment — must be properly closed with `*/`
        if ch == '/' && i + 1 < len && chars[i + 1] == '*' {
            advance(&mut i, &mut line, &mut col);
            advance(&mut i, &mut line, &mut col);
            let mut closed = false;
            let mut saw_newline = false;
            while i + 1 < len {
                if chars[i] == '*' && chars[i + 1] == '/' {
                    advance(&mut i, &mut line, &mut col);
                    advance(&mut i, &mut line, &mut col);
                    closed = true;
                    break;
                }
                if chars[i] == '\n' {
                    saw_newline = true;
                }
                advance(&mut i, &mut line, &mut col);
            }
            if !closed {
                return Err(format!("Unclosed block comment at {sl}:{sc}"));
            }
            if saw_newline && !matches!(tokens.last().map(|t: &Token| &t.kind), Some(TokenKind::Newline)) {
                tokens.push(Token { kind: TokenKind::Newline, line, col });
            }
            continue;
        }

        // Strings
        if ch == '"' || ch == '\'' {
            let quote = advance(&mut i, &mut line, &mut col);
            let mut raw = String::new();
            let mut escaped_braces = Vec::new();
            let mut char_pos = 0usize;
            while i < len && chars[i] != quote {
                if chars[i] == '\\' {
                    advance(&mut i, &mut line, &mut col);
                    if i < len {
                        let esc = advance(&mut i, &mut line, &mut col);
                        match esc {
                            'n' => raw.push('\n'),
                            't' => raw.push('\t'),
                            'r' => raw.push('\r'),
                            '"' => raw.push('"'),
                            '\'' => raw.push('\''),
                            '\\' => raw.push('\\'),
                            '{' | '}' if quote == '"' => {
                                escaped_braces.push(char_pos);
                                raw.push(esc);
                            }
                            other => raw.push(other),
                        }
                        char_pos += 1;
                    }
                } else {
                    raw.push(advance(&mut i, &mut line, &mut col));
                    char_pos += 1;
                }
            }
            if i >= len || chars[i] != quote {
                return Err(format!("Unclosed string at {sl}:{sc}"));
            }
            advance(&mut i, &mut line, &mut col);
            let kind = if quote == '"' {
                TokenKind::Str(raw, escaped_braces)
            } else {
                TokenKind::RawStr(raw)
            };
            tokens.push(Token { kind, line: sl, col: sc });
            continue;
        }

        // Numbers (including scientific notation `1e3`, `1.5e-2`) & Durations (`150ms`, `30s`, `5m`)
        if ch.is_ascii_digit() {
            let mut num_str = String::new();
            let mut seen_dot = false;
            while i < len {
                if chars[i].is_ascii_digit() {
                    num_str.push(advance(&mut i, &mut line, &mut col));
                } else if chars[i] == '.' && !seen_dot && i + 1 < len && chars[i + 1].is_ascii_digit() {
                    seen_dot = true;
                    num_str.push(advance(&mut i, &mut line, &mut col));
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
                    num_str.push(advance(&mut i, &mut line, &mut col)); // e/E
                    if i < len && (chars[i] == '+' || chars[i] == '-') {
                        num_str.push(advance(&mut i, &mut line, &mut col));
                    }
                    while i < len && chars[i].is_ascii_digit() {
                        num_str.push(advance(&mut i, &mut line, &mut col));
                    }
                }
            }

            let base: f64 = num_str
                .parse()
                .map_err(|_| format!("Invalid number '{num_str}' at {sl}:{sc}"))?;
            let val = if i + 1 < len
                && chars[i] == 'm'
                && chars[i + 1] == 's'
                && (i + 2 >= len || !(chars[i + 2].is_ascii_alphanumeric() || chars[i + 2] == '_'))
            {
                advance(&mut i, &mut line, &mut col);
                advance(&mut i, &mut line, &mut col);
                base
            } else if i < len
                && chars[i] == 's'
                && (i + 1 >= len || !(chars[i + 1].is_ascii_alphanumeric() || chars[i + 1] == '_'))
            {
                advance(&mut i, &mut line, &mut col);
                base * 1000.0
            } else if i < len
                && chars[i] == 'm'
                && (i + 1 >= len || !(chars[i + 1].is_ascii_alphanumeric() || chars[i + 1] == '_'))
            {
                advance(&mut i, &mut line, &mut col);
                base * 60_000.0
            } else {
                base
            };
            tokens.push(Token { kind: TokenKind::Number(val), line: sl, col: sc });
            continue;
        }

        // Identifiers & Keywords
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let mut id = String::new();
            while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                id.push(advance(&mut i, &mut line, &mut col));
            }
            let kind = if is_keyword(&id) {
                TokenKind::Kw(id)
            } else {
                TokenKind::Ident(id)
            };
            tokens.push(Token { kind, line: sl, col: sc });
            continue;
        }

        // Two-character operators
        if i + 1 < len {
            let two: String = [ch, chars[i + 1]].iter().collect();
            if matches!(
                two.as_str(),
                "==" | "!=" | "<=" | ">=" | "&&" | "||" | "??" | "?." | "=>" | "+=" | "-=" | "*=" | "/="
            ) {
                advance(&mut i, &mut line, &mut col);
                advance(&mut i, &mut line, &mut col);
                tokens.push(Token { kind: TokenKind::Op(two), line: sl, col: sc });
                continue;
            }
        }

        // Single-character punctuation/operators
        if "+-*/%<>=!?:.,()[]{}".contains(ch) {
            advance(&mut i, &mut line, &mut col);
            tokens.push(Token { kind: TokenKind::Punct(ch), line: sl, col: sc });
            continue;
        }

        return Err(format!("Unexpected character '{ch}' at {sl}:{sc}"));
    }

    tokens.push(Token { kind: TokenKind::Eof, line, col });
    Ok(tokens)
}
