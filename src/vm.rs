//! ClearCode Sandboxed VM (v0.3, Rust)
//!
//! Enforces SPEC.md guarantees:
//!   - Bounded step budget (`max_steps`, default 100_000) with size-weighted charging
//!   - Bounded call depth (`max_call_depth`, default 64) preventing native stack overflow
//!   - Bounded memory budget (`max_bytes`, default 16 MiB) preventing host OOM
//!   - Cycle-safe `==` equality and `format_display` (no crash on self-referencing lists/objects)
//!   - Capability-gated `print` (`allow_print`, default `false`)
//!   - Strict value equality, prototype-safe property access, and 100% JS/Rust portable stdlib

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::rc::Rc;

use crate::ast::*;
use crate::parser::parse;

#[derive(Debug, Clone, PartialEq)]
pub enum ClearCodeError {
    Syntax(String),
    Runtime(String),
    StepLimitExceeded(usize),
    CallDepthExceeded(usize),
    MemoryLimitExceeded(usize),
}

impl fmt::Display for ClearCodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(s) => write!(f, "SyntaxError: {s}"),
            Self::Runtime(s) => write!(f, "RuntimeError: {s}"),
            Self::StepLimitExceeded(limit) => {
                write!(f, "ClearCodeLimitError: execution exceeded step limit ({limit})")
            }
            Self::CallDepthExceeded(limit) => {
                write!(f, "ClearCodeLimitError: call stack exceeded max depth ({limit})")
            }
            Self::MemoryLimitExceeded(limit) => {
                write!(f, "ClearCodeLimitError: allocation exceeded memory limit ({limit} bytes)")
            }
        }
    }
}

impl std::error::Error for ClearCodeError {}

#[derive(Clone)]
pub enum Value {
    Number(f64),
    Str(String),
    Bool(bool),
    None,
    List(Rc<RefCell<Vec<Value>>>),
    Object(Rc<RefCell<BTreeMap<String, Value>>>),
    Function {
        params: Vec<String>,
        body: LambdaBody,
        closure: Rc<RefCell<Env>>,
        is_lambda: bool,
    },
    NativeFn(String),
    BoundMethod {
        receiver: Box<Value>,
        method: String,
    },
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.format_display())
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        let mut seen = HashSet::new();
        self.eq_inner(other, &mut seen)
    }
}

impl Value {
    fn eq_inner(&self, other: &Self, seen: &mut HashSet<(usize, usize)>) -> bool {
        match (self, other) {
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::None, Value::None) => true,
            (Value::List(a), Value::List(b)) => {
                let pa = Rc::as_ptr(a) as usize;
                let pb = Rc::as_ptr(b) as usize;
                if pa == pb {
                    return true;
                }
                if !seen.insert((pa, pb)) {
                    return true;
                }
                let a_ref = a.borrow();
                let b_ref = b.borrow();
                if a_ref.len() != b_ref.len() {
                    return false;
                }
                a_ref
                    .iter()
                    .zip(b_ref.iter())
                    .all(|(x, y)| x.eq_inner(y, seen))
            }
            (Value::Object(a), Value::Object(b)) => {
                let pa = Rc::as_ptr(a) as usize;
                let pb = Rc::as_ptr(b) as usize;
                if pa == pb {
                    return true;
                }
                if !seen.insert((pa, pb)) {
                    return true;
                }
                let a_ref = a.borrow();
                let b_ref = b.borrow();
                if a_ref.len() != b_ref.len() {
                    return false;
                }
                a_ref.iter().all(|(k, v)| {
                    b_ref.get(k).map_or(false, |bv| v.eq_inner(bv, seen))
                })
            }
            _ => false, // Strict equality — never loose coercion!
        }
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            Value::None => false,
            Value::Bool(b) => *b,
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(s) => !s.is_empty(),
            _ => true,
        }
    }

    pub fn format_display(&self) -> String {
        let mut out = String::new();
        let mut seen = HashSet::new();
        self.write_display(&mut out, &mut seen, usize::MAX);
        out
    }

    /// Render into `out`, stopping as soon as `out` grows past `limit` bytes.
    /// Returns `false` if the limit was exceeded. Every list/object visited
    /// appends at least two bytes, so the work done is bounded by `limit`
    /// even for values that share sub-lists (DAGs) and would expand exponentially.
    fn write_display(&self, out: &mut String, seen: &mut HashSet<usize>, limit: usize) -> bool {
        match self {
            Value::None => out.push_str("none"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Number(n) => out.push_str(&format_js_number(*n)),
            Value::Str(s) => {
                if out.len().saturating_add(s.len()) > limit {
                    return false;
                }
                out.push_str(s);
            }
            Value::List(items) => {
                let ptr = Rc::as_ptr(items) as usize;
                if !seen.insert(ptr) {
                    out.push_str("[Circular]");
                    return out.len() <= limit;
                }
                out.push('[');
                for (i, v) in items.borrow().iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    if out.len() > limit || !v.write_display(out, seen, limit) {
                        return false;
                    }
                }
                out.push(']');
                seen.remove(&ptr);
            }
            Value::Object(map) => {
                let ptr = Rc::as_ptr(map) as usize;
                if !seen.insert(ptr) {
                    out.push_str("{Circular}");
                    return out.len() <= limit;
                }
                out.push_str("{ ");
                for (i, (k, v)) in map.borrow().iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    if out.len().saturating_add(k.len()) > limit {
                        return false;
                    }
                    out.push_str(k);
                    out.push_str(": ");
                    if !v.write_display(out, seen, limit) {
                        return false;
                    }
                }
                out.push_str(" }");
                seen.remove(&ptr);
            }
            Value::Function { .. } | Value::NativeFn(_) | Value::BoundMethod { .. } => out.push_str("<fn>"),
        }
        out.len() <= limit
    }
}

