//! ClearCode Recursive-Descent Parser (v0.4, Rust)
//!
//! Fixes & guarantees:
//!   - Significant newlines terminate statements (`let a = 1\n-1` is 2 statements)
//!   - Strict comma separation in lists, call args, fn params, and lambda params
//!   - Duplicate parameter rejection in `fn` and lambdas
//!   - Lossless `\{` literal braces, single-expr enforcement, and source positions in string interpolation
//!   - Full optional-chaining short-circuit AST (`a?.b.c`)
//!   - Plain-English `not` binds looser than comparisons (`not 1 == 2` == `true`)
//!   - Every statement, expression and name carries its source `Span`

use std::collections::HashSet;

use crate::ast::*;
use crate::lexer::{describe, tokenize_mapped, Token, TokenKind};
use crate::source::{LineIndex, SyntaxError};

/// Maximum nesting depth of blocks and expressions (parentheses, lists, operator
/// chains, unary prefixes, nested string interpolation). The parser, the VM and
/// `Drop` of the AST all recurse once per level, so untrusted source must not be
/// able to nest without limit: 50,000 `(` used to overflow the native stack.
/// At this limit a release build fits in a 1 MiB stack (the worst shape, nested
/// lambdas, overflows 1 MiB only at about 315 levels); an unoptimised debug
/// build needs about 5 MiB. Check this again after changing parser frames.
pub const MAX_NESTING_DEPTH: usize = 256;

type PResult<T> = Result<T, SyntaxError>;

/// Keywords reserved in SPEC §2.3 for ClearUI features that the parser does
/// not implement yet. Using one gets a clearer error than "Unexpected".
pub fn is_future_keyword(k: &str) -> bool {
    matches!(
        k,
        "live" | "auto" | "by" | "when" | "load" | "stream" | "action" | "instant" | "reload"
            | "shape" | "wait" | "remember" | "before" | "after" | "group" | "layout" | "proxy"
            | "deny" | "reply" | "use" | "input" | "event"
    )
}

/// Parse a whole program. Stops at the first syntax error.
pub fn parse(source: &str) -> PResult<Vec<Stmt>> {
    let (program, mut errors) = parse_recovering(source);
    if errors.is_empty() {
        Ok(program)
    } else {
        Err(errors.swap_remove(0))
    }
}

/// Parse a program for an editor: after a syntax error, skip to the end of
/// that statement and go on. Returns every statement that parsed and every
/// error, in source order. A lexer error (such as an unclosed string) stops
/// everything, so the program is empty then.
pub fn parse_recovering(source: &str) -> (Vec<Stmt>, Vec<SyntaxError>) {
    let index = LineIndex::new(source);
    let mut offsets: Vec<usize> = source.char_indices().map(|(i, _)| i).collect();
    offsets.push(source.len());
    let tokens = match tokenize_mapped(source, &offsets, &index) {
        Ok(tokens) => tokens,
        Err(e) => return (Vec::new(), vec![e]),
    };
    let mut parser = Parser::new(tokens, &index, 0);
    let program = parser.parse_program();
    (program, parser.errors)
}

/// Parse the `{expr}` part of an interpolated string. `offsets` maps each char
/// of `text` to its source byte offset (plus one entry for the end).
fn parse_interpolation(text: &str, offsets: &[usize], index: &LineIndex, depth: usize) -> PResult<Expr> {
    let tokens = tokenize_mapped(text, offsets, index)?;
    let mut parser = Parser::new(tokens, index, depth);
    parser.enter()?;
    parser.skip_newlines();
    if parser.at_eof() {
        // Point at the braces: from just before the empty text to just after it.
        let span = Span::new(offsets[0].saturating_sub(1), offsets[offsets.len() - 1] + 1);
        return Err(SyntaxError::new("Empty string interpolation", span, index));
    }
    let expr = parser.parse_expr()?;
    parser.skip_newlines();
    if !parser.at_eof() {
        let t = parser.peek(0);
        return Err(parser.err(
            format!("Unexpected {} inside string interpolation", describe(&t.kind)),
            t.span,
        ));
    }
    Ok(expr)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
    /// Deepest `depth` reached so far; used to measure the height of a left
    /// operand so that operator chains count it (see `begin_chain`).
    peak: usize,
    /// End offset of the last non-newline token consumed: the end of the node
    /// being parsed.
    last_end: usize,
    index: &'a LineIndex,
    /// Errors recovered from so far (see `parse_recovering`).
    errors: Vec<SyntaxError>,
}

