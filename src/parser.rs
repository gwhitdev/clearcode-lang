//! ClearCode Recursive-Descent Parser (v0.2, Rust)

use crate::ast::*;
use crate::lexer::{tokenize, Token, TokenKind};

pub fn parse(source: &str) -> Result<Vec<Stmt>, String> {
    let tokens = tokenize(source)?;
    let mut parser = Parser { tokens, pos: 0 };
    parser.parse_program()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos + offset)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn next(&mut self) -> Token {
        let t = self.peek(0).clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        t
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek(0).kind, TokenKind::Eof)
    }

    fn at_punct(&self, c: char) -> bool {
        matches!(self.peek(0).kind, TokenKind::Punct(x) if x == c)
    }

    fn at_kw(&self, kw: &str) -> bool {
        matches!(&self.peek(0).kind, TokenKind::Kw(k) if k == kw)
    }

    fn at_op(&self, op: &str) -> bool {
        matches!(&self.peek(0).kind, TokenKind::Op(o) if o == op)
    }

    fn expect_punct(&mut self, c: char) -> Result<(), String> {
        let t = self.peek(0).clone();
        if self.at_punct(c) {
            self.next();
            Ok(())
        } else {
            Err(format!("Expected '{c}' at {}:{}, got {:?}", t.line, t.col, t.kind))
        }
    }

    fn expect_kw(&mut self, kw: &str) -> Result<(), String> {
        let t = self.peek(0).clone();
        if self.at_kw(kw) {
            self.next();
            Ok(())
        } else {
            Err(format!("Expected '{kw}' at {}:{}, got {:?}", t.line, t.col, t.kind))
        }
    }

    fn expect_op(&mut self, op: &str) -> Result<(), String> {
        let t = self.peek(0).clone();
        if self.at_op(op) {
            self.next();
            Ok(())
        } else {
            Err(format!("Expected '{op}' at {}:{}, got {:?}", t.line, t.col, t.kind))
        }
    }

    fn expect_ident(&mut self) -> Result<String, String> {
        let t = self.next();
        match t.kind {
            TokenKind::Ident(name) => Ok(name),
            other => Err(format!("Expected identifier at {}:{}, got {:?}", t.line, t.col, other)),
        }
    }

    fn parse_program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        while !self.at_eof() {
            stmts.push(self.parse_stmt()?);
        }
        Ok(stmts)
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect_punct('{')?;
        let mut stmts = Vec::new();
        while !self.at_punct('}') && !self.at_eof() {
            stmts.push(self.parse_stmt()?);
        }
        self.expect_punct('}')?;
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        if self.at_kw("let") {
            self.next();
            let name = self.expect_ident()?;
            self.expect_punct('=')?;
            let init = self.parse_expr()?;
            return Ok(Stmt::LetDecl { name, init });
        }

        if self.at_kw("fn") {
            self.next();
            let name = self.expect_ident()?;
            self.expect_punct('(')?;
            let mut params = Vec::new();
            while !self.at_punct(')') {
                params.push(self.expect_ident()?);
                if self.at_punct(',') {
                    self.next();
                }
            }
            self.expect_punct(')')?;
            let body = self.parse_block()?;
            return Ok(Stmt::FnDecl { name, params, body });
        }

        if self.at_kw("return") {
            self.next();
            if self.at_punct('}') || self.at_eof() {
                return Ok(Stmt::Return(None));
            }
            return Ok(Stmt::Return(Some(self.parse_expr()?)));
        }

        if self.at_kw("if") {
            self.next();
            let test = self.parse_expr()?;
            let consequent = self.parse_block()?;
            let alternate = if self.at_kw("else") {
                self.next();
                if self.at_kw("if") {
                    Some(vec![self.parse_stmt()?])
                } else {
                    Some(self.parse_block()?)
                }
            } else {
                None
            };
            return Ok(Stmt::If { test, consequent, alternate });
        }

        if self.at_kw("for") {
            self.next();
            let item = self.expect_ident()?;
            self.expect_kw("in")?;
            let iterable = self.parse_expr()?;
            let body = self.parse_block()?;
            return Ok(Stmt::For { item, iterable, body });
        }

        Ok(Stmt::Expr(self.parse_expr()?))
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        self.parse_assignment()
    }

    fn parse_assignment(&mut self) -> Result<Expr, String> {
        let left = self.parse_ternary()?;
        let op = if self.at_punct('=') {
            self.next();
            Some("=".to_string())
        } else if let TokenKind::Op(ref o) = self.peek(0).kind {
            if matches!(o.as_str(), "+=" | "-=" | "*=" | "/=") {
                let s = o.clone();
                self.next();
                Some(s)
            } else {
                None
            }
        } else {
            None
        };

        if let Some(op) = op {
            let right = self.parse_assignment()?;
            return Ok(Expr::Assign {
                op,
                left: Box::new(left),
                right: Box::new(right),
            });
        }
        Ok(left)
    }

    fn parse_ternary(&mut self) -> Result<Expr, String> {
        let cond = self.parse_nullish()?;
        if self.at_punct('?') {
            self.next();
            let consequent = self.parse_expr()?;
            self.expect_punct(':')?;
            let alternate = self.parse_expr()?;
            return Ok(Expr::Ternary {
                cond: Box::new(cond),
                consequent: Box::new(consequent),
                alternate: Box::new(alternate),
            });
        }
        Ok(cond)
    }

    fn parse_nullish(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_or()?;
        while self.at_op("??") {
            self.next();
            let right = self.parse_or()?;
            left = Expr::Binary {
                op: "??".into(),
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_and()?;
        while self.at_op("||") || self.at_kw("or") {
            self.next();
            let right = self.parse_and()?;
            left = Expr::Binary {
                op: "||".into(),
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_equality()?;
        while self.at_op("&&") || self.at_kw("and") {
            self.next();
            let right = self.parse_equality()?;
            left = Expr::Binary {
                op: "&&".into(),
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_comparison()?;
        while self.at_op("==") || self.at_op("!=") {
            let op = match self.next().kind {
                TokenKind::Op(s) => s,
                _ => unreachable!(),
            };
            let right = self.parse_comparison()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_comparison(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_additive()?;
        loop {
            let op = if self.at_punct('<') {
                self.next();
                "<".to_string()
            } else if self.at_punct('>') {
                self.next();
                ">".to_string()
            } else if self.at_op("<=") {
                self.next();
                "<=".to_string()
            } else if self.at_op(">=") {
                self.next();
                ">=".to_string()
            } else {
                break;
            };
            let right = self.parse_additive()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_multiplicative()?;
        while self.at_punct('+') || self.at_punct('-') {
            let op = match self.next().kind {
                TokenKind::Punct(c) => c.to_string(),
                _ => unreachable!(),
            };
            let right = self.parse_multiplicative()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_unary()?;
        while self.at_punct('*') || self.at_punct('/') || self.at_punct('%') {
            let op = match self.next().kind {
                TokenKind::Punct(c) => c.to_string(),
                _ => unreachable!(),
            };
            let right = self.parse_unary()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if self.at_punct('!') || self.at_kw("not") {
            self.next();
            return Ok(Expr::Unary { op: "!".into(), arg: Box::new(self.parse_unary()?) });
        }
        if self.at_punct('-') {
            self.next();
            return Ok(Expr::Unary { op: "-".into(), arg: Box::new(self.parse_unary()?) });
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.at_punct('.') || self.at_op("?.") {
                let optional = self.at_op("?.");
                self.next();
                let tok = self.next();
                let prop = match tok.kind {
                    TokenKind::Ident(s) | TokenKind::Kw(s) => s,
                    other => return Err(format!("Expected property name at {}:{}, got {:?}", tok.line, tok.col, other)),
                };
                expr = Expr::Member { object: Box::new(expr), prop, optional };
            } else if self.at_punct('[') {
                self.next();
                let index = self.parse_expr()?;
                self.expect_punct(']')?;
                expr = Expr::Index { object: Box::new(expr), index: Box::new(index) };
            } else if self.at_punct('(') {
                self.next();
                let mut args = Vec::new();
                while !self.at_punct(')') {
                    args.push(self.parse_expr()?);
                    if self.at_punct(',') {
                        self.next();
                    }
                }
                self.expect_punct(')')?;
                expr = Expr::Call { callee: Box::new(expr), args };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_interpolated_string(&self, raw: &str) -> Result<Expr, String> {
        let bytes: Vec<char> = raw.chars().collect();
        let mut parts = Vec::new();
        let mut i = 0;
        let mut lit_start = 0;

        while i < bytes.len() {
            if bytes[i] == '{' {
                if i > lit_start {
                    let s: String = bytes[lit_start..i].iter().collect();
                    parts.push(Expr::Literal(Literal::Str(s)));
                }
                let mut depth = 1;
                let mut k = i + 1;
                while k < bytes.len() && depth > 0 {
                    if bytes[k] == '{' { depth += 1; }
                    else if bytes[k] == '}' { depth -= 1; }
                    k += 1;
                }
                if depth != 0 {
                    return Err("Unclosed {expr} inside string interpolation".into());
                }
                let inner: String = bytes[i + 1..k - 1].iter().collect();
                let stmts = parse(&inner)?;
                if let Some(Stmt::Expr(e)) = stmts.into_iter().next() {
                    parts.push(e);
                }
                i = k;
                lit_start = k;
            } else {
                i += 1;
            }
        }

        if lit_start < bytes.len() {
            let s: String = bytes[lit_start..].iter().collect();
            parts.push(Expr::Literal(Literal::Str(s)));
        }

        if parts.is_empty() {
            Ok(Expr::Literal(Literal::Str(String::new())))
        } else if parts.len() == 1 {
            Ok(parts.into_iter().next().unwrap())
        } else {
            Ok(Expr::Template(parts))
        }
    }

    fn parse_match(&mut self) -> Result<Expr, String> {
        self.expect_kw("match")?;
        let subject = self.parse_expr()?;
        self.expect_punct('{')?;
        let mut arms = Vec::new();
        while !self.at_punct('}') && !self.at_eof() {
            let pattern = if matches!(&self.peek(0).kind, TokenKind::Ident(s) if s == "_") {
                self.next();
                MatchPattern::Wildcard
            } else {
                MatchPattern::Expr(self.parse_expr()?)
            };
            self.expect_op("=>")?;
            let body = if self.at_punct('{') {
                MatchBody::Block(self.parse_block()?)
            } else {
                MatchBody::Expr(self.parse_expr()?)
            };
            arms.push(MatchArm { pattern, body });
            if self.at_punct(',') {
                self.next();
            }
        }
        self.expect_punct('}')?;
        Ok(Expr::Match { subject: Box::new(subject), arms })
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        let t = self.peek(0).clone();
        match t.kind {
            TokenKind::Number(n) => { self.next(); Ok(Expr::Literal(Literal::Number(n))) }
            TokenKind::RawStr(s) => { self.next(); Ok(Expr::Literal(Literal::Str(s))) }
            TokenKind::Str(s) => { self.next(); self.parse_interpolated_string(&s) }
            TokenKind::Kw(ref k) if k == "true" => { self.next(); Ok(Expr::Literal(Literal::Bool(true))) }
            TokenKind::Kw(ref k) if k == "false" => { self.next(); Ok(Expr::Literal(Literal::Bool(false))) }
            TokenKind::Kw(ref k) if k == "none" => { self.next(); Ok(Expr::Literal(Literal::None)) }
            TokenKind::Kw(ref k) if k == "match" => self.parse_match(),
            TokenKind::Ident(name) => {
                // Single-param lambda `x => expr`
                if matches!(&self.peek(1).kind, TokenKind::Op(o) if o == "=>") {
                    self.next();
                    self.next();
                    let body = if self.at_punct('{') {
                        LambdaBody::Block(self.parse_block()?)
                    } else {
                        LambdaBody::Expr(Box::new(self.parse_expr()?))
                    };
                    return Ok(Expr::Lambda { params: vec![name], body });
                }
                self.next();
                Ok(Expr::Ident(name))
            }
            TokenKind::Punct('(') => {
                // Lookahead for multi-param lambda `(a, b) => ...`
                let mut look = 1;
                let mut params = Vec::new();
                let mut is_lambda = true;
                while !matches!(self.peek(look).kind, TokenKind::Punct(')') | TokenKind::Eof) {
                    if let TokenKind::Ident(p) = &self.peek(look).kind {
                        params.push(p.clone());
                        look += 1;
                        if matches!(self.peek(look).kind, TokenKind::Punct(',')) {
                            look += 1;
                        }
                    } else {
                        is_lambda = false;
                        break;
                    }
                }
                if is_lambda
                    && matches!(self.peek(look).kind, TokenKind::Punct(')'))
                    && matches!(&self.peek(look + 1).kind, TokenKind::Op(o) if o == "=>")
                {
                    self.pos += look + 2;
                    let body = if self.at_punct('{') {
                        LambdaBody::Block(self.parse_block()?)
                    } else {
                        LambdaBody::Expr(Box::new(self.parse_expr()?))
                    };
                    return Ok(Expr::Lambda { params, body });
                }

                self.next();
                let inner = self.parse_expr()?;
                self.expect_punct(')')?;
                Ok(inner)
            }
            TokenKind::Punct('[') => {
                self.next();
                let mut items = Vec::new();
                while !self.at_punct(']') {
                    items.push(self.parse_expr()?);
                    if self.at_punct(',') {
                        self.next();
                    }
                }
                self.expect_punct(']')?;
                Ok(Expr::List(items))
            }
            TokenKind::Punct('{') => {
                self.next();
                let mut entries = Vec::new();
                while !self.at_punct('}') {
                    let key_tok = self.next();
                    let key = match key_tok.kind {
                        TokenKind::Ident(s) | TokenKind::Kw(s) | TokenKind::Str(s) | TokenKind::RawStr(s) => s,
                        other => return Err(format!("Expected object key at {}:{}, got {:?}", key_tok.line, key_tok.col, other)),
                    };
                    if self.at_punct(':') {
                        self.next();
                        let val = self.parse_expr()?;
                        entries.push((key, val));
                    } else {
                        entries.push((key.clone(), Expr::Ident(key)));
                    }
                    if self.at_punct(',') {
                        self.next();
                    }
                }
                self.expect_punct('}')?;
                Ok(Expr::Object(entries))
            }
            other => Err(format!("Unexpected token {:?} at {}:{}", other, t.line, t.col)),
        }
    }
}
