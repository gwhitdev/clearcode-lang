//! Static analysis for editors and `clearcode check`: names, scopes,
//! references and warnings, computed without running the program.
//!
//! Scope rules follow the VM exactly:
//! - The root scope holds the built-in functions and the top-level names.
//! - Every `{ }` block is a scope. A function or lambda adds a scope for its
//!   parameters; a `for` loop adds one for its loop variable.
//! - In code that runs straight away, a name is visible only after the
//!   statement that declares it (`print(x)` before `let x = 1` fails).
//! - A function or lambda body runs later, when it is called, so it can see
//!   every name of the scopes around it, including names declared after it
//!   (this is how recursion and mutual recursion work).
//! - `let x` again in the same scope reassigns the same variable.

use crate::ast::*;
use crate::lexer::{tokenize, TokenKind};
use crate::parser::parse_recovering;
use crate::source::LineIndex;
use crate::stdlib;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Variable,
    Function,
    Parameter,
    LoopVariable,
    Builtin,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    /// The first declaration. `None` for built-ins.
    pub decl: Option<Span>,
    /// Text for hover, e.g. `fn greet(name, greeting)` or `let total`.
    pub detail: String,
    pub scope: usize,
    /// Parameter names when the symbol is a function: `fn f(a, b)` or
    /// `let f = (a, b) => ...`. Built-ins use the standard-library table.
    pub params: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reference {
    /// The name as written: a use, an assignment target or a declaration.
    pub span: Span,
    pub symbol: usize,
    pub is_decl: bool,
    /// A use written as object shorthand `{ name }`, which is also the key.
    /// Renaming it must keep the key: `{ name: newName }`.
    pub is_shorthand: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub span: Span,
    pub severity: Severity,
    /// A stable identifier: `syntax`, `unknown-name`, `use-before-declaration`
    /// or `assign-undeclared`.
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scope {
    pub span: Span,
    pub parent: Option<usize>,
    /// Parameter scope of a function or lambda: its body runs later.
    pub is_function: bool,
    /// Declarations in this scope, in source order: (symbol, end of the
    /// declaring statement). A name is visible to straight-line code after
    /// that end.
    pub entries: Vec<(usize, usize)>,
}

/// A `.name` property access.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberRef {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Analysis {
    pub index: LineIndex,
    /// Every statement that parsed (all of them when there are no syntax errors).
    pub program: Vec<Stmt>,
    pub symbols: Vec<Symbol>,
    pub references: Vec<Reference>,
    pub scopes: Vec<Scope>,
    pub members: Vec<MemberRef>,
    /// Syntax errors first, then warnings, each in source order.
    pub diagnostics: Vec<Diagnostic>,
}

impl Analysis {
    pub fn has_syntax_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.code == "syntax")
    }

    /// The symbol whose name (use or declaration) is at `offset`.
    pub fn symbol_at(&self, offset: usize) -> Option<usize> {
        self.references.iter().find(|r| r.span.contains(offset)).map(|r| r.symbol)
    }

    /// Every use and declaration of a symbol, in source order.
    pub fn references_to(&self, symbol: usize) -> Vec<Reference> {
        let mut refs: Vec<Reference> = self.references.iter().filter(|r| r.symbol == symbol).copied().collect();
        refs.sort_by_key(|r| r.span.start);
        refs.dedup_by_key(|r| r.span);
        refs
    }

    pub fn member_at(&self, offset: usize) -> Option<&MemberRef> {
        self.members.iter().find(|m| m.span.contains(offset))
    }

    /// The innermost scope that contains `offset`.
    pub fn scope_at(&self, offset: usize) -> usize {
        let mut best = 0;
        let text = self.index.text().as_bytes();
        for (i, sc) in self.scopes.iter().enumerate().skip(1) {
            // After a closing `}` the cursor is outside the block; at the end
            // of an expression lambda (`x => x + 1|`) it is still inside.
            let closed = sc.span.end > 0 && text.get(sc.span.end - 1) == Some(&b'}');
            let inside = sc.span.start < offset && (offset < sc.span.end || (!closed && offset == sc.span.end));
            let b = self.scopes[best].span;
            // Later scopes with the same span are nested inside earlier ones.
            if inside && sc.span.end - sc.span.start <= b.end - b.start {
                best = i;
            }
        }
        best
    }

    /// Symbols that code at `offset` can use, innermost first, without
    /// duplicate names.
    pub fn visible_at(&self, offset: usize) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        let mut scope = Some(self.scope_at(offset));
        let mut deferred = false;
        while let Some(i) = scope {
            let s = &self.scopes[i];
            for &(sym, visible_from) in s.entries.iter().rev() {
                let name = self.symbols[sym].name.as_str();
                if (deferred || visible_from <= offset || self.symbols[sym].kind == SymbolKind::Builtin)
                    && !seen.contains(&name)
                {
                    seen.push(name);
                    out.push(sym);
                }
            }
            deferred |= s.is_function;
            scope = s.parent;
        }
        out
    }
}