impl<'a> Parser<'a> {
    fn new(tokens: Vec<Token>, index: &'a LineIndex, depth: usize) -> Self {
        let last_end = tokens.first().map_or(0, |t| t.span.start);
        Parser { tokens, pos: 0, depth, peak: depth, last_end, index, errors: Vec::new() }
    }

    #[cold]
    #[inline(never)]
    fn err(&self, message: impl Into<String>, span: Span) -> SyntaxError {
        SyntaxError::new(message, span, self.index)
    }

    /// An "expected X" error at the current token.
    #[cold]
    #[inline(never)]
    fn expected(&self, what: &str) -> SyntaxError {
        let t = self.peek(0);
        self.err(format!("Expected {what}, got {}", describe(&t.kind)), t.span)
    }

    /// Count one level of nesting. Callers save `self.depth` first and restore it
    /// when the nested construct is complete; on error the whole parse aborts.
    fn enter(&mut self) -> PResult<()> {
        self.depth += 1;
        self.peak = self.peak.max(self.depth);
        if self.depth > MAX_NESTING_DEPTH {
            let span = self.peek(0).span;
            return Err(self.err(format!("Nesting too deep (max {MAX_NESTING_DEPTH})"), span));
        }
        Ok(())
    }

    fn peek(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos + offset)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn start(&self) -> usize {
        self.peek(0).span.start
    }

    /// Span from `start` to the end of the last token consumed.
    fn span_from(&self, start: usize) -> Span {
        Span::new(start, self.last_end.max(start))
    }

