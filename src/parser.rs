//! ClearCode Recursive-Descent Parser (v0.3, Rust)
//!
//! Fixes & guarantees:
//!   - Significant newlines terminate statements (`let a = 1\n-1` is 2 statements)
//!   - Strict comma separation in lists, call args, fn params, and lambda params
//!   - Duplicate parameter rejection in `fn` and lambdas
//!   - Lossless `\{` literal braces, single-expr enforcement, and source-file line/col in string interpolation
//!   - Full optional-chaining short-circuit AST (`a?.b.c`)
//!   - Plain-English `not` binds looser than comparisons (`not 1 == 2` == `true`)

use std::collections::HashSet;

use crate::ast::*;
use crate::lexer::{tokenize, tokenize_at, Token, TokenKind};

/// Maximum nesting depth of blocks and expressions (parentheses, lists, operator
/// chains, unary prefixes, nested string interpolation). The parser, the VM and
/// `Drop` of the AST all recurse once per level, so untrusted source must not be
/// able to nest without limit: 50,000 `(` used to overflow the native stack.
/// At this limit a release build fits in a 1 MiB stack; an unoptimised debug
/// build needs about 5 MiB.
pub const MAX_NESTING_DEPTH: usize = 256;

pub fn parse(source: &str) -> Result<Vec<Stmt>, String> {
    let tokens = tokenize(source)?;
    let mut parser = Parser { tokens, pos: 0, depth: 0, peak: 0 };
    parser.parse_program()
}

fn parse_single_expr_at(source: &str, line: usize, col: usize, depth: usize) -> Result<Expr, String> {
    let tokens = tokenize_at(source, line, col)?;
    let mut parser = Parser { tokens, pos: 0, depth, peak: depth };
    parser.enter()?;
    parser.skip_newlines();
    if parser.at_eof() {
        return Err(format!("Empty string interpolation at {line}:{col}"));
    }
    let expr = parser.parse_expr()?;
    parser.skip_newlines();
    if !parser.at_eof() {
        let t = parser.peek(0);
        return Err(format!(
            "Unexpected token {:?} inside string interpolation at {}:{}",
            t.kind, t.line, t.col
        ));
    }
    Ok(expr)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
    /// Deepest `depth` reached so far; used to measure the height of a left
    /// operand so that operator chains count it (see `begin_chain`).
    peak: usize,
}