/// What a call that is being typed is calling.
#[derive(Debug, Clone, PartialEq)]
pub enum Callee {
    /// `name(...)`: a function or built-in.
    Function { name: String, span: Span },
    /// `value.name(...)`: a String or List method.
    Method { name: String },
}

/// Where the code that ends at `offset` starts: 0 normally, or the start of
/// the expression when `offset` is inside the `{expr}` of a double-quoted
/// string (which is still unclosed in the text before `offset`). `None` when
/// `offset` is inside plain string text or an unclosed block comment.
fn code_start(text: &str, offset: usize) -> Option<usize> {
    let before = text.get(..offset)?;
    let err = match tokenize(before) {
        Ok(_) => return Some(0),
        Err(e) => e,
    };
    let quote = err.span.start;
    if err.message != "Unclosed string" || before.as_bytes().get(quote) != Some(&b'"') {
        return None;
    }
    // The outermost `{` after the quote that is not closed yet (escaped
    // braces do not count; inner braces belong to objects in the expression).
    let mut open: Vec<usize> = Vec::new();
    let mut chars = before[quote + 1..].char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '{' => open.push(quote + 1 + i),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    open.first().map(|brace| brace + 1)
}

/// Keywords that start a statement, so cannot be inside a call's arguments.
fn starts_statement(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Kw(k) if matches!(k.as_str(), "let" | "fn" | "return" | "if" | "for"))
}

/// The call whose argument list contains `offset`, and the 0-based index of
/// the argument being typed. Works on incomplete code (`f(1, `) because it
/// only needs the tokens before `offset`, also inside `"{...}"`.
pub fn call_context(text: &str, offset: usize) -> Option<(Callee, usize)> {
    let start = code_start(text, offset)?;
    let tokens = tokenize(&text[start..offset]).ok()?;
    let mut depth = 0usize;
    let mut commas = 0usize;
    for i in (0..tokens.len()).rev() {
        match &tokens[i].kind {
            TokenKind::Punct(')' | ']' | '}') => depth += 1,
            TokenKind::Punct('[' | '{') if depth > 0 => depth -= 1,
            TokenKind::Punct('[' | '{') => return None,
            TokenKind::Punct('(') if depth > 0 => depth -= 1,
            TokenKind::Punct('(') => {
                let callee = i.checked_sub(1).map(|j| &tokens[j])?;
                let TokenKind::Ident(name) = &callee.kind else { return None };
                let is_method = i >= 2 && is_dot(&tokens[i - 2].kind);
                let callee = if is_method {
                    Callee::Method { name: name.clone() }
                } else {
                    let span = Span::new(callee.span.start + start, callee.span.end + start);
                    Callee::Function { name: name.clone(), span }
                };
                return Some((callee, commas));
            }
            TokenKind::Punct(',') if depth == 0 => commas += 1,
            // A new statement: an unclosed `(` before it is not this call.
            k if depth == 0 && starts_statement(k) => return None,
            _ => {}
        }
    }
    None
}