/// Format IEEE-754 f64 with JS parity (`Infinity`, `-Infinity`, `NaN`, `-0.0` -> `"0"`).
fn format_js_number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n.is_sign_positive() {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    if n == 0.0 {
        return "0".into();
    }
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        n.to_string()
    }
}

/// JS `Math.round` semantics: ties round toward +Infinity (`round(-2.5) == -2`).
fn js_round(n: f64) -> f64 {
    if n.is_nan() || n.is_infinite() || n == 0.0 {
        return n;
    }
    if n >= -0.5 && n < 0.0 {
        return -0.0;
    }
    (n + 0.5).floor()
}

/// Compute JS-style slice bounds `(start, end)` for a collection of length `len`.
fn normalize_slice_bounds(len: usize, start_arg: Option<&Value>, end_arg: Option<&Value>) -> (usize, usize) {
    let ilen = len as isize;
    let resolve = |val: Option<&Value>, default: isize| -> usize {
        let raw = match val {
            Some(Value::Number(n)) if !n.is_nan() => {
                if n.is_infinite() {
                    if n.is_sign_positive() { ilen } else { 0 }
                } else {
                    n.trunc() as isize
                }
            }
            Some(Value::None) | None => default,
            _ => 0,
        };
        let adjusted = if raw < 0 { (ilen + raw).max(0) } else { raw.min(ilen) };
        adjusted as usize
    };
    let s = resolve(start_arg, 0);
    let e = resolve(end_arg, ilen);
    if e <= s { (s, s) } else { (s, e) }
}

pub struct Env {
    parent: Option<Rc<RefCell<Env>>>,
    vars: BTreeMap<String, Value>,
}

impl Env {
    fn new(parent: Option<Rc<RefCell<Env>>>) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            parent,
            vars: BTreeMap::new(),
        }))
    }

    fn define(&mut self, name: String, val: Value) {
        self.vars.insert(name, val);
    }

    fn get(&self, name: &str) -> Result<Value, ClearCodeError> {
        if let Some(v) = self.vars.get(name) {
            return Ok(v.clone());
        }
        if let Some(ref p) = self.parent {
            return p.borrow().get(name);
        }
        Err(ClearCodeError::Runtime(format!("Unknown variable '{name}'")))
    }

    fn set(&mut self, name: &str, val: Value) -> Result<Value, ClearCodeError> {
        if self.vars.contains_key(name) {
            self.vars.insert(name.to_string(), val.clone());
            return Ok(val);
        }
        if let Some(ref p) = self.parent {
            return p.borrow_mut().set(name, val);
        }
        Err(ClearCodeError::Runtime(format!(
            "Cannot assign to undeclared variable '{name}'"
        )))
    }
}

pub struct EvalOptions {
    pub max_steps: usize,
    pub max_call_depth: usize,
    pub max_bytes: usize,
    pub allow_print: bool,
    pub print_to_stdout: bool,
}

impl Default for EvalOptions {
    fn default() -> Self {
        Self {
            max_steps: 100_000,
            max_call_depth: 64,
            max_bytes: 16 * 1024 * 1024, // 16 MiB bounded memory
            allow_print: false,          // Capability-gated per SPEC §6
            print_to_stdout: false,
        }
    }
}

pub struct EvalResult {
    pub value: Value,
    pub output: Vec<String>,
    pub steps: usize,
    pub allocated_bytes: usize,
}

enum EvalControl {
    Return(Value),
    Err(ClearCodeError),
}

impl From<ClearCodeError> for EvalControl {
    fn from(e: ClearCodeError) -> Self {
        EvalControl::Err(e)
    }
}

struct Vm {
    steps: usize,
    max_steps: usize,
    call_depth: usize,
    max_call_depth: usize,
    allocated_bytes: usize,
    max_bytes: usize,
    output: Vec<String>,
    allow_print: bool,
    print_to_stdout: bool,
    tracked_envs: Vec<Rc<RefCell<Env>>>,
}

fn is_blocked_prop(prop: &str) -> bool {
    matches!(prop, "__proto__" | "constructor" | "prototype")
}

impl Vm {
    fn new_env(&mut self, parent: Option<Rc<RefCell<Env>>>) -> Rc<RefCell<Env>> {
        let env = Env::new(parent);
        self.tracked_envs.push(Rc::clone(&env));
        env
    }