    fn next(&mut self) -> Token {
        let t = self.peek(0).clone();
        if !matches!(t.kind, TokenKind::Newline | TokenKind::Eof) {
            self.last_end = t.span.end;
        }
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

    fn expect_punct(&mut self, c: char) -> PResult<()> {
        if self.at_punct(c) {
            self.next();
            Ok(())
        } else {
            Err(self.expected(&format!("'{c}'")))
        }
    }

    fn expect_kw(&mut self, kw: &str) -> PResult<()> {
        if self.at_kw(kw) {
            self.next();
            Ok(())
        } else {
            Err(self.expected(&format!("'{kw}'")))
        }
    }

    fn expect_op(&mut self, op: &str) -> PResult<()> {
        if self.at_op(op) {
            self.next();
            Ok(())
        } else {
            Err(self.expected(&format!("'{op}'")))
        }
    }

    /// A name being declared (`let x`, `fn f`, parameters, `for item`).
    fn expect_name(&mut self, what: &str) -> PResult<Name> {
        let t = self.peek(0).clone();
        match t.kind {
            TokenKind::Ident(text) => {
                self.next();
                Ok(Name { text, span: t.span })
            }
            TokenKind::Kw(k) => Err(self.err(
                format!("'{k}' is a reserved keyword and cannot be used as {what}"),
                t.span,
            )),
            other => Err(self.err(format!("Expected {what}, got {}", describe(&other)), t.span)),
        }
    }

    fn expect_stmt_end(&mut self) -> PResult<()> {
        if self.at_newline() || self.at_eof() || self.at_punct('}') {
            self.skip_newlines();
            Ok(())
        } else {
            Err(self.expected("end of line"))
        }
    }

    fn parse_program(&mut self) -> Vec<Stmt> {
        let mut stmts = Vec::new();
        self.skip_newlines();
        while !self.at_eof() {
            if self.at_punct('}') {
                // A `}` with no open block: report it and move past it.
                self.errors.push(self.err("Unexpected '}'", self.peek(0).span));
                self.next();
                self.skip_newlines();
                continue;
            }
            if let Some(stmt) = self.parse_stmt_recovering() {
                stmts.push(stmt);
            }
        }
        stmts
    }

    /// Parse one statement and its end. On a syntax error, record it, skip
    /// to the end of the statement and return `None`.
    fn parse_stmt_recovering(&mut self) -> Option<Stmt> {
        let (depth, peak, start_pos) = (self.depth, self.peak, self.pos);
        let result = self.parse_stmt().and_then(|stmt| self.expect_stmt_end().map(|_| stmt));
        match result {
            Ok(stmt) => Some(stmt),
            Err(e) => {
                self.errors.push(e);
                self.depth = depth;
                self.peak = peak;
                let stub = self.declaration_stub(start_pos);
                // An error found at the first token of a later line (such as
                // `let a = (1` followed by `let b = 2`) means that line was not
                // part of the broken statement: parse it normally.
                let at_line_start = self.pos > start_pos
                    && matches!(self.tokens[self.pos - 1].kind, TokenKind::Newline)
                    && !self.at_punct('}');
                if !at_line_start {
                    self.skip_to_stmt_end();
                }
                if self.pos == start_pos && !self.at_eof() && !self.at_punct('}') {
                    self.next(); // always make progress
                }
                self.skip_newlines();
                stub
            }
        }
    }

    /// For a broken `let name ...` or `fn name ...`, a placeholder that still
    /// declares the name, so that an editor does not also warn about every
    /// later use of it. Only `parse_recovering` returns these: `parse` fails.
    fn declaration_stub(&self, start_pos: usize) -> Option<Stmt> {
        let kw = self.tokens.get(start_pos)?;
        let name_tok = self.tokens.get(start_pos + 1)?;
        let TokenKind::Ident(text) = &name_tok.kind else { return None };
        let name = Name { text: text.clone(), span: name_tok.span };
        let span = Span::new(kw.span.start, self.last_end.max(name_tok.span.end));
        let kind = match &kw.kind {
            TokenKind::Kw(k) if k == "let" => StmtKind::LetDecl {
                name,
                init: Expr::new(ExprKind::Literal(Literal::None), name_tok.span),
            },
            TokenKind::Kw(k) if k == "fn" => StmtKind::FnDecl {
                name,
                params: Vec::new(),
                body: Block { stmts: Vec::new(), span: name_tok.span },
            },
            _ => return None,
        };
        Some(Stmt { kind, span })
    }

    /// Skip tokens to the next line break outside brackets, or to a `}` that
    /// closes the enclosing block (not consumed), or to the end of the file.
    fn skip_to_stmt_end(&mut self) {
        let mut depth = 0usize;
        while !self.at_eof() {
            match self.peek(0).kind {
                TokenKind::Newline if depth == 0 => return,
                TokenKind::Punct('(' | '[' | '{') => depth += 1,
                TokenKind::Punct('}') if depth == 0 => return,
                TokenKind::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
                _ => {}
            }
            self.next();
        }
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

    fn parse_block(&mut self) -> PResult<Block> {
        let saved = self.depth;
        self.enter()?;
        let block = self.parse_block_inner()?;
        self.depth = saved;
        Ok(block)
    }

    fn parse_block_inner(&mut self) -> PResult<Block> {
        self.skip_newlines();
        let start = self.start();
        self.expect_punct('{')?;
        let mut stmts = Vec::new();
        self.skip_newlines();
        while !self.at_punct('}') && !self.at_eof() {
            if let Some(stmt) = self.parse_stmt_recovering() {
                stmts.push(stmt);
            }
        }
        self.expect_punct('}')?;
        Ok(Block { stmts, span: self.span_from(start) })
    }

    /// Parameter names up to and including `)`, rejecting duplicates.
    fn parse_params(&mut self) -> PResult<Vec<Name>> {
        self.skip_newlines();
        let mut params: Vec<Name> = Vec::new();
        let mut seen = HashSet::new();
        while !self.at_punct(')') && !self.at_eof() {
            let p = self.expect_name("a parameter name")?;
            if !seen.insert(p.text.clone()) {
                return Err(self.err(format!("Duplicate parameter '{}'", p.text), p.span));
            }
            params.push(p);
            self.skip_newlines();
            if self.at_punct(',') {
                self.next();
                self.skip_newlines();
            } else if !self.at_punct(')') {
                return Err(self.expected("',' or ')' in parameter list"));
            }
        }
        self.expect_punct(')')?;
        Ok(params)
    }

    fn parse_stmt(&mut self) -> PResult<Stmt> {
        let start = self.start();
        let kind = self.parse_stmt_kind()?;
        Ok(Stmt { kind, span: self.span_from(start) })
    }

    fn parse_stmt_kind(&mut self) -> PResult<StmtKind> {
        if self.at_kw("let") {
            self.next();
            let name = self.expect_name("a variable name")?;
            self.expect_punct('=')?;
            self.skip_newlines();
            let init = self.parse_expr()?;
            return Ok(StmtKind::LetDecl { name, init });
        }

        if self.at_kw("fn") {
            self.next();
            let name = self.expect_name("a function name")?;
            self.expect_punct('(')?;
            let params = self.parse_params()?;
            let body = self.parse_block()?;
            return Ok(StmtKind::FnDecl { name, params, body });
        }

        if self.at_kw("return") {
            self.next();
            if self.at_newline() || self.at_punct('}') || self.at_eof() {
                return Ok(StmtKind::Return(None));
            }
            return Ok(StmtKind::Return(Some(self.parse_expr()?)));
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
                for _ in 0..=look {
                    self.next();
                }
                self.skip_newlines();
                if self.at_kw("if") {
                    // `else if` chains nest one `If` per link; count each link.
                    let saved = self.depth;
                    self.enter()?;
                    let stmt = self.parse_stmt()?;
                    self.depth = saved;
                    let span = stmt.span;
                    Some(Block { stmts: vec![stmt], span })
                } else {
                    Some(self.parse_block()?)
                }
            } else {
                None
            };
            return Ok(StmtKind::If { test, consequent, alternate });
        }

        if self.at_kw("for") {
            self.next();
            let item = self.expect_name("a loop variable name")?;
            self.expect_kw("in")?;
            let iterable = self.parse_expr()?;
            let body = self.parse_block()?;
            return Ok(StmtKind::For { item, iterable, body });
        }

        Ok(StmtKind::Expr(self.parse_expr()?))
    }

    fn parse_expr(&mut self) -> PResult<Expr> {
        let saved = self.depth;
        self.enter()?;
        let expr = self.parse_assignment()?;
        self.depth = saved;
        Ok(expr)
    }

    fn parse_assignment(&mut self) -> PResult<Expr> {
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
            let span = left.span.to(right.span);
            return Ok(Expr::new(
                ExprKind::Assign { op, left: Box::new(left), right: Box::new(right) },
                span,
            ));
        }
        Ok(left)
    }