fn is_dot(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Punct('.')) || matches!(kind, TokenKind::Op(o) if o == "?.")
}

/// What to complete at `offset`.
#[derive(Debug, Clone, PartialEq)]
pub enum CompletionContext {
    /// After `value.` or `value?.`: a property or method. `prefix` is the part
    /// of the name already typed.
    Member { prefix: String },
    /// Anywhere else a name or keyword can start (also inside `"{...}"`).
    Name { prefix: String },
    /// Inside string text, a comment or a number: nothing to complete.
    None,
}

pub fn completion_context(text: &str, offset: usize) -> CompletionContext {
    let Some(before) = text.get(..offset) else { return CompletionContext::None };
    // The identifier characters just before the cursor.
    let word_start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '_' || *c == '$')
        .last()
        .map_or(offset, |(i, _)| i);
    let prefix = before[word_start..].to_string();
    if prefix.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return CompletionContext::None;
    }
    let Some(start) = code_start(text, word_start) else { return CompletionContext::None };
    let Ok(tokens) = tokenize(&before[start..word_start]) else { return CompletionContext::None };
    let mut last = tokens.iter().rev().filter(|t| !matches!(t.kind, TokenKind::Eof));
    let (k1, k2) = (last.next(), last.next());
    // Only whitespace and comments lie between the last token and the word:
    // a `//` there means the cursor is in a line comment.
    let gap_start = start + k1.map_or(0, |t| t.span.end);
    if before[gap_start..word_start].contains("//") {
        return CompletionContext::None;
    }
    match (k1.map(|t| &t.kind), k2.map(|t| &t.kind)) {
        // `1.`: a number has no members.
        (Some(k), Some(TokenKind::Number(_))) if is_dot(k) => CompletionContext::None,
        (Some(k), _) if is_dot(k) => CompletionContext::Member { prefix },
        _ => CompletionContext::Name { prefix },
    }
}

/// Analyse a source text.
pub fn analyze(source: &str) -> Analysis {
    let (program, errors) = parse_recovering(source);
    let mut a = Analyzer {
        out: Analysis {
            index: LineIndex::new(source),
            program: Vec::new(),
            symbols: Vec::new(),
            references: Vec::new(),
            scopes: Vec::new(),
            members: Vec::new(),
            diagnostics: errors
                .into_iter()
                .map(|e| Diagnostic { span: e.span, severity: Severity::Error, code: "syntax", message: e.message })
                .collect(),
        },
        stack: Vec::new(),
        cursor: Vec::new(),
    };
    let root = a.push_scope(Span::new(0, source.len()), false);
    for b in stdlib::FUNCTIONS {
        let sym = a.new_symbol(b.name, SymbolKind::Builtin, None, b.signature.to_string(), root);
        a.out.scopes[root].entries.push((sym, 0));
    }
    a.block(&program, root);
    a.out.program = program;
    let mut warnings: Vec<Diagnostic> = a.out.diagnostics.split_off(
        a.out.diagnostics.iter().take_while(|d| d.code == "syntax").count(),
    );
    warnings.sort_by_key(|d| d.span.start);
    a.out.diagnostics.extend(warnings);
    a.out
}

struct Analyzer {
    out: Analysis,
    /// Open scopes, innermost last.
    stack: Vec<usize>,
    /// Per open scope: the offset reached by straight-line code, i.e. the
    /// start of the statement being analysed in that scope.
    cursor: Vec<usize>,
}

impl Analyzer {
    fn push_scope(&mut self, span: Span, is_function: bool) -> usize {
        let id = self.out.scopes.len();
        self.out.scopes.push(Scope { span, parent: self.stack.last().copied(), is_function, entries: Vec::new() });
        self.stack.push(id);
        self.cursor.push(span.start);
        id
    }

    fn pop_scope(&mut self) {
        self.stack.pop();
        self.cursor.pop();
    }

