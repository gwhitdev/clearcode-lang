//! ClearCode Lexer (v0.2, Rust)

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Number(f64),
    Str(String),
    RawStr(String),
    Ident(String),
    Kw(String),
    Op(String),
    Punct(char),
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub col: usize,
}

fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "let" | "fn" | "return" | "if" | "else" | "for" | "in" | "match"
            | "true" | "false" | "none" | "and" | "or" | "not"
    )
}

pub fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = source.chars().collect();
    let len = chars.len();
    let mut i = 0;
    let mut line = 1;
    let mut col = 1;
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

        if matches!(ch, ' ' | '\t' | '\r' | '\n' | ';') {
            advance(&mut i, &mut line, &mut col);
            continue;
        }

        // Line comment
        if ch == '/' && i + 1 < len && chars[i + 1] == '/' {
            while i < len && chars[i] != '\n' {
                advance(&mut i, &mut line, &mut col);
            }
            continue;
        }

        // Block comment
        if ch == '/' && i + 1 < len && chars[i + 1] == '*' {
            advance(&mut i, &mut line, &mut col);
            advance(&mut i, &mut line, &mut col);
            while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '/') {
                advance(&mut i, &mut line, &mut col);
            }
            if i + 1 < len {
                advance(&mut i, &mut line, &mut col);
                advance(&mut i, &mut line, &mut col);
            }
            continue;
        }

        // Strings
        if ch == '"' || ch == '\'' {
            let quote = advance(&mut i, &mut line, &mut col);
            let mut raw = String::new();
            while i < len && chars[i] != quote {
                if chars[i] == '\\' {
                    advance(&mut i, &mut line, &mut col);
                    if i < len {
                        let esc = advance(&mut i, &mut line, &mut col);
                        match esc {
                            'n' => raw.push('\n'),
                            't' => raw.push('\t'),
                            '"' => raw.push('"'),
                            '\'' => raw.push('\''),
                            '\\' => raw.push('\\'),
                            other => raw.push(other),
                        }
                    }
                } else {
                    raw.push(advance(&mut i, &mut line, &mut col));
                }
            }
            if i >= len || chars[i] != quote {
                return Err(format!("Unclosed string at {sl}:{sc}"));
            }
            advance(&mut i, &mut line, &mut col);
            let kind = if quote == '"' {
                TokenKind::Str(raw)
            } else {
                TokenKind::RawStr(raw)
            };
            tokens.push(Token { kind, line: sl, col: sc });
            continue;
        }

        // Numbers & Durations (150ms, 30s, 5m)
        if ch.is_ascii_digit() {
            let mut num_str = String::new();
            while i < len && (chars[i].is_ascii_digit() || chars[i] == '.') {
                num_str.push(advance(&mut i, &mut line, &mut col));
            }
            let base: f64 = num_str
                .parse()
                .map_err(|_| format!("Invalid number '{num_str}' at {sl}:{sc}"))?;
            let val = if i + 1 < len && chars[i] == 'm' && chars[i + 1] == 's' {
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