    fn parse_ternary(&mut self) -> PResult<Expr> {
        let cond = self.parse_binary(1)?;
        if self.at_punct('?') {
            self.next();
            self.skip_newlines();
            let consequent = self.parse_expr()?;
            self.skip_newlines();
            self.expect_punct(':')?;
            self.skip_newlines();
            let alternate = self.parse_expr()?;
            let span = cond.span.to(alternate.span);
            return Ok(Expr::new(
                ExprKind::Ternary {
                    cond: Box::new(cond),
                    consequent: Box::new(consequent),
                    alternate: Box::new(alternate),
                },
                span,
            ));
        }
        Ok(cond)
    }

    fn binary(op: String, left: Expr, right: Expr) -> Expr {
        let span = left.span.to(right.span);
        Expr::new(ExprKind::Binary { op, left: Box::new(left), right: Box::new(right) }, span)
    }

    /// The binary operator at the current token, as `(op, precedence)`.
    /// Higher binds tighter (SPEC §3.2). Plain-English `and` / `or` map to
    /// `&&` / `||`.
    fn binary_op(&self) -> Option<(&'static str, u8)> {
        Some(match &self.peek(0).kind {
            TokenKind::Op(o) => match o.as_str() {
                "??" => ("??", 1),
                "||" => ("||", 2),
                "&&" => ("&&", 3),
                "==" => ("==", 5),
                "!=" => ("!=", 5),
                "<=" => ("<=", 6),
                ">=" => (">=", 6),
                _ => return None,
            },
            TokenKind::Kw(k) if k == "or" => ("||", 2),
            TokenKind::Kw(k) if k == "and" => ("&&", 3),
            TokenKind::Punct('<') => ("<", 6),
            TokenKind::Punct('>') => (">", 6),
            TokenKind::Punct('+') => ("+", 7),
            TokenKind::Punct('-') => ("-", 7),
            TokenKind::Punct('*') => ("*", 8),
            TokenKind::Punct('/') => ("/", 8),
            TokenKind::Punct('%') => ("%", 8),
            _ => return None,
        })
    }

    /// Precedence of prefix `not`: looser than comparisons, tighter than `and`
    /// (`not 1 == 2` is `!(1 == 2)`).
    const NOT_PREC: u8 = 4;

    /// Precedence climbing over all binary operators with precedence at least
    /// `min_prec`. One function instead of one per level keeps the stack used
    /// per nesting level small (see `parse_primary`).
    fn parse_binary(&mut self, min_prec: u8) -> PResult<Expr> {
        let chain = self.begin_chain();
        let mut left = if self.at_kw("not") && min_prec <= Self::NOT_PREC {
            let start = self.start();
            self.next();
            let saved = self.depth;
            self.enter()?;
            let arg = self.parse_binary(Self::NOT_PREC)?;
            self.depth = saved;
            let span = Span::new(start, arg.span.end);
            Expr::new(ExprKind::Unary { op: "!".into(), arg: Box::new(arg) }, span)
        } else {
            self.parse_unary()?
        };
        self.depth = self.peak;
        while let Some((op, prec)) = self.binary_op() {
            if prec < min_prec {
                break;
            }
            self.next();
            self.skip_newlines();
            self.enter()?;
            let right = self.parse_binary(prec + 1)?;
            left = Self::binary(op.into(), left, right);
            self.depth = self.peak;
        }
        self.end_chain(chain);
        Ok(left)
    }