    fn new_symbol(&mut self, name: &str, kind: SymbolKind, decl: Option<Span>, detail: String, scope: usize) -> usize {
        self.out.symbols.push(Symbol { name: name.to_string(), kind, decl, detail, scope, params: None });
        self.out.symbols.len() - 1
    }

    fn warn(&mut self, span: Span, code: &'static str, message: String) {
        self.out.diagnostics.push(Diagnostic { span, severity: Severity::Warning, code, message });
    }

    /// Declare a name in the innermost scope, visible to straight-line code
    /// from `visible_from`. A name declared again in the same scope is the
    /// same variable.
    fn declare(&mut self, name: &Name, kind: SymbolKind, detail: String, visible_from: usize) -> usize {
        let scope = *self.stack.last().unwrap();
        let existing = self.out.scopes[scope]
            .entries
            .iter()
            .map(|&(sym, _)| sym)
            // A user declaration of a built-in's name (`let print = 1`) is a
            // new variable, not the built-in.
            .find(|&sym| self.out.symbols[sym].name == name.text && self.out.symbols[sym].kind != SymbolKind::Builtin);
        let sym = match existing {
            Some(sym) => sym,
            None => self.new_symbol(&name.text, kind, Some(name.span), detail, scope),
        };
        self.out.scopes[scope].entries.push((sym, visible_from));
        self.out.references.push(Reference { span: name.span, symbol: sym, is_decl: true, is_shorthand: false });
        sym
    }

    /// Find what `name` refers to at the current point. Returns the symbol and
    /// whether it is declared only later in straight-line code.
    fn lookup(&self, name: &str) -> Option<(usize, bool)> {
        let mut deferred = false;
        let mut later: Option<usize> = None;
        for (depth, &scope) in self.stack.iter().enumerate().rev() {
            let s = &self.out.scopes[scope];
            let reached = self.cursor[depth];
            for &(sym, visible_from) in s.entries.iter().rev() {
                if self.out.symbols[sym].name != name {
                    continue;
                }
                let builtin = self.out.symbols[sym].kind == SymbolKind::Builtin;
                if deferred || builtin || visible_from <= reached {
                    return Some((sym, false));
                }
                later.get_or_insert(sym);
            }
            deferred |= s.is_function;
        }
        later.map(|sym| (sym, true))
    }

    fn use_name(&mut self, name: &str, span: Span, is_assignment: bool) {
        self.use_name_as(name, span, is_assignment, false)
    }

    fn use_name_as(&mut self, name: &str, span: Span, is_assignment: bool, is_shorthand: bool) {
        let reference = |symbol| Reference { span, symbol, is_decl: false, is_shorthand };
        match self.lookup(name) {
            Some((sym, false)) => self.out.references.push(reference(sym)),
            Some((sym, true)) => {
                self.out.references.push(reference(sym));
                self.warn(span, "use-before-declaration", format!("'{name}' is used before it is declared"));
            }
            None if is_assignment => self.warn(
                span,
                "assign-undeclared",
                format!("Cannot assign to undeclared variable '{name}'; declare it with `let {name} = ...`"),
            ),
            None => self.warn(span, "unknown-name", format!("Unknown name '{name}'")),
        }
    }

