//! ClearCode AST definitions (v0.3)

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    LetDecl { name: String, init: Expr },
    FnDecl { name: String, params: Vec<String>, body: Vec<Stmt> },
    Return(Option<Expr>),
    If { test: Expr, consequent: Vec<Stmt>, alternate: Option<Vec<Stmt>> },
    For { item: String, iterable: Expr, body: Vec<Stmt> },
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
    Block(Vec<Stmt>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum LambdaBody {
    Expr(Box<Expr>),
    Block(Vec<Stmt>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChainOp {
    Member { prop: String, optional: bool },
    Index(Expr),
    Call(Vec<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Literal(Literal),
    Ident(String),
    Template(Vec<Expr>),
    List(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    Lambda { params: Vec<String>, body: LambdaBody },
    Unary { op: String, arg: Box<Expr> },
    Binary { op: String, left: Box<Expr>, right: Box<Expr> },
    Ternary { cond: Box<Expr>, consequent: Box<Expr>, alternate: Box<Expr> },
    Assign { op: String, left: Box<Expr>, right: Box<Expr> },
    Member { object: Box<Expr>, prop: String, optional: bool },
    Index { object: Box<Expr>, index: Box<Expr> },
    Call { callee: Box<Expr>, args: Vec<Expr> },
    OptionalChain { base: Box<Expr>, ops: Vec<ChainOp> },
    Match { subject: Box<Expr>, arms: Vec<MatchArm> },
}