    fn parse_unary(&mut self) -> PResult<Expr> {
        let op = if self.at_punct('!') {
            "!"
        } else if self.at_punct('-') {
            "-"
        } else {
            return self.parse_postfix();
        };
        let start = self.start();
        self.next();
        let saved = self.depth;
        self.enter()?;
        let arg = self.parse_unary()?;
        self.depth = saved;
        let span = Span::new(start, arg.span.end);
        Ok(Expr::new(ExprKind::Unary { op: op.into(), arg: Box::new(arg) }, span))
    }

    /// A property name after `.` or `?.` (keywords are allowed as properties).
    fn expect_prop(&mut self) -> PResult<Name> {
        let t = self.peek(0).clone();
        match t.kind {
            TokenKind::Ident(text) | TokenKind::Kw(text) => {
                self.next();
                Ok(Name { text, span: t.span })
            }
            other => Err(self.err(format!("Expected property name, got {}", describe(&other)), t.span)),
        }
    }

    fn parse_postfix(&mut self) -> PResult<Expr> {
        let base = self.parse_primary()?;
        let start = base.span.start;
        // Each op with the span of the chain up to and including it.
        let mut ops: Vec<(ChainOp, Span)> = Vec::new();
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
                self.skip_newlines();
            }

            if self.at_punct('.') || self.at_op("?.") {
                let optional = self.at_op("?.");
                if optional {
                    has_optional = true;
                }
                self.next();
                let prop = self.expect_prop()?;
                ops.push((ChainOp::Member { prop, optional }, self.span_from(start)));
            } else if self.at_punct('[') {
                self.next();
                self.skip_newlines();
                let index = self.parse_expr()?;
                self.skip_newlines();
                self.expect_punct(']')?;
                ops.push((ChainOp::Index(index), self.span_from(start)));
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
                        return Err(self.expected("',' or ')' in argument list"));
                    }
                }
                self.expect_punct(')')?;
                ops.push((ChainOp::Call(args), self.span_from(start)));
            } else {
                break;
            }
        }

        if ops.is_empty() {
            return Ok(base);
        }

        if has_optional {
            let span = self.span_from(start);
            return Ok(Expr::new(
                ExprKind::OptionalChain {
                    base: Box::new(base),
                    ops: ops.into_iter().map(|(op, _)| op).collect(),
                },
                span,
            ));
        }

        // Fold standard non-optional chain into Member/Index/Call nodes (so assignment targets work!)
        let mut expr = base;
        for (op, span) in ops {
            let kind = match op {
                ChainOp::Member { prop, optional } => {
                    ExprKind::Member { object: Box::new(expr), prop, optional }
                }
                ChainOp::Index(index) => ExprKind::Index { object: Box::new(expr), index: Box::new(index) },
                ChainOp::Call(args) => ExprKind::Call { callee: Box::new(expr), args },
            };
            expr = Expr::new(kind, span);
        }
        Ok(expr)
    }

    /// Split a double-quoted string into literal text and `{expr}` parts.
    /// `offsets[i]` is the source byte offset of char `i` of `raw`, with one
    /// extra entry for the closing quote.
    #[inline(never)]
    fn parse_interpolated_string(
        &self,
        raw: &str,
        escaped_braces: &[usize],
        offsets: &[usize],
        span: Span,
    ) -> PResult<Expr> {
        let escaped: HashSet<usize> = escaped_braces.iter().copied().collect();
        let chars: Vec<char> = raw.chars().collect();
        let mut parts = Vec::new();
        let mut i = 0;
        let mut lit_buf = String::new();
        let mut lit_start = 0;

        let lit = |text: String, from: usize, to: usize| {
            Expr::new(ExprKind::Literal(Literal::Str(text)), Span::new(offsets[from], offsets[to]))
        };

        while i < chars.len() {
            if chars[i] == '{' && !escaped.contains(&i) {
                if !lit_buf.is_empty() {
                    parts.push(lit(std::mem::take(&mut lit_buf), lit_start, i));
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
                    return Err(self.err(
                        "Unclosed {expr} inside string interpolation",
                        Span::new(offsets[i], offsets[i] + 1),
                    ));
                }
                // chars i+1 .. k-1 are the expression; offsets[k-1] is the closing `}`.
                let inner: String = chars[i + 1..k - 1].iter().collect();
                let expr = parse_interpolation(&inner, &offsets[i + 1..k], self.index, self.depth)?;
                parts.push(expr);
                i = k;
                lit_start = k;
            } else {
                lit_buf.push(chars[i]);
                i += 1;
            }
        }

        if !lit_buf.is_empty() {
            parts.push(lit(lit_buf, lit_start, chars.len()));
        }

        if parts.is_empty() {
            Ok(Expr::new(ExprKind::Literal(Literal::Str(String::new())), span))
        } else if parts.len() == 1 && matches!(parts[0].kind, ExprKind::Literal(Literal::Str(_))) {
            let mut only = parts.into_iter().next().unwrap();
            only.span = span;
            Ok(only)
        } else {
            Ok(Expr::new(ExprKind::Template(parts), span))
        }
    }

    #[inline(never)]
    fn parse_match(&mut self) -> PResult<Expr> {
        let start = self.start();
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
        Ok(Expr::new(ExprKind::Match { subject: Box::new(subject), arms }, self.span_from(start)))
    }

    fn parse_lambda_body(&mut self) -> PResult<LambdaBody> {
        self.skip_newlines();
        Ok(if self.at_punct('{') {
            LambdaBody::Block(self.parse_block()?)
        } else {
            LambdaBody::Expr(Box::new(self.parse_expr()?))
        })
    }

    // Deep nesting recurses through `parse_primary` once per level, so its
    // frame must stay small: it matches on a reference (no token clone) and
    // moves every larger branch into its own `#[inline(never)]` function.
    // A release build must parse `MAX_NESTING_DEPTH` levels on a 1 MiB stack.
    fn parse_primary(&mut self) -> PResult<Expr> {
        let t = self.peek(0);
        let span = t.span;
        let simple = match &t.kind {
            TokenKind::Number(n) => Some(Literal::Number(*n)),
            TokenKind::Kw(k) if k == "true" => Some(Literal::Bool(true)),
            TokenKind::Kw(k) if k == "false" => Some(Literal::Bool(false)),
            TokenKind::Kw(k) if k == "none" => Some(Literal::None),
            _ => None,
        };
        if let Some(lit) = simple {
            self.next();
            return Ok(Expr::new(ExprKind::Literal(lit), span));
        }
        match &t.kind {
            TokenKind::RawStr(_) | TokenKind::Str { .. } => self.parse_string_token(),
            TokenKind::Kw(k) if k == "match" => self.parse_match(),
            TokenKind::Ident(_) => self.parse_ident_or_lambda(),
            TokenKind::Punct('(') => self.parse_paren_or_lambda(),
            TokenKind::Punct('[') => self.parse_list(),
            TokenKind::Punct('{') => self.parse_object(),
            _ => Err(self.unexpected_primary()),
        }
    }

    #[cold]
    #[inline(never)]
    fn unexpected_primary(&self) -> SyntaxError {
        let t = self.peek(0);
        match &t.kind {
            TokenKind::Kw(k) if is_future_keyword(k) => self.err(
                format!("'{k}' is a reserved keyword that ClearCode does not support yet"),
                t.span,
            ),
            other => self.err(format!("Unexpected {}", describe(other)), t.span),
        }
    }

    #[inline(never)]
    fn parse_string_token(&mut self) -> PResult<Expr> {
        let t = self.next();
        match t.kind {
            TokenKind::RawStr(s) => Ok(Expr::new(ExprKind::Literal(Literal::Str(s)), t.span)),
            TokenKind::Str { text, escaped_braces, offsets } => {
                self.parse_interpolated_string(&text, &escaped_braces, &offsets, t.span)
            }
            _ => unreachable!("parse_string_token called on a non-string token"),
        }
    }

    #[inline(never)]
    fn parse_ident_or_lambda(&mut self) -> PResult<Expr> {
        let t = self.next();
        let TokenKind::Ident(name) = t.kind else {
            unreachable!("parse_ident_or_lambda called on a non-identifier")
        };
        if self.at_op("=>") {
            self.next();
            let body = self.parse_lambda_body()?;
            let params = vec![Name { text: name, span: t.span }];
            return Ok(Expr::new(ExprKind::Lambda { params, body }, self.span_from(t.span.start)));
        }
        Ok(Expr::new(ExprKind::Ident(name), t.span))
    }

    #[inline(never)]
    fn parse_paren_or_lambda(&mut self) -> PResult<Expr> {
        let start = self.start();
        if self.lambda_params_ahead() {
            self.next();
            let params = self.parse_params()?;
            self.skip_newlines();
            self.expect_op("=>")?;
            let body = self.parse_lambda_body()?;
            return Ok(Expr::new(ExprKind::Lambda { params, body }, self.span_from(start)));
        }
        self.next();
        self.skip_newlines();
        let inner = self.parse_expr()?;
        self.skip_newlines();
        self.expect_punct(')')?;
        // A parenthesised expression keeps its own span (so renaming `(x)`
        // replaces only `x`).
        Ok(inner)
    }

    #[inline(never)]
    fn parse_list(&mut self) -> PResult<Expr> {
        let start = self.start();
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
                return Err(self.expected("',' or ']' in list literal"));
            }
        }
        self.expect_punct(']')?;
        Ok(Expr::new(ExprKind::List(items), self.span_from(start)))
    }

    #[inline(never)]
    fn parse_object(&mut self) -> PResult<Expr> {
        let start = self.start();
        self.next();
        self.skip_newlines();
        let mut entries = Vec::new();
        while !self.at_punct('}') && !self.at_eof() {
            let key_tok = self.peek(0).clone();
            let key = match key_tok.kind {
                TokenKind::Ident(s) | TokenKind::Kw(s) | TokenKind::RawStr(s) => s,
                TokenKind::Str { text, .. } => text,
                other => {
                    return Err(self.err(format!("Expected object key, got {}", describe(&other)), key_tok.span))
                }
            };
            self.next();
            let key = Name { text: key, span: key_tok.span };
            if self.at_punct(':') {
                self.next();
                self.skip_newlines();
                let val = self.parse_expr()?;
                entries.push((key, val));
            } else {
                let value = Expr::new(ExprKind::Ident(key.text.clone()), key.span);
                entries.push((key, value));
            }
            let saw_nl = self.at_newline();
            self.skip_newlines();
            if self.at_punct(',') {
                self.next();
                self.skip_newlines();
            } else if !saw_nl && !self.at_punct('}') {
                return Err(self.expected("',' or newline in object literal"));
            }
        }
        self.expect_punct('}')?;
        Ok(Expr::new(ExprKind::Object(entries), self.span_from(start)))
    }

    /// At `(`: is this the parameter list of a lambda, `(a, b) => ...`? Looks
    /// ahead for identifiers separated by commas, `)`, then `=>`.
    fn lambda_params_ahead(&self) -> bool {
        let mut look = 1;
        let mut expect_comma = false;
        loop {
            match &self.peek(look).kind {
                TokenKind::Newline => {}
                TokenKind::Punct(')') => break,
                TokenKind::Punct(',') if expect_comma => expect_comma = false,
                TokenKind::Ident(_) if !expect_comma => expect_comma = true,
                _ => return false,
            }
            look += 1;
        }
        look += 1;
        while matches!(self.peek(look).kind, TokenKind::Newline) {
            look += 1;
        }
        matches!(&self.peek(look).kind, TokenKind::Op(o) if o == "=>")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"// spans
let total = price + tax.rate * 2
fn greet(name, greeting) {
  return "{greeting}, \"{name.upper()}\"!"
}
let f = (a, b) => a ?? b
let o = { key: [1, 2], name }
for item in o.key { print(item) }
let m = match total {
  0 => "zero"
  _ => { -total }
}
o?.key[0](1)
"#;

    fn text(span: Span) -> &'static str {
        &SRC[span.start..span.end]
    }

    /// Check that every child span lies inside its parent span, and collect
    /// the source text of every identifier, name and call.
    fn walk_expr(e: &Expr, parent: Span, out: &mut Vec<String>) {
        assert!(parent.start <= e.span.start && e.span.end <= parent.end, "{:?} outside {:?}", e, parent);
        let sub = |c: &Expr, out: &mut Vec<String>| walk_expr(c, e.span, out);
        match &e.kind {
            ExprKind::Ident(n) => {
                assert_eq!(text(e.span), n);
                out.push(format!("id:{n}"));
            }
            ExprKind::Literal(_) => {}
            ExprKind::Template(parts) | ExprKind::List(parts) => parts.iter().for_each(|p| sub(p, out)),
            ExprKind::Object(entries) => entries.iter().for_each(|(k, v)| {
                out.push(format!("key:{}", text(k.span)));
                sub(v, out)
            }),
            ExprKind::Lambda { params, body } => {
                params.iter().for_each(|p| out.push(format!("param:{}", text(p.span))));
                match body {
                    LambdaBody::Expr(b) => sub(b, out),
                    LambdaBody::Block(b) => b.stmts.iter().for_each(|s| walk_stmt(s, e.span, out)),
                }
            }
            ExprKind::Unary { arg, .. } => sub(arg, out),
            ExprKind::Binary { left, right, .. } | ExprKind::Assign { left, right, .. } => {
                sub(left, out);
                sub(right, out)
            }
            ExprKind::Ternary { cond, consequent, alternate } => {
                sub(cond, out);
                sub(consequent, out);
                sub(alternate, out)
            }
            ExprKind::Member { object, prop, .. } => {
                sub(object, out);
                out.push(format!("prop:{}", text(prop.span)));
            }
            ExprKind::Index { object, index } => {
                sub(object, out);
                sub(index, out)
            }
            ExprKind::Call { callee, args } => {
                out.push(format!("call:{}", text(e.span)));
                sub(callee, out);
                args.iter().for_each(|a| sub(a, out))
            }
            ExprKind::OptionalChain { base, ops } => {
                out.push(format!("chain:{}", text(e.span)));
                sub(base, out);
                for op in ops {
                    match op {
                        ChainOp::Member { prop, .. } => out.push(format!("prop:{}", text(prop.span))),
                        ChainOp::Index(i) => sub(i, out),
                        ChainOp::Call(args) => args.iter().for_each(|a| sub(a, out)),
                    }
                }
            }
            ExprKind::Match { subject, arms } => {
                sub(subject, out);
                for arm in arms {
                    if let MatchPattern::Expr(p) = &arm.pattern {
                        sub(p, out)
                    }
                    match &arm.body {
                        MatchBody::Expr(b) => sub(b, out),
                        MatchBody::Block(b) => b.stmts.iter().for_each(|s| walk_stmt(s, e.span, out)),
                    }
                }
            }
        }
    }

    fn walk_stmt(s: &Stmt, parent: Span, out: &mut Vec<String>) {
        assert!(parent.start <= s.span.start && s.span.end <= parent.end, "{:?} outside {:?}", s, parent);
        match &s.kind {
            StmtKind::LetDecl { name, init } => {
                out.push(format!("let:{}", text(name.span)));
                walk_expr(init, s.span, out)
            }
            StmtKind::FnDecl { name, params, body } => {
                out.push(format!("fn:{}", text(name.span)));
                params.iter().for_each(|p| out.push(format!("param:{}", text(p.span))));
                body.stmts.iter().for_each(|b| walk_stmt(b, s.span, out))
            }
            StmtKind::Return(e) => e.iter().for_each(|e| walk_expr(e, s.span, out)),
            StmtKind::If { test, consequent, alternate } => {
                walk_expr(test, s.span, out);
                let blocks = std::iter::once(consequent).chain(alternate.iter());
                blocks.flat_map(|b| b.stmts.iter()).for_each(|b| walk_stmt(b, s.span, out))
            }
            StmtKind::For { item, iterable, body } => {
                out.push(format!("for:{}", text(item.span)));
                walk_expr(iterable, s.span, out);
                body.stmts.iter().for_each(|b| walk_stmt(b, s.span, out))
            }
            StmtKind::Expr(e) => walk_expr(e, s.span, out),
        }
    }

    #[test]
    fn spans_cover_exactly_their_source_text() {
        let program = parse(SRC).unwrap();
        let whole = Span::new(0, SRC.len());
        let mut out = Vec::new();
        for s in &program {
            walk_stmt(s, whole, &mut out);
        }
        let stmts: Vec<&str> = program.iter().map(|s| text(s.span)).collect();
        assert_eq!(stmts[0], "let total = price + tax.rate * 2");
        assert_eq!(stmts[2], "let f = (a, b) => a ?? b");
        assert_eq!(stmts[5], "let m = match total {\n  0 => \"zero\"\n  _ => { -total }\n}");
        assert_eq!(stmts[6], "o?.key[0](1)");
        let want = [
            "let:total", "id:price", "id:tax", "prop:rate",
            "fn:greet", "param:name", "param:greeting",
            "id:greeting", "call:name.upper()", "id:name", "prop:upper",
            "let:f", "param:a", "param:b", "id:a", "id:b",
            "let:o", "key:key", "key:name", "id:name",
            "for:item", "id:o", "prop:key", "call:print(item)", "id:print", "id:item",
            "let:m", "id:total", "id:total",
            "chain:o?.key[0](1)", "id:o", "prop:key",
        ];
        assert_eq!(out, want);
    }

    #[test]
    fn errors_point_at_the_offending_token() {
        let src = "let x = (1 +\n  2,";
        let err = parse(src).unwrap_err();
        assert_eq!(err.message, "Expected ')', got ','");
        assert_eq!((err.line, err.col), (2, 4));
        assert_eq!(&src[err.span.start..err.span.end], ",");

        let err = parse("let live = 1").unwrap_err();
        assert_eq!(err.message, "'live' is a reserved keyword and cannot be used as a variable name");
        let err = parse("live x = 0").unwrap_err();
        assert_eq!(err.message, "'live' is a reserved keyword that ClearCode does not support yet");
        let err = parse("else { 1 }").unwrap_err();
        assert_eq!(err.message, "Unexpected keyword 'else'");
    }
}