    /// Analyse statements in the innermost scope. Every `let` and `fn` of the
    /// block is registered first, so that function bodies can see names
    /// declared after them.
    fn block(&mut self, stmts: &[Stmt], scope: usize) {
        debug_assert_eq!(self.stack.last(), Some(&scope));
        let depth = self.stack.len() - 1;
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::LetDecl { name, init } => {
                    let sym = self.declare(name, SymbolKind::Variable, format!("let {}", name.text), stmt.span.end);
                    if let ExprKind::Lambda { params, .. } = &init.kind {
                        let params: Vec<String> = params.iter().map(|p| p.text.clone()).collect();
                        let s = &mut self.out.symbols[sym];
                        if s.decl == Some(name.span) {
                            s.detail = format!("let {} = ({}) => ...", name.text, params.join(", "));
                            s.params = Some(params);
                        }
                    }
                }
                StmtKind::FnDecl { name, params, .. } => {
                    let params: Vec<String> = params.iter().map(|p| p.text.clone()).collect();
                    let detail = format!("fn {}({})", name.text, params.join(", "));
                    let sym = self.declare(name, SymbolKind::Function, detail, stmt.span.end);
                    if self.out.symbols[sym].decl == Some(name.span) {
                        self.out.symbols[sym].params = Some(params);
                    }
                }
                _ => {}
            }
        }
        for stmt in stmts {
            self.cursor[depth] = stmt.span.start;
            self.stmt(stmt);
        }
        self.cursor[depth] = self.out.scopes[scope].span.end;
    }

    fn sub_block(&mut self, b: &Block) {
        let scope = self.push_scope(b.span, false);
        self.block(&b.stmts, scope);
        self.pop_scope();
    }

    fn function(&mut self, span: Span, params: &[Name], body: &LambdaBody) {
        self.push_scope(span, true);
        for p in params {
            self.declare(p, SymbolKind::Parameter, format!("parameter {}", p.text), span.start);
        }
        match body {
            LambdaBody::Expr(e) => self.expr(e),
            LambdaBody::Block(b) => self.sub_block(b),
        }
        self.pop_scope();
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::LetDecl { init, .. } => self.expr(init),
            StmtKind::FnDecl { params, body, .. } => {
                self.push_scope(stmt.span, true);
                for p in params {
                    self.declare(p, SymbolKind::Parameter, format!("parameter {}", p.text), stmt.span.start);
                }
                self.sub_block(body);
                self.pop_scope();
            }
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(e)
                }
            }
            StmtKind::If { test, consequent, alternate } => {
                self.expr(test);
                self.sub_block(consequent);
                if let Some(alt) = alternate {
                    self.sub_block(alt);
                }
            }
            StmtKind::For { item, iterable, body } => {
                self.expr(iterable);
                self.push_scope(stmt.span, false);
                self.declare(item, SymbolKind::LoopVariable, format!("for {}", item.text), stmt.span.start);
                self.sub_block(body);
                self.pop_scope();
            }
            StmtKind::Expr(e) => self.expr(e),
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Literal(_) => {}
            ExprKind::Ident(name) => self.use_name(name, e.span, false),
            ExprKind::Template(parts) | ExprKind::List(parts) => parts.iter().for_each(|p| self.expr(p)),
            ExprKind::Object(entries) => {
                for (key, value) in entries {
                    match &value.kind {
                        // Shorthand `{ name }`: the value is the key itself.
                        ExprKind::Ident(name) if value.span == key.span => {
                            self.use_name_as(name, value.span, false, true)
                        }
                        _ => self.expr(value),
                    }
                }
            }
            ExprKind::Lambda { params, body } => self.function(e.span, params, body),
            ExprKind::Unary { arg, .. } => self.expr(arg),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::Ternary { cond, consequent, alternate } => {
                self.expr(cond);
                self.expr(consequent);
                self.expr(alternate);
            }
            ExprKind::Assign { op, left, right } => {
                // The VM evaluates the right side first.
                self.expr(right);
                match &left.kind {
                    ExprKind::Ident(name) => self.use_name(name, left.span, op == "="),
                    _ => self.expr(left),
                }
            }
            ExprKind::Member { object, prop, .. } => {
                self.expr(object);
                self.out.members.push(MemberRef { name: prop.text.clone(), span: prop.span });
            }
            ExprKind::Index { object, index } => {
                self.expr(object);
                self.expr(index);
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                args.iter().for_each(|a| self.expr(a));
            }
            ExprKind::OptionalChain { base, ops } => {
                self.expr(base);
                for op in ops {
                    match op {
                        ChainOp::Member { prop, .. } => {
                            self.out.members.push(MemberRef { name: prop.text.clone(), span: prop.span });
                        }
                        ChainOp::Index(i) => self.expr(i),
                        ChainOp::Call(args) => args.iter().for_each(|a| self.expr(a)),
                    }
                }
            }
            ExprKind::Match { subject, arms } => {
                self.expr(subject);
                for arm in arms {
                    if let MatchPattern::Expr(p) = &arm.pattern {
                        self.expr(p);
                    }
                    match &arm.body {
                        MatchBody::Expr(b) => self.expr(b),
                        MatchBody::Block(b) => self.sub_block(b),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warnings(src: &str) -> Vec<(String, String)> {
        analyze(src)
            .diagnostics
            .iter()
            .map(|d| (d.code.to_string(), src[d.span.start..d.span.end].to_string()))
            .collect()
    }

    fn names_at(src: &str, marker: &str) -> Vec<String> {
        let a = analyze(&src.replace(marker, ""));
        let offset = src.find(marker).unwrap();
        a.visible_at(offset)
            .into_iter()
            .map(|s| a.symbols[s].name.clone())
            .filter(|n| stdlib::function(n).is_none())
            .collect()
    }

    #[test]
    fn scope_rules_match_the_vm() {
        // Recursion, mutual recursion and closures see later declarations.
        assert!(warnings("fn even(n) { return n == 0 or odd(n - 1) }\nfn odd(n) { return n != 0 and even(n - 1) }\neven(4)").is_empty());
        assert!(warnings("let f = n => g(n)\nlet g = n => n\nf(1)").is_empty());
        // Straight-line code does not.
        assert_eq!(warnings("print(x)\nlet x = 1"), [("use-before-declaration".into(), "x".into())]);
        assert_eq!(warnings("let x = x + 1"), [("use-before-declaration".into(), "x".into())]);
        // A block's names end with the block.
        assert_eq!(warnings("if true { let y = 1 }\ny"), [("unknown-name".into(), "y".into())]);
        assert_eq!(warnings("for i in [1] { }\ni"), [("unknown-name".into(), "i".into())]);
        assert_eq!(warnings("prnt(1)"), [("unknown-name".into(), "prnt".into())]);
        assert_eq!(warnings("total = 1"), [("assign-undeclared".into(), "total".into())]);
        assert!(warnings("let t = 0\nt = t + 1\nt += 2").is_empty());
        // Object shorthand and interpolation are uses.
        assert_eq!(warnings("let o = { nme }\n\"{o} {missing}\""), [
            ("unknown-name".into(), "nme".into()),
            ("unknown-name".into(), "missing".into()),
        ]);
    }

    #[test]
    fn references_link_uses_to_declarations() {
        let src = "let total = 1\nfn add(n) { return total + n }\nlet total = add(2)\ntotal";
        let a = analyze(src);
        assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
        let use_offset = src.rfind("total").unwrap();
        let sym = a.symbol_at(use_offset).unwrap();
        assert_eq!(a.symbols[sym].kind, SymbolKind::Variable);
        // Both `let total` declarations are the same variable.
        let spans: Vec<usize> = a.references_to(sym).iter().map(|r| r.span.start).collect();
        let expect: Vec<usize> = src.match_indices("total").map(|(i, _)| i).collect();
        assert_eq!(spans, expect);
        let n = a.symbol_at(src.find("+ n").unwrap() + 2).unwrap();
        assert_eq!(a.symbols[n].detail, "parameter n");
        let add = a.symbol_at(src.find("add(2)").unwrap()).unwrap();
        assert_eq!(a.symbols[add].detail, "fn add(n)");
    }

    #[test]
    fn a_variable_named_like_a_builtin_is_its_own_symbol() {
        let src = "print(1)\nlet print = 2\nprint";
        let a = analyze(src);
        let first = a.symbol_at(0).unwrap();
        let last = a.symbol_at(src.len() - 1).unwrap();
        assert_eq!(a.symbols[first].kind, SymbolKind::Builtin);
        assert_eq!(a.symbols[last].kind, SymbolKind::Variable);
        assert_eq!(a.symbols[last].decl.map(|d| &src[d.start..d.end]), Some("print"));
    }

    #[test]
    fn syntax_errors_are_recovered_per_statement() {
        let src = "let a = (1\nlet b = 2\nfn f() {\n  let c = )\n  return b\n}\nlet d = ]";
        let a = analyze(src);
        let errors: Vec<usize> = a.diagnostics.iter().filter(|d| d.code == "syntax").map(|d| a.index.line_col(d.span.start).0).collect();
        assert_eq!(errors, [2, 4, 7]);
        // The statements that parsed are still analysed.
        assert!(a.symbol_at(src.find("return b").unwrap() + 7).is_some());
        assert!(!a.diagnostics.iter().any(|d| d.severity == Severity::Warning));
    }

    #[test]
    fn visible_names_depend_on_the_cursor() {
        let src = "let a = 1\nfn f(p) {\n  let inner = 2\n  |\n}\nlet b = 3";
        // Inside a function body, later top-level names are visible too.
        assert_eq!(names_at(src, "|"), ["inner", "p", "b", "f", "a"]);
        let src = "let a = 1\n|\nlet b = 2";
        assert_eq!(names_at(src, "|"), ["a"]);
        let src = "if true { let x = 1 } else { | }";
        assert!(names_at(src, "|").is_empty());
        // Right after a block's `}` its names are out of scope...
        assert!(names_at("if true { let y = 1 }|", "|").is_empty());
        // ...but at the end of an expression lambda its parameter is not.
        assert_eq!(names_at("let f = x => x + y|", "|"), ["x", "f"]);
    }

    #[test]
    fn call_context_finds_the_argument_being_typed() {
        let f = |src: &str| call_context(src, src.len());
        assert_eq!(f("max(1, "), Some((Callee::Function { name: "max".into(), span: Span::new(0, 3) }, 1)));
        assert_eq!(f("max(1, [2, 3], "), Some((Callee::Function { name: "max".into(), span: Span::new(0, 3) }, 2)));
        assert_eq!(f("\"a\".replace(x"), Some((Callee::Method { name: "replace".into() }, 0)));
        assert_eq!(f("f(g(1), "), Some((Callee::Function { name: "f".into(), span: Span::new(0, 1) }, 1)));
        assert_eq!(f("f(1)"), None);
        assert_eq!(f("\"{max(1, "), Some((Callee::Function { name: "max".into(), span: Span::new(2, 5) }, 1)));
        // An unclosed `(` on an earlier statement is not the current call.
        assert_eq!(f("foo(\nlet x = 1\nbar"), None);
        assert_eq!(f("foo(1,\n  2, "), Some((Callee::Function { name: "foo".into(), span: Span::new(0, 3) }, 2)));
        assert_eq!(f("[1, "), None);
    }

    #[test]
    fn completion_context_knows_members_names_and_strings() {
        let c = |src: &str| completion_context(src, src.len());
        assert_eq!(c("list.fi"), CompletionContext::Member { prefix: "fi".into() });
        assert_eq!(c("a?."), CompletionContext::Member { prefix: "".into() });
        assert_eq!(c("let x = pri"), CompletionContext::Name { prefix: "pri".into() });
        assert_eq!(c("\"text na"), CompletionContext::None);
        // Inside `{expr}` of a string: code, even before the string is closed.
        assert_eq!(c("\"text {na"), CompletionContext::Name { prefix: "na".into() });
        assert_eq!(c("\"a {b} {xs.fi"), CompletionContext::Member { prefix: "fi".into() });
        assert_eq!(c("\"a {b} c"), CompletionContext::None);
        assert_eq!(c("\"a \\{b"), CompletionContext::None);
        // A `//` inside a multi-line string is not a comment.
        assert_eq!(c("let s = \"x\nhttp://y\"\npr"), CompletionContext::Name { prefix: "pr".into() });
        assert_eq!(c("x // note pr"), CompletionContext::None);
        assert_eq!(c("1."), CompletionContext::None);
        assert_eq!(c("let s = \"a // b\"\npr"), CompletionContext::Name { prefix: "pr".into() });
    }
}