    fn tick(&mut self) -> Result<(), ClearCodeError> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(ClearCodeError::StepLimitExceeded(self.max_steps));
        }
        Ok(())
    }

    /// Render a value for string conversion without exceeding the remaining
    /// byte budget. Unbounded `format_display` on a shared-structure list
    /// (`a = [a, a]` repeated) would expand exponentially before any charge.
    fn display(&self, v: &Value) -> Result<String, ClearCodeError> {
        let limit = self.max_bytes.saturating_sub(self.allocated_bytes);
        let mut out = String::new();
        let mut seen = HashSet::new();
        if v.write_display(&mut out, &mut seen, limit) {
            Ok(out)
        } else {
            Err(ClearCodeError::MemoryLimitExceeded(self.max_bytes))
        }
    }

    fn display_arg(&self, args: &[Value], idx: usize) -> Result<String, ClearCodeError> {
        match args.get(idx) {
            Some(v) => self.display(v),
            None => Ok(String::new()),
        }
    }

    fn charge_bytes(&mut self, bytes: usize) -> Result<(), ClearCodeError> {
        self.allocated_bytes = self.allocated_bytes.saturating_add(bytes);
        if self.allocated_bytes > self.max_bytes {
            return Err(ClearCodeError::MemoryLimitExceeded(self.max_bytes));
        }
        let extra_steps = bytes / 1024;
        if extra_steps > 0 {
            self.steps = self.steps.saturating_add(extra_steps);
            if self.steps > self.max_steps {
                return Err(ClearCodeError::StepLimitExceeded(self.max_steps));
            }
        }
        Ok(())
    }

    fn eval_block(&mut self, stmts: &[Stmt], parent: &Rc<RefCell<Env>>) -> Result<Value, EvalControl> {
        let scope = self.new_env(Some(Rc::clone(parent)));
        let mut last = Value::None;
        for stmt in stmts {
            last = self.eval_stmt(stmt, &scope)?;
        }
        Ok(last)
    }

    fn eval_stmt(&mut self, stmt: &Stmt, env: &Rc<RefCell<Env>>) -> Result<Value, EvalControl> {
        self.tick()?;
        match stmt {
            Stmt::LetDecl { name, init } => {
                let val = self.eval_expr(init, env)?;
                env.borrow_mut().define(name.clone(), val.clone());
                Ok(val)
            }
            Stmt::FnDecl { name, params, body } => {
                let func = Value::Function {
                    params: params.clone(),
                    body: LambdaBody::Block(body.clone()),
                    closure: Rc::clone(env),
                    is_lambda: false,
                };
                env.borrow_mut().define(name.clone(), func.clone());
                Ok(func)
            }
            Stmt::Return(expr) => {
                let val = match expr {
                    Some(e) => self.eval_expr(e, env)?,
                    None => Value::None,
                };
                Err(EvalControl::Return(val))
            }
            Stmt::If { test, consequent, alternate } => {
                if self.eval_expr(test, env)?.is_truthy() {
                    self.eval_block(consequent, env)
                } else if let Some(alt) = alternate {
                    self.eval_block(alt, env)
                } else {
                    Ok(Value::None)
                }
            }
            Stmt::For { item, iterable, body } => {
                let iter_val = self.eval_expr(iterable, env)?;
                let elements = match iter_val {
                    Value::List(l) => {
                        let len = l.borrow().len();
                        self.charge_bytes(len * std::mem::size_of::<Value>())?;
                        l.borrow().clone()
                    }
                    _ => return Err(ClearCodeError::Runtime("for ... in expects a list".into()).into()),
                };
                let mut last = Value::None;
                for el in elements {
                    self.tick()?;
                    let loop_env = self.new_env(Some(Rc::clone(env)));
                    loop_env.borrow_mut().define(item.clone(), el);
                    last = self.eval_block(body, &loop_env)?;
                }
                Ok(last)
            }
            Stmt::Expr(e) => self.eval_expr(e, env),
        }
    }

    fn eval_member(&mut self, obj: Value, prop: &str, optional: bool) -> Result<Value, ClearCodeError> {
        if is_blocked_prop(prop) {
            return Err(ClearCodeError::Runtime(format!(
                "Access to '{prop}' is blocked in ClearCode sandbox"
            )));
        }
        if matches!(obj, Value::None) {
            return if optional {
                Ok(Value::None)
            } else {
                Err(ClearCodeError::Runtime(format!("Cannot read '.{prop}' of none")))
            };
        }
        match &obj {
            Value::Str(s) => match prop {
                "length" => Ok(Value::Number(s.encode_utf16().count() as f64)),
                "trim" | "lower" | "upper" | "includes" | "startsWith" | "endsWith"
                | "split" | "replace" | "slice" => Ok(Value::BoundMethod {
                    receiver: Box::new(obj),
                    method: prop.to_string(),
                }),
                _ => Err(ClearCodeError::Runtime(format!(
                    "Unknown property '{prop}' on String"
                ))),
            },
            Value::List(l) => match prop {
                "length" => Ok(Value::Number(l.borrow().len() as f64)),
                "filter" | "map" | "find" | "any" | "all" | "push" | "unshift" | "join"
                | "slice" | "includes" => Ok(Value::BoundMethod {
                    receiver: Box::new(obj),
                    method: prop.to_string(),
                }),
                _ => Err(ClearCodeError::Runtime(format!(
                    "Unknown property '{prop}' on List"
                ))),
            },
            Value::Object(map) => Ok(map.borrow().get(prop).cloned().unwrap_or(Value::None)),
            _ => Err(ClearCodeError::Runtime(format!(
                "Cannot read property '{prop}' on this value"
            ))),
        }
    }

    fn eval_index(&self, obj: Value, idx: Value) -> Result<Value, ClearCodeError> {
        match (obj, idx) {
            (Value::List(l), Value::Number(n)) => {
                if !n.is_finite() || n < 0.0 || n.fract() != 0.0 {
                    return Ok(Value::None);
                }
                Ok(l.borrow().get(n as usize).cloned().unwrap_or(Value::None))
            }
            (Value::Object(map), Value::Str(k)) => {
                if is_blocked_prop(&k) {
                    return Err(ClearCodeError::Runtime(format!(
                        "Access to '{k}' is blocked in ClearCode sandbox"
                    )));
                }
                Ok(map.borrow().get(&k).cloned().unwrap_or(Value::None))
            }
            (Value::None, _) => Ok(Value::None),
            _ => Ok(Value::None),
        }
    }

    fn eval_expr(&mut self, expr: &Expr, env: &Rc<RefCell<Env>>) -> Result<Value, EvalControl> {
        self.tick()?;
        match expr {
            Expr::Literal(lit) => Ok(match lit {
                Literal::Number(n) => Value::Number(*n),
                Literal::Str(s) => {
                    self.charge_bytes(s.len())?;
                    Value::Str(s.clone())
                }
                Literal::Bool(b) => Value::Bool(*b),
                Literal::None => Value::None,
            }),
            Expr::Ident(name) => Ok(env.borrow().get(name)?),
            Expr::Template(parts) => {
                let mut out = String::new();
                for p in parts {
                    let v = self.eval_expr(p, env)?;
                    let s = self.display(&v)?;
                    self.charge_bytes(s.len())?;
                    out.push_str(&s);
                }
                Ok(Value::Str(out))
            }
            Expr::List(items) => {
                self.charge_bytes(items.len() * std::mem::size_of::<Value>())?;
                let mut vals = Vec::with_capacity(items.len());
                for it in items {
                    vals.push(self.eval_expr(it, env)?);
                }
                Ok(Value::List(Rc::new(RefCell::new(vals))))
            }
            Expr::Object(entries) => {
                self.charge_bytes(entries.len() * 64)?;
                let mut map = BTreeMap::new();
                for (k, v) in entries {
                    if is_blocked_prop(k) {
                        return Err(ClearCodeError::Runtime(format!(
                            "Property '{k}' is blocked in ClearCode sandbox"
                        ))
                        .into());
                    }
                    map.insert(k.clone(), self.eval_expr(v, env)?);
                }
                Ok(Value::Object(Rc::new(RefCell::new(map))))
            }
            Expr::Lambda { params, body } => Ok(Value::Function {
                params: params.clone(),
                body: body.clone(),
                closure: Rc::clone(env),
                is_lambda: true,
            }),
            Expr::Unary { op, arg } => {
                let v = self.eval_expr(arg, env)?;
                match op.as_str() {
                    "!" => Ok(Value::Bool(!v.is_truthy())),
                    "-" => match v {
                        Value::Number(n) => Ok(Value::Number(-n)),
                        _ => Err(ClearCodeError::Runtime("Unary '-' requires a number".into()).into()),
                    },
                    _ => Err(ClearCodeError::Runtime(format!("Unknown unary op '{op}'")).into()),
                }
            }
            Expr::Binary { op, left, right } => {
                if op == "&&" {
                    let l = self.eval_expr(left, env)?;
                    return if l.is_truthy() { self.eval_expr(right, env) } else { Ok(l) };
                }
                if op == "||" {
                    let l = self.eval_expr(left, env)?;
                    return if l.is_truthy() { Ok(l) } else { self.eval_expr(right, env) };
                }
                if op == "??" {
                    let l = self.eval_expr(left, env)?;
                    return if matches!(l, Value::None) { self.eval_expr(right, env) } else { Ok(l) };
                }
                let l = self.eval_expr(left, env)?;
                let r = self.eval_expr(right, env)?;
                match op.as_str() {
                    "==" => Ok(Value::Bool(l == r)),
                    "!=" => Ok(Value::Bool(l != r)),
                    "+" => match (l, r) {
                        (Value::Number(a), Value::Number(b)) => Ok(Value::Number(a + b)),
                        (Value::Str(a), b) => {
                            let bs = self.display(&b)?;
                            self.charge_bytes(a.len().saturating_add(bs.len()))?;
                            Ok(Value::Str(format!("{a}{bs}")))
                        }
                        (a, Value::Str(b)) => {
                            let a_str = self.display(&a)?;
                            self.charge_bytes(a_str.len().saturating_add(b.len()))?;
                            Ok(Value::Str(format!("{a_str}{b}")))
                        }
                        _ => Err(ClearCodeError::Runtime("Operator '+' requires numbers or strings".into()).into()),
                    },
                    "-" | "*" | "/" | "%" => match (l, r) {
                        (Value::Number(a), Value::Number(b)) => match op.as_str() {
                            "-" => Ok(Value::Number(a - b)),
                            "*" => Ok(Value::Number(a * b)),
                            "/" => Ok(Value::Number(a / b)),
                            "%" => Ok(Value::Number(a % b)),
                            _ => unreachable!(),
                        },
                        _ => Err(ClearCodeError::Runtime(format!("Operator '{op}' requires numbers")).into()),
                    },
                    "<" | "<=" | ">" | ">=" => match (l, r) {
                        (Value::Number(a), Value::Number(b)) => Ok(Value::Bool(match op.as_str() {
                            "<" => a < b,
                            "<=" => a <= b,
                            ">" => a > b,
                            ">=" => a >= b,
                            _ => unreachable!(),
                        })),
                        (Value::Str(a), Value::Str(b)) => Ok(Value::Bool(match op.as_str() {
                            "<" => a < b,
                            "<=" => a <= b,
                            ">" => a > b,
                            ">=" => a >= b,
                            _ => unreachable!(),
                        })),
                        _ => Err(ClearCodeError::Runtime(format!(
                            "Operator '{op}' requires two numbers or two strings"
                        ))
                        .into()),
                    },
                    _ => Err(ClearCodeError::Runtime(format!("Unknown binary op '{op}'")).into()),
                }
            }
            Expr::Ternary { cond, consequent, alternate } => {
                if self.eval_expr(cond, env)?.is_truthy() {
                    self.eval_expr(consequent, env)
                } else {
                    self.eval_expr(alternate, env)
                }
            }
            Expr::Assign { op, left, right } => self.eval_assign(op, left, right, env),
            Expr::Member { object, prop, optional } => {
                let obj = self.eval_expr(object, env)?;
                Ok(self.eval_member(obj, prop, *optional)?)
            }
            Expr::Index { object, index } => {
                let obj = self.eval_expr(object, env)?;
                let idx = self.eval_expr(index, env)?;
                Ok(self.eval_index(obj, idx)?)
            }
            Expr::Call { callee, args } => {
                let fn_val = self.eval_expr(callee, env)?;
                let mut eval_args = Vec::with_capacity(args.len());
                for a in args {
                    eval_args.push(self.eval_expr(a, env)?);
                }
                Ok(self.invoke(&fn_val, eval_args)?)
            }
            Expr::OptionalChain { base, ops } => self.eval_optional_chain(base, ops, env),
            Expr::Match { subject, arms } => {
                let subj = self.eval_expr(subject, env)?;
                for arm in arms {
                    let matched = match &arm.pattern {
                        MatchPattern::Wildcard => true,
                        MatchPattern::Expr(pe) => self.eval_expr(pe, env)? == subj,
                    };
                    if matched {
                        return match &arm.body {
                            MatchBody::Expr(e) => self.eval_expr(e, env),
                            MatchBody::Block(stmts) => self.eval_block(stmts, env),
                        };
                    }
                }
                Ok(Value::None)
            }
        }
    }

    #[inline(never)]
    fn eval_assign(
        &mut self,
        op: &str,
        left: &Expr,
        right: &Expr,
        env: &Rc<RefCell<Env>>,
    ) -> Result<Value, EvalControl> {
        let rhs = self.eval_expr(right, env)?;
        let apply = |vm: &mut Vm, cur: Value| -> Result<Value, ClearCodeError> {
            if op == "=" {
                return Ok(rhs.clone());
            }
            match (cur, &rhs) {
                (Value::Number(a), Value::Number(b)) => match op {
                    "+=" => Ok(Value::Number(a + b)),
                    "-=" => Ok(Value::Number(a - b)),
                    "*=" => Ok(Value::Number(a * b)),
                    "/=" => Ok(Value::Number(a / b)),
                    _ => unreachable!(),
                },
                (Value::Str(a), b) if op == "+=" => {
                    let bs = vm.display(b)?;
                    vm.charge_bytes(a.len().saturating_add(bs.len()))?;
                    Ok(Value::Str(format!("{a}{bs}")))
                }
                _ => Err(ClearCodeError::Runtime(format!("Invalid types for '{op}'"))),
            }
        };
        match left {
            Expr::Ident(name) => {
                let cur = if op == "=" { Value::None } else { env.borrow().get(name)? };
                let next_val = apply(self, cur)?;
                Ok(env.borrow_mut().set(name, next_val)?)
            }
            Expr::Member { object, prop, .. } => {
                if is_blocked_prop(prop) {
                    return Err(ClearCodeError::Runtime(format!(
                        "Property '{prop}' is blocked in ClearCode sandbox"
                    ))
                    .into());
                }
                let obj = self.eval_expr(object, env)?;
                if let Value::Object(map) = obj {
                    let cur = if op == "=" {
                        Value::None
                    } else {
                        map.borrow().get(prop).cloned().unwrap_or(Value::None)
                    };
                    let next_val = apply(self, cur)?;
                    map.borrow_mut().insert(prop.clone(), next_val.clone());
                    Ok(next_val)
                } else {
                    Err(ClearCodeError::Runtime("Cannot assign property on non-object".into()).into())
                }
            }
            Expr::Index { object, index } => {
                let obj = self.eval_expr(object, env)?;
                let idx = self.eval_expr(index, env)?;
                match (obj, idx) {
                    (Value::List(l), Value::Number(n)) => {
                        if !n.is_finite() || n < 0.0 || n.fract() != 0.0 {
                            return Err(ClearCodeError::Runtime(format!("Invalid list index '{n}'")).into());
                        }
                        let i = n as usize;
                        let len = l.borrow().len();
                        if i >= len {
                            return Err(ClearCodeError::Runtime(format!(
                                "List index {i} out of bounds (length {len})"
                            ))
                            .into());
                        }
                        let cur = if op == "=" { Value::None } else { l.borrow()[i].clone() };
                        let next_val = apply(self, cur)?;
                        l.borrow_mut()[i] = next_val.clone();
                        Ok(next_val)
                    }
                    (Value::Object(map), Value::Str(k)) => {
                        if is_blocked_prop(&k) {
                            return Err(ClearCodeError::Runtime(format!(
                                "Property '{k}' is blocked in ClearCode sandbox"
                            ))
                            .into());
                        }
                        let cur = if op == "=" {
                            Value::None
                        } else {
                            map.borrow().get(&k).cloned().unwrap_or(Value::None)
                        };
                        let next_val = apply(self, cur)?;
                        map.borrow_mut().insert(k, next_val.clone());
                        Ok(next_val)
                    }
                    _ => Err(ClearCodeError::Runtime("Invalid index assignment target".into()).into()),
                }
            }
            _ => Err(ClearCodeError::Runtime("Invalid assignment target".into()).into()),
        }
    }

    #[inline(never)]
    fn eval_optional_chain(
        &mut self,
        base: &Expr,
        ops: &[ChainOp],
        env: &Rc<RefCell<Env>>,
    ) -> Result<Value, EvalControl> {
        let mut cur = self.eval_expr(base, env)?;
        for op in ops {
            match op {
                ChainOp::Member { prop, optional } => {
                    if *optional && matches!(cur, Value::None) {
                        return Ok(Value::None);
                    }
                    cur = self.eval_member(cur, prop, *optional)?;
                }
                ChainOp::Index(idx_expr) => {
                    let idx = self.eval_expr(idx_expr, env)?;
                    cur = self.eval_index(cur, idx)?;
                }
                ChainOp::Call(arg_exprs) => {
                    let mut eval_args = Vec::with_capacity(arg_exprs.len());
                    for a in arg_exprs {
                        eval_args.push(self.eval_expr(a, env)?);
                    }
                    cur = self.invoke(&cur, eval_args)?;
                }
            }
        }
        Ok(cur)
    }

    fn invoke(&mut self, callee: &Value, args: Vec<Value>) -> Result<Value, ClearCodeError> {
        match callee {
            Value::Function { params, body, closure, is_lambda } => {
                self.call_depth += 1;
                if self.call_depth > self.max_call_depth {
                    self.call_depth -= 1;
                    return Err(ClearCodeError::CallDepthExceeded(self.max_call_depth));
                }
                let call_env = self.new_env(Some(Rc::clone(closure)));
                for (idx, p) in params.iter().enumerate() {
                    let arg = args.get(idx).cloned().unwrap_or(Value::None);
                    call_env.borrow_mut().define(p.clone(), arg);
                }
                let res = match body {
                    LambdaBody::Expr(e) => match self.eval_expr(e, &call_env) {
                        Ok(v) | Err(EvalControl::Return(v)) => Ok(v),
                        Err(EvalControl::Err(e)) => Err(e),
                    },
                    LambdaBody::Block(stmts) => match self.eval_block(stmts, &call_env) {
                        Ok(v) => Ok(if *is_lambda { v } else { Value::None }),
                        Err(EvalControl::Return(v)) => Ok(v),
                        Err(EvalControl::Err(e)) => Err(e),
                    },
                };
                self.call_depth -= 1;
                res
            }
            Value::NativeFn(name) => self.invoke_native(name, args),
            Value::BoundMethod { receiver, method } => self.invoke_method(receiver, method, args),
            _ => Err(ClearCodeError::Runtime("Value is not callable".into())),
        }
    }

    fn invoke_native(&mut self, name: &str, args: Vec<Value>) -> Result<Value, ClearCodeError> {
        match name {
            "print" => {
                if !self.allow_print {
                    return Err(ClearCodeError::Runtime(
                        "Capability 'print' is not granted in this sandbox".into(),
                    ));
                }
                let mut parts = Vec::with_capacity(args.len());
                for v in &args {
                    parts.push(self.display(v)?);
                }
                let line = parts.join(" ");
                self.charge_bytes(line.len())?;
                if self.print_to_stdout {
                    println!("{line}");
                }
                self.output.push(line);
                Ok(Value::None)
            }
            "str" => {
                let s = self.display_arg(&args, 0)?;
                self.charge_bytes(s.len())?;
                Ok(Value::Str(s))
            }
            "bool" => Ok(Value::Bool(args.first().map(|v| v.is_truthy()).unwrap_or(false))),
            "num" => match args.first() {
                Some(Value::Number(n)) => Ok(Value::Number(*n)),
                Some(Value::Bool(b)) => Ok(Value::Number(if *b { 1.0 } else { 0.0 })),
                Some(Value::None) | None => Ok(Value::Number(0.0)),
                Some(Value::Str(s)) => {
                    let trimmed = s.trim();
                    if trimmed.is_empty() {
                        Ok(Value::Number(0.0))
                    } else {
                        Ok(Value::Number(trimmed.parse().unwrap_or(f64::NAN)))
                    }
                }
                _ => Ok(Value::Number(f64::NAN)),
            },
            "keys" => match args.first() {
                Some(Value::Object(m)) => {
                    let ks: Vec<Value> = m.borrow().keys().cloned().map(Value::Str).collect();
                    self.charge_bytes(ks.len() * std::mem::size_of::<Value>())?;
                    Ok(Value::List(Rc::new(RefCell::new(ks))))
                }
                _ => Ok(Value::List(Rc::new(RefCell::new(vec![])))),
            },
            "values" => match args.first() {
                Some(Value::Object(m)) => {
                    let vs: Vec<Value> = m.borrow().values().cloned().collect();
                    self.charge_bytes(vs.len() * std::mem::size_of::<Value>())?;
                    Ok(Value::List(Rc::new(RefCell::new(vs))))
                }
                _ => Ok(Value::List(Rc::new(RefCell::new(vec![])))),
            },
            "abs" | "floor" | "ceil" | "round" => {
                let n = match args.first() {
                    Some(Value::Number(x)) => *x,
                    _ => f64::NAN,
                };
                Ok(Value::Number(match name {
                    "abs" => n.abs(),
                    "floor" => n.floor(),
                    "ceil" => n.ceil(),
                    "round" => js_round(n),
                    _ => n,
                }))
            }
            "min" | "max" => {
                let nums: Vec<f64> = args
                    .iter()
                    .filter_map(|v| if let Value::Number(n) = v { Some(*n) } else { None })
                    .collect();
                let res = if name == "min" {
                    nums.into_iter().reduce(f64::min).unwrap_or(f64::INFINITY)
                } else {
                    nums.into_iter().reduce(f64::max).unwrap_or(f64::NEG_INFINITY)
                };
                Ok(Value::Number(res))
            }
            _ => Err(ClearCodeError::Runtime(format!("Unknown builtin '{name}'"))),
        }
    }

    fn invoke_method(
        &mut self,
        receiver: &Value,
        method: &str,
        args: Vec<Value>,
    ) -> Result<Value, ClearCodeError> {
        match receiver {
            Value::Str(s) => match method {
                "trim" => {
                    let out = s.trim().to_string();
                    self.charge_bytes(out.len())?;
                    Ok(Value::Str(out))
                }
                "lower" => {
                    let out = s.to_lowercase();
                    self.charge_bytes(out.len())?;
                    Ok(Value::Str(out))
                }
                "upper" => {
                    let out = s.to_uppercase();
                    self.charge_bytes(out.len())?;
                    Ok(Value::Str(out))
                }
                "includes" => {
                    let needle = self.display_arg(&args, 0)?;
                    Ok(Value::Bool(s.contains(&needle)))
                }
                "startsWith" => {
                    let needle = self.display_arg(&args, 0)?;
                    Ok(Value::Bool(s.starts_with(&needle)))
                }
                "endsWith" => {
                    let needle = self.display_arg(&args, 0)?;
                    Ok(Value::Bool(s.ends_with(&needle)))
                }
                "split" => {
                    let sep = self.display_arg(&args, 0)?;
                    let parts: Vec<Value> = if sep.is_empty() {
                        // JS parity: "ab".split("") -> ["a", "b"]
                        s.chars().map(|c| Value::Str(c.to_string())).collect()
                    } else {
                        s.split(&sep).map(|p| Value::Str(p.to_string())).collect()
                    };
                    self.charge_bytes(parts.len() * std::mem::size_of::<Value>() + s.len())?;
                    Ok(Value::List(Rc::new(RefCell::new(parts))))
                }
                "replace" => {
                    let a = self.display_arg(&args, 0)?;
                    let b = self.display_arg(&args, 1)?;
                    let est = if a.is_empty() {
                        s.len().saturating_add(b.len().saturating_mul(s.chars().count() + 1))
                    } else {
                        let count = s.matches(&a).count();
                        s.len().saturating_sub(count * a.len()).saturating_add(count * b.len())
                    };
                    self.charge_bytes(est)?;
                    Ok(Value::Str(s.replace(&a, &b)))
                }
                "slice" => {
                    let units: Vec<u16> = s.encode_utf16().collect();
                    let (start, end) = normalize_slice_bounds(units.len(), args.first(), args.get(1));
                    let sliced = String::from_utf16_lossy(&units[start..end]);
                    self.charge_bytes(sliced.len())?;
                    Ok(Value::Str(sliced))
                }
                _ => Err(ClearCodeError::Runtime(format!("Unknown String method '{method}'"))),
            },
            Value::List(list_rc) => match method {
                "filter" => {
                    let cb = args.first().cloned().unwrap_or(Value::None);
                    let snapshot = list_rc.borrow().clone();
                    self.charge_bytes(snapshot.len() * std::mem::size_of::<Value>())?;
                    let mut out = Vec::new();
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        if self.invoke(&cb, vec![item.clone(), Value::Number(idx as f64)])?.is_truthy() {
                            out.push(item);
                        }
                    }
                    Ok(Value::List(Rc::new(RefCell::new(out))))
                }
                "map" => {
                    let cb = args.first().cloned().unwrap_or(Value::None);
                    let snapshot = list_rc.borrow().clone();
                    self.charge_bytes(snapshot.len() * std::mem::size_of::<Value>())?;
                    let mut out = Vec::with_capacity(snapshot.len());
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        out.push(self.invoke(&cb, vec![item, Value::Number(idx as f64)])?);
                    }
                    Ok(Value::List(Rc::new(RefCell::new(out))))
                }
                "find" => {
                    let cb = args.first().cloned().unwrap_or(Value::None);
                    let snapshot = list_rc.borrow().clone();
                    self.charge_bytes(snapshot.len() * std::mem::size_of::<Value>())?;
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        if self.invoke(&cb, vec![item.clone(), Value::Number(idx as f64)])?.is_truthy() {
                            return Ok(item);
                        }
                    }
                    Ok(Value::None)
                }
                "any" => {
                    let cb = args.first().cloned().unwrap_or(Value::None);
                    let snapshot = list_rc.borrow().clone();
                    self.charge_bytes(snapshot.len() * std::mem::size_of::<Value>())?;
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        if self.invoke(&cb, vec![item, Value::Number(idx as f64)])?.is_truthy() {
                            return Ok(Value::Bool(true));
                        }
                    }
                    Ok(Value::Bool(false))
                }
                "all" => {
                    let cb = args.first().cloned().unwrap_or(Value::None);
                    let snapshot = list_rc.borrow().clone();
                    self.charge_bytes(snapshot.len() * std::mem::size_of::<Value>())?;
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        if !self.invoke(&cb, vec![item, Value::Number(idx as f64)])?.is_truthy() {
                            return Ok(Value::Bool(false));
                        }
                    }
                    Ok(Value::Bool(true))
                }
                "push" => {
                    self.charge_bytes(std::mem::size_of::<Value>())?;
                    let v = args.first().cloned().unwrap_or(Value::None);
                    list_rc.borrow_mut().push(v);
                    Ok(Value::Number(list_rc.borrow().len() as f64))
                }
                "unshift" => {
                    let len = list_rc.borrow().len();
                    self.charge_bytes((len + 1) * std::mem::size_of::<Value>())?;
                    let v = args.first().cloned().unwrap_or(Value::None);
                    list_rc.borrow_mut().insert(0, v);
                    Ok(Value::Number(list_rc.borrow().len() as f64))
                }
                "join" => {
                    let sep = match args.first() {
                        Some(v) => self.display(v)?,
                        None => ",".into(),
                    };
                    let mut out = String::new();
                    let borrowed = list_rc.borrow();
                    for (i, v) in borrowed.iter().enumerate() {
                        if i > 0 {
                            self.charge_bytes(sep.len())?;
                            out.push_str(&sep);
                        }
                        let part = self.display(v)?;
                        self.charge_bytes(part.len())?;
                        out.push_str(&part);
                    }
                    Ok(Value::Str(out))
                }
                "slice" => {
                    let borrowed = list_rc.borrow();
                    let (start, end) = normalize_slice_bounds(borrowed.len(), args.first(), args.get(1));
                    let slice_vec = borrowed[start..end].to_vec();
                    self.charge_bytes(slice_vec.len() * std::mem::size_of::<Value>())?;
                    Ok(Value::List(Rc::new(RefCell::new(slice_vec))))
                }
                "includes" => {
                    let target = args.first().cloned().unwrap_or(Value::None);
                    Ok(Value::Bool(list_rc.borrow().iter().any(|x| x == &target)))
                }
                _ => Err(ClearCodeError::Runtime(format!("Unknown List method '{method}'"))),
            },
            _ => Err(ClearCodeError::Runtime(format!("Method '{method}' not supported on value"))),
        }
    }
}

