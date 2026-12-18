//! ClearCode AST definitions (v0.4)
//!
//! Every statement, expression and declared name carries a `Span`: byte offsets
//! into the original source. Editors (the language server) map spans to lines
//! and columns; the VM ignores them.

/// A byte range `start..end` in the original source text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }

    /// The smallest span that covers both `self` and `other`.
    pub fn to(self, other: Span) -> Span {
        Span { start: self.start.min(other.start), end: self.end.max(other.end) }
    }

    pub fn contains(self, offset: usize) -> bool {
        self.start <= offset && offset <= self.end
    }
}

/// A name written in the source: a declared variable, function, parameter,
/// loop item, object key or property name.
#[derive(Debug, Clone, PartialEq)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

/// Statements in `{ }`. `span` covers the braces. The single `if` of an
/// `else if` is a block without braces; its span is that statement's span.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    LetDecl { name: Name, init: Expr },
    FnDecl { name: Name, params: Vec<Name>, body: Block },
    Return(Option<Expr>),
    If { test: Expr, consequent: Block, alternate: Option<Block> },
    For { item: Name, iterable: Expr, body: Block },
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Number(f64),
    Str(String),
    Bool(bool),
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchPattern {
    Wildcard,
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub pattern: MatchPattern,
    pub body: MatchBody,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchBody {
    Expr(Expr),
    Block(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub enum LambdaBody {
    Expr(Box<Expr>),
    Block(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChainOp {
    Member { prop: Name, optional: bool },
    Index(Expr),
    Call(Vec<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Expr { kind, span }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Literal(Literal),
    Ident(String),
    Template(Vec<Expr>),
    List(Vec<Expr>),
    /// `{ key: value }`. Shorthand `{ key }` stores an `Ident` value with the key's span.
    Object(Vec<(Name, Expr)>),
    Lambda { params: Vec<Name>, body: LambdaBody },
    Unary { op: String, arg: Box<Expr> },
    Binary { op: String, left: Box<Expr>, right: Box<Expr> },
    Ternary { cond: Box<Expr>, consequent: Box<Expr>, alternate: Box<Expr> },
    Assign { op: String, left: Box<Expr>, right: Box<Expr> },
    Member { object: Box<Expr>, prop: Name, optional: bool },
    Index { object: Box<Expr>, index: Box<Expr> },
    Call { callee: Box<Expr>, args: Vec<Expr> },
    OptionalChain { base: Box<Expr>, ops: Vec<ChainOp> },
    Match { subject: Box<Expr>, arms: Vec<MatchArm> },
}