impl Parser {
    /// Count one level of nesting. Callers save `self.depth` first and restore it
    /// when the nested construct is complete; on error the whole parse aborts.
    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        self.peak = self.peak.max(self.depth);
        if self.depth > MAX_NESTING_DEPTH {
            let t = self.peek(0);
            return Err(format!(
                "Nesting too deep (max {MAX_NESTING_DEPTH}) at {}:{}",
                t.line, t.col
            ));
        }
        Ok(())
    }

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

    fn at_newline(&self) -> bool {
        matches!(self.peek(0).kind, TokenKind::Newline)
    }

    fn skip_newlines(&mut self) {
        while self.at_newline() {
            self.next();
        }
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

    fn expect_stmt_end(&mut self) -> Result<(), String> {
        if self.at_newline() || self.at_eof() || self.at_punct('}') {
            self.skip_newlines();
            Ok(())
        } else {
            let t = self.peek(0);
            Err(format!(
                "Expected newline or end of statement at {}:{}, got {:?}",
                t.line, t.col, t.kind
            ))
        }
    }

    fn parse_program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        self.skip_newlines();
        while !self.at_eof() {
            stmts.push(self.parse_stmt()?);
            self.expect_stmt_end()?;
        }
        Ok(stmts)
    }

    /// Start a left-associative operator chain. Returns `(start, outer_peak)`.
    /// Each operator adds one tree level on top of the tallest operand so far,
    /// so after every operand `depth` is raised to the measured `peak`.
    fn begin_chain(&mut self) -> (usize, usize) {
        let outer_peak = self.peak;
        self.peak = self.depth;
        (self.depth, outer_peak)
    }

    fn end_chain(&mut self, (start, outer_peak): (usize, usize)) {
        self.peak = self.peak.max(outer_peak);
        self.depth = start;
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        let saved = self.depth;
        self.enter()?;
        let stmts = self.parse_block_inner()?;
        self.depth = saved;
        Ok(stmts)
    }

    fn parse_block_inner(&mut self) -> Result<Vec<Stmt>, String> {
        self.skip_newlines();
        self.expect_punct('{')?;
        let mut stmts = Vec::new();
        self.skip_newlines();
        while !self.at_punct('}') && !self.at_eof() {
            stmts.push(self.parse_stmt()?);
            self.expect_stmt_end()?;
        }
        self.expect_punct('}')?;
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        if self.at_kw("let") {
            self.next();
            let name = self.expect_ident()?;
            self.expect_punct('=')?;
            self.skip_newlines();
            let init = self.parse_expr()?;
            return Ok(Stmt::LetDecl { name, init });
        }

        if self.at_kw("fn") {
            self.next();
            let name = self.expect_ident()?;
            self.expect_punct('(')?;
            self.skip_newlines();
            let mut params = Vec::new();
            let mut seen = HashSet::new();
            while !self.at_punct(')') && !self.at_eof() {
                let p_tok = self.peek(0).clone();
                let p = self.expect_ident()?;
                if !seen.insert(p.clone()) {
                    return Err(format!("Duplicate parameter '{p}' at {}:{}", p_tok.line, p_tok.col));
                }
                params.push(p);
                self.skip_newlines();
                if self.at_punct(',') {
                    self.next();
                    self.skip_newlines();
                } else if !self.at_punct(')') {
                    let t = self.peek(0);
                    return Err(format!("Expected ',' or ')' in parameter list at {}:{}, got {:?}", t.line, t.col, t.kind));
                }
            }
            self.expect_punct(')')?;
            let body = self.parse_block()?;
            return Ok(Stmt::FnDecl { name, params, body });
        }

        if self.at_kw("return") {
            self.next();
            if self.at_newline() || self.at_punct('}') || self.at_eof() {
                return Ok(Stmt::Return(None));
            }
            return Ok(Stmt::Return(Some(self.parse_expr()?)));
        }

        if self.at_kw("if") {
            self.next();
            let test = self.parse_expr()?;
            let consequent = self.parse_block()?;
            // Allow `else` on same line or next line after `}`
            let mut look = 0;
            while matches!(self.peek(look).kind, TokenKind::Newline) {
                look += 1;
            }
            let alternate = if matches!(&self.peek(look).kind, TokenKind::Kw(k) if k == "else") {
                self.pos += look + 1;
                self.skip_newlines();
                if self.at_kw("if") {
                    // `else if` chains nest one `If` per link; count each link.
                    let saved = self.depth;
                    self.enter()?;
                    let stmt = self.parse_stmt()?;
                    self.depth = saved;
                    Some(vec![stmt])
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
        let saved = self.depth;
        self.enter()?;
        let expr = self.parse_assignment()?;
        self.depth = saved;
        Ok(expr)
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
            self.skip_newlines();
            let saved = self.depth;
            self.enter()?;
            let right = self.parse_assignment()?;
            self.depth = saved;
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
            self.skip_newlines();
            let consequent = self.parse_expr()?;
            self.skip_newlines();
            self.expect_punct(':')?;
            self.skip_newlines();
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
        let chain = self.begin_chain();
        let mut left = self.parse_or()?;
        self.depth = self.peak;
        while self.at_op("??") {
            self.next();
            self.skip_newlines();
            self.enter()?;
            let right = self.parse_or()?;
            left = Expr::Binary {
                op: "??".into(),
                left: Box::new(left),
                right: Box::new(right),
            };
            self.depth = self.peak;
        }
        self.end_chain(chain);
        Ok(left)
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let chain = self.begin_chain();
        let mut left = self.parse_and()?;
        self.depth = self.peak;
        while self.at_op("||") || self.at_kw("or") {
            self.next();
            self.skip_newlines();
            self.enter()?;
            let right = self.parse_and()?;
            left = Expr::Binary {
                op: "||".into(),
                left: Box::new(left),
                right: Box::new(right),
            };
            self.depth = self.peak;
        }
        self.end_chain(chain);
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let chain = self.begin_chain();
        let mut left = self.parse_not()?;
        self.depth = self.peak;
        while self.at_op("&&") || self.at_kw("and") {
            self.next();
            self.skip_newlines();
            self.enter()?;
            let right = self.parse_not()?;
            left = Expr::Binary {
                op: "&&".into(),
                left: Box::new(left),
                right: Box::new(right),
            };
            self.depth = self.peak;
        }
        self.end_chain(chain);
        Ok(left)
    }

    /// Plain-English `not` binds looser than comparisons (`not 1 == 2` -> `!(1 == 2)` == `true`).
    fn parse_not(&mut self) -> Result<Expr, String> {
        if self.at_kw("not") {
            self.next();
            let saved = self.depth;
            self.enter()?;
            let arg = self.parse_not()?;
            self.depth = saved;
            return Ok(Expr::Unary { op: "!".into(), arg: Box::new(arg) });
        }
        self.parse_equality()
    }

    fn parse_equality(&mut self) -> Result<Expr, String> {
        let chain = self.begin_chain();
        let mut left = self.parse_comparison()?;
        self.depth = self.peak;
        while self.at_op("==") || self.at_op("!=") {
            let op = match self.next().kind {
                TokenKind::Op(s) => s,
                _ => unreachable!(),
            };
            self.skip_newlines();
            self.enter()?;
            let right = self.parse_comparison()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
            self.depth = self.peak;
        }
        self.end_chain(chain);
        Ok(left)
    }

    fn parse_comparison(&mut self) -> Result<Expr, String> {
        let chain = self.begin_chain();
        let mut left = self.parse_additive()?;
        self.depth = self.peak;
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
            self.skip_newlines();
            self.enter()?;
            let right = self.parse_additive()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
            self.depth = self.peak;
        }
        self.end_chain(chain);
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Expr, String> {
        let chain = self.begin_chain();
        let mut left = self.parse_multiplicative()?;
        self.depth = self.peak;
        while self.at_punct('+') || self.at_punct('-') {
            let op = match self.next().kind {
                TokenKind::Punct(c) => c.to_string(),
                _ => unreachable!(),
            };
            self.skip_newlines();
            self.enter()?;
            let right = self.parse_multiplicative()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
            self.depth = self.peak;
        }
        self.end_chain(chain);
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, String> {
        let chain = self.begin_chain();
        let mut left = self.parse_unary()?;
        self.depth = self.peak;
        while self.at_punct('*') || self.at_punct('/') || self.at_punct('%') {
            let op = match self.next().kind {
                TokenKind::Punct(c) => c.to_string(),
                _ => unreachable!(),
            };
            self.skip_newlines();
            self.enter()?;
            let right = self.parse_unary()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
            self.depth = self.peak;
        }
        self.end_chain(chain);
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        let op = if self.at_punct('!') {
            "!"
        } else if self.at_punct('-') {
            "-"
        } else {
            return self.parse_postfix();
        };
        self.next();
        let saved = self.depth;
        self.enter()?;
        let arg = self.parse_unary()?;
        self.depth = saved;
        Ok(Expr::Unary { op: op.into(), arg: Box::new(arg) })
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let base = self.parse_primary()?;
        let mut ops: Vec<ChainOp> = Vec::new();
        let mut has_optional = false;

        loop {
            // Allow multiline method chaining: `items\n  .map(...)`
            let mut nl_look = 0;
            while matches!(self.peek(nl_look).kind, TokenKind::Newline) {
                nl_look += 1;
            }
            if nl_look > 0
                && (matches!(self.peek(nl_look).kind, TokenKind::Punct('.'))
                    || matches!(&self.peek(nl_look).kind, TokenKind::Op(o) if o == "?."))
            {
                self.pos += nl_look;
            }

            if self.at_punct('.') || self.at_op("?.") {
                let optional = self.at_op("?.");
                if optional {
                    has_optional = true;
                }
                self.next();
                let tok = self.next();
                let prop = match tok.kind {
                    TokenKind::Ident(s) | TokenKind::Kw(s) => s,
                    other => {
                        return Err(format!(
                            "Expected property name at {}:{}, got {:?}",
                            tok.line, tok.col, other
                        ))
                    }
                };
                ops.push(ChainOp::Member { prop, optional });
            } else if self.at_punct('[') {
                self.next();
                self.skip_newlines();
                let index = self.parse_expr()?;
                self.skip_newlines();
                self.expect_punct(']')?;
                ops.push(ChainOp::Index(index));
            } else if self.at_punct('(') {
                self.next();
                self.skip_newlines();
                let mut args = Vec::new();
                while !self.at_punct(')') && !self.at_eof() {
                    args.push(self.parse_expr()?);
                    self.skip_newlines();
                    if self.at_punct(',') {
                        self.next();
                        self.skip_newlines();
                    } else if !self.at_punct(')') {
                        let t = self.peek(0);
                        return Err(format!(
                            "Expected ',' or ')' in argument list at {}:{}, got {:?}",
                            t.line, t.col, t.kind
                        ));
                    }
                }
                self.expect_punct(')')?;
                ops.push(ChainOp::Call(args));
            } else {
                break;
            }
        }

        if ops.is_empty() {
            return Ok(base);
        }

        if has_optional {
            return Ok(Expr::OptionalChain {
                base: Box::new(base),
                ops,
            });
        }

        // Fold standard non-optional chain into Member/Index/Call nodes (so assignment targets work!)
        let mut expr = base;
        for op in ops {
            expr = match op {
                ChainOp::Member { prop, optional } => Expr::Member {
                    object: Box::new(expr),
                    prop,
                    optional,
                },
                ChainOp::Index(index) => Expr::Index {
                    object: Box::new(expr),
                    index: Box::new(index),
                },
                ChainOp::Call(args) => Expr::Call {
                    callee: Box::new(expr),
                    args,
                },
            };
        }
        Ok(expr)
    }

    fn parse_interpolated_string(
        &self,
        raw: &str,
        escaped_braces: &[usize],
        str_line: usize,
        str_col: usize,
    ) -> Result<Expr, String> {
        let escaped: HashSet<usize> = escaped_braces.iter().copied().collect();
        let chars: Vec<char> = raw.chars().collect();
        let mut parts = Vec::new();
        let mut i = 0;
        let mut lit_buf = String::new();

        while i < chars.len() {
            if chars[i] == '{' && !escaped.contains(&i) {
                if !lit_buf.is_empty() {
                    parts.push(Expr::Literal(Literal::Str(std::mem::take(&mut lit_buf))));
                }
                let mut depth = 1;
                let mut k = i + 1;
                while k < chars.len() && depth > 0 {
                    if chars[k] == '{' && !escaped.contains(&k) {
                        depth += 1;
                    } else if chars[k] == '}' && !escaped.contains(&k) {
                        depth -= 1;
                    }
                    k += 1;
                }
                if depth != 0 {
                    return Err(format!(
                        "Unclosed {{expr}} inside string interpolation at {str_line}:{str_col}"
                    ));
                }
                let inner: String = chars[i + 1..k - 1].iter().collect();
                // Compute accurate source line/col for the inner expression
                let mut expr_line = str_line;
                let mut expr_col = str_col + 1; // opening quote
                for ch in &chars[..=i] {
                    if *ch == '\n' {
                        expr_line += 1;
                        expr_col = 1;
                    } else {
                        expr_col += 1;
                    }
                }
                let expr = parse_single_expr_at(&inner, expr_line, expr_col, self.depth)?;
                parts.push(expr);
                i = k;
            } else {
                lit_buf.push(chars[i]);
                i += 1;
            }
        }

        if !lit_buf.is_empty() {
            parts.push(Expr::Literal(Literal::Str(lit_buf)));
        }

        if parts.is_empty() {
            Ok(Expr::Literal(Literal::Str(String::new())))
        } else if parts.len() == 1 && matches!(parts[0], Expr::Literal(Literal::Str(_))) {
            Ok(parts.into_iter().next().unwrap())
        } else {
            Ok(Expr::Template(parts))
        }
    }

    fn parse_match(&mut self) -> Result<Expr, String> {
        self.expect_kw("match")?;
        let subject = self.parse_expr()?;
        self.skip_newlines();
        self.expect_punct('{')?;
        self.skip_newlines();
        let mut arms = Vec::new();
        while !self.at_punct('}') && !self.at_eof() {
            let pattern = if matches!(&self.peek(0).kind, TokenKind::Ident(s) if s == "_") {
                self.next();
                MatchPattern::Wildcard
            } else {
                MatchPattern::Expr(self.parse_expr()?)
            };
            self.expect_op("=>")?;
            self.skip_newlines();
            let body = if self.at_punct('{') {
                MatchBody::Block(self.parse_block()?)
            } else {
                MatchBody::Expr(self.parse_expr()?)
            };
            arms.push(MatchArm { pattern, body });
            if self.at_punct(',') {
                self.next();
            }
            self.skip_newlines();
        }
        self.expect_punct('}')?;
        Ok(Expr::Match { subject: Box::new(subject), arms })
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        let t = self.peek(0).clone();
        match t.kind {
            TokenKind::Number(n) => {
                self.next();
                Ok(Expr::Literal(Literal::Number(n)))
            }
            TokenKind::RawStr(s) => {
                self.next();
                Ok(Expr::Literal(Literal::Str(s)))
            }
            TokenKind::Str(s, escaped) => {
                self.next();
                self.parse_interpolated_string(&s, &escaped, t.line, t.col)
            }
            TokenKind::Kw(ref k) if k == "true" => {
                self.next();
                Ok(Expr::Literal(Literal::Bool(true)))
            }
            TokenKind::Kw(ref k) if k == "false" => {
                self.next();
                Ok(Expr::Literal(Literal::Bool(false)))
            }
            TokenKind::Kw(ref k) if k == "none" => {
                self.next();
                Ok(Expr::Literal(Literal::None))
            }
            TokenKind::Kw(ref k) if k == "match" => self.parse_match(),
            TokenKind::Ident(name) => {
                if matches!(&self.peek(1).kind, TokenKind::Op(o) if o == "=>") {
                    self.next();
                    self.next();
                    self.skip_newlines();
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
                // Lookahead for multi-param lambda `(a, b) => ...` (enforcing commas & no duplicates)
                let mut look = 1;
                while matches!(self.peek(look).kind, TokenKind::Newline) {
                    look += 1;
                }
                let mut params = Vec::new();
                let mut is_lambda = true;
                let mut expect_comma = false;
                while !matches!(self.peek(look).kind, TokenKind::Punct(')') | TokenKind::Eof) {
                    if matches!(self.peek(look).kind, TokenKind::Newline) {
                        look += 1;
                        continue;
                    }
                    if expect_comma {
                        if matches!(self.peek(look).kind, TokenKind::Punct(',')) {
                            look += 1;
                            expect_comma = false;
                            continue;
                        } else {
                            is_lambda = false;
                            break;
                        }
                    }
                    if let TokenKind::Ident(p) = &self.peek(look).kind {
                        params.push(p.clone());
                        look += 1;
                        expect_comma = true;
                    } else {
                        is_lambda = false;
                        break;
                    }
                }
                if is_lambda && matches!(self.peek(look).kind, TokenKind::Punct(')')) {
                    let mut arrow_look = look + 1;
                    while matches!(self.peek(arrow_look).kind, TokenKind::Newline) {
                        arrow_look += 1;
                    }
                    if matches!(&self.peek(arrow_look).kind, TokenKind::Op(o) if o == "=>") {
                        // Validate no duplicate lambda parameters
                        let mut seen = HashSet::new();
                        for p in &params {
                            if !seen.insert(p.clone()) {
                                return Err(format!(
                                    "Duplicate parameter '{p}' in lambda at {}:{}",
                                    t.line, t.col
                                ));
                            }
                        }
                        self.pos += arrow_look + 1;
                        self.skip_newlines();
                        let body = if self.at_punct('{') {
                            LambdaBody::Block(self.parse_block()?)
                        } else {
                            LambdaBody::Expr(Box::new(self.parse_expr()?))
                        };
                        return Ok(Expr::Lambda { params, body });
                    }
                }

                self.next();
                self.skip_newlines();
                let inner = self.parse_expr()?;
                self.skip_newlines();
                self.expect_punct(')')?;
                Ok(inner)
            }
            TokenKind::Punct('[') => {
                self.next();
                self.skip_newlines();
                let mut items = Vec::new();
                while !self.at_punct(']') && !self.at_eof() {
                    items.push(self.parse_expr()?);
                    self.skip_newlines();
                    if self.at_punct(',') {
                        self.next();
                        self.skip_newlines();
                    } else if !self.at_punct(']') {
                        let tk = self.peek(0);
                        return Err(format!(
                            "Expected ',' or ']' in list literal at {}:{}, got {:?}",
                            tk.line, tk.col, tk.kind
                        ));
                    }
                }
                self.expect_punct(']')?;
                Ok(Expr::List(items))
            }
            TokenKind::Punct('{') => {
                self.next();
                self.skip_newlines();
                let mut entries = Vec::new();
                while !self.at_punct('}') && !self.at_eof() {
                    let key_tok = self.next();
                    let key = match key_tok.kind {
                        TokenKind::Ident(s)
                        | TokenKind::Kw(s)
                        | TokenKind::Str(s, _)
                        | TokenKind::RawStr(s) => s,
                        other => {
                            return Err(format!(
                                "Expected object key at {}:{}, got {:?}",
                                key_tok.line, key_tok.col, other
                            ))
                        }
                    };
                    if self.at_punct(':') {
                        self.next();
                        self.skip_newlines();
                        let val = self.parse_expr()?;
                        entries.push((key, val));
                    } else {
                        entries.push((key.clone(), Expr::Ident(key)));
                    }
                    let saw_nl = self.at_newline();
                    self.skip_newlines();
                    if self.at_punct(',') {
                        self.next();
                        self.skip_newlines();
                    } else if !saw_nl && !self.at_punct('}') {
                        let tk = self.peek(0);
                        return Err(format!(
                            "Expected ',' or newline in object literal at {}:{}, got {:?}",
                            tk.line, tk.col, tk.kind
                        ));
                    }
                }
                self.expect_punct('}')?;
                Ok(Expr::Object(entries))
            }
            other => Err(format!("Unexpected token {:?} at {}:{}", other, t.line, t.col)),
        }
    }
}