pub fn evaluate(source: &str, opts: EvalOptions) -> Result<EvalResult, ClearCodeError> {
    let stmts = parse(source).map_err(ClearCodeError::Syntax)?;

    let mut vm = Vm {
        steps: 0,
        max_steps: opts.max_steps,
        call_depth: 0,
        max_call_depth: opts.max_call_depth,
        allocated_bytes: 0,
        max_bytes: opts.max_bytes,
        output: Vec::new(),
        allow_print: opts.allow_print,
        print_to_stdout: opts.print_to_stdout,
        tracked_envs: Vec::new(),
    };

    let root = vm.new_env(None);
    for builtin in [
        "print", "str", "num", "bool", "keys", "values", "min", "max", "round", "floor", "ceil", "abs",
    ] {
        root.borrow_mut()
            .define(builtin.into(), Value::NativeFn(builtin.into()));
    }

    let mut last = Value::None;
    for stmt in &stmts {
        match vm.eval_stmt(stmt, &root) {
            Ok(v) => last = v,
            Err(EvalControl::Return(v)) => {
                last = v;
                break;
            }
            Err(EvalControl::Err(e)) => {
                // Break Env Rc cycles on error exit
                for env in &vm.tracked_envs {
                    env.borrow_mut().vars.clear();
                    env.borrow_mut().parent = None;
                }
                return Err(e);
            }
        }
    }

    // Break closure Env Rc cycles when result is not a Function
    if !matches!(last, Value::Function { .. }) {
        for env in &vm.tracked_envs {
            env.borrow_mut().vars.clear();
            env.borrow_mut().parent = None;
        }
    }

    Ok(EvalResult {
        value: last,
        output: vm.output,
        steps: vm.steps,
        allocated_bytes: vm.allocated_bytes,
    })
}
