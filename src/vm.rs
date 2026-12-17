//! ClearCode Sandboxed VM (v0.2, Rust)
//!
//! Enforces SPEC.md guarantees:
//!   - Bounded step budget (`max_steps`, default 100_000)
//!   - Strict value equality (`==` / `!=`)
//!   - Prototype-safe property access (`__proto__`, `constructor`, `prototype` blocked)
//!   - Zero ambient host access (portable stdlib + explicit capabilities only)

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use crate::ast::*;
use crate::parser::parse;

#[derive(Debug, Clone, PartialEq)]
pub enum ClearCodeError {
    Syntax(String),
    Runtime(String),
    StepLimitExceeded(usize),
}

impl fmt::Display for ClearCodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(s) => write!(f, "SyntaxError: {s}"),
            Self::Runtime(s) => write!(f, "RuntimeError: {s}"),
            Self::StepLimitExceeded(limit) => {
                write!(f, "ClearCodeLimitError: execution exceeded step limit ({limit})")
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
        match (self, other) {
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::None, Value::None) => true,
            (Value::List(a), Value::List(b)) => *a.borrow() == *b.borrow(),
            (Value::Object(a), Value::Object(b)) => *a.borrow() == *b.borrow(),
            _ => false, // Strict equality — never loose coercion!
        }
    }
}

impl Value {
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
        match self {
            Value::None => "none".into(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    n.to_string()
                }
            }
            Value::Str(s) => s.clone(),
            Value::List(items) => {
                let parts: Vec<String> = items.borrow().iter().map(|v| v.format_display()).collect();
                format!("[{}]", parts.join(", "))
            }
            Value::Object(map) => {
                let parts: Vec<String> = map
                    .borrow()
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", v.format_display()))
                    .collect();
                format!("{{ {} }}", parts.join(", "))
            }
            Value::Function { .. } | Value::NativeFn(_) | Value::BoundMethod { .. } => "<fn>".into(),
        }
    }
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
    pub print_to_stdout: bool,
}

impl Default for EvalOptions {
    fn default() -> Self {
        Self {
            max_steps: 100_000,
            print_to_stdout: false,
        }
    }
}

pub struct EvalResult {
    pub value: Value,
    pub output: Vec<String>,
    pub steps: usize,
}

enum Flow {
    Val(Value),
    Return(Value),
}

struct Vm {
    steps: usize,
    max_steps: usize,
    output: Vec<String>,
    print_to_stdout: bool,
}

fn is_blocked_prop(prop: &str) -> bool {
    matches!(prop, "__proto__" | "constructor" | "prototype")
}

impl Vm {
    fn tick(&mut self) -> Result<(), ClearCodeError> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(ClearCodeError::StepLimitExceeded(self.max_steps));
        }
        Ok(())
    }

    fn eval_block(&mut self, stmts: &[Stmt], parent: &Rc<RefCell<Env>>) -> Result<Flow, ClearCodeError> {
        let scope = Env::new(Some(Rc::clone(parent)));
        let mut last = Value::None;
        for stmt in stmts {
            match self.eval_stmt(stmt, &scope)? {
                Flow::Return(v) => return Ok(Flow::Return(v)),
                Flow::Val(v) => last = v,
            }
        }
        Ok(Flow::Val(last))
    }

    fn eval_stmt(&mut self, stmt: &Stmt, env: &Rc<RefCell<Env>>) -> Result<Flow, ClearCodeError> {
        self.tick()?;
        match stmt {
            Stmt::LetDecl { name, init } => {
                let val = self.eval_expr(init, env)?;
                env.borrow_mut().define(name.clone(), val.clone());
                Ok(Flow::Val(val))
            }
            Stmt::FnDecl { name, params, body } => {
                let func = Value::Function {
                    params: params.clone(),
                    body: LambdaBody::Block(body.clone()),
                    closure: Rc::clone(env),
                };
                env.borrow_mut().define(name.clone(), func.clone());
                Ok(Flow::Val(func))
            }
            Stmt::Return(expr) => {
                let val = match expr {
                    Some(e) => self.eval_expr(e, env)?,
                    None => Value::None,
                };
                Ok(Flow::Return(val))
            }
            Stmt::If { test, consequent, alternate } => {
                if self.eval_expr(test, env)?.is_truthy() {
                    self.eval_block(consequent, env)
                } else if let Some(alt) = alternate {
                    self.eval_block(alt, env)
                } else {
                    Ok(Flow::Val(Value::None))
                }
            }
            Stmt::For { item, iterable, body } => {
                let iter_val = self.eval_expr(iterable, env)?;
                let elements = match iter_val {
                    Value::List(l) => l.borrow().clone(),
                    _ => return Err(ClearCodeError::Runtime("for ... in expects a list".into())),
                };
                let mut last = Value::None;
                for el in elements {
                    self.tick()?;
                    let loop_env = Env::new(Some(Rc::clone(env)));
                    loop_env.borrow_mut().define(item.clone(), el);
                    match self.eval_block(body, &loop_env)? {
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        Flow::Val(v) => last = v,
                    }
                }
                Ok(Flow::Val(last))
            }
            Stmt::Expr(e) => Ok(Flow::Val(self.eval_expr(e, env)?)),
        }
    }

    fn eval_expr(&mut self, expr: &Expr, env: &Rc<RefCell<Env>>) -> Result<Value, ClearCodeError> {
        self.tick()?;
        match expr {
            Expr::Literal(lit) => Ok(match lit {
                Literal::Number(n) => Value::Number(*n),
                Literal::Str(s) => Value::Str(s.clone()),
                Literal::Bool(b) => Value::Bool(*b),
                Literal::None => Value::None,
            }),
            Expr::Ident(name) => env.borrow().get(name),
            Expr::Template(parts) => {
                let mut out = String::new();
                for p in parts {
                    out.push_str(&self.eval_expr(p, env)?.format_display());
                }
                Ok(Value::Str(out))
            }
            Expr::List(items) => {
                let mut vals = Vec::with_capacity(items.len());
                for it in items {
                    vals.push(self.eval_expr(it, env)?);
                }
                Ok(Value::List(Rc::new(RefCell::new(vals))))
            }
            Expr::Object(entries) => {
                let mut map = BTreeMap::new();
                for (k, v) in entries {
                    if is_blocked_prop(k) {
                        return Err(ClearCodeError::Runtime(format!(
                            "Property '{k}' is blocked in ClearCode sandbox"
                        )));
                    }
                    map.insert(k.clone(), self.eval_expr(v, env)?);
                }
                Ok(Value::Object(Rc::new(RefCell::new(map))))
            }
            Expr::Lambda { params, body } => Ok(Value::Function {
                params: params.clone(),
                body: body.clone(),
                closure: Rc::clone(env),
            }),
            Expr::Unary { op, arg } => {
                let v = self.eval_expr(arg, env)?;
                match op.as_str() {
                    "!" => Ok(Value::Bool(!v.is_truthy())),
                    "-" => match v {
                        Value::Number(n) => Ok(Value::Number(-n)),
                        _ => Err(ClearCodeError::Runtime("Unary '-' requires a number".into())),
                    },
                    _ => Err(ClearCodeError::Runtime(format!("Unknown unary op '{op}'"))),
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
                        (Value::Str(a), b) => Ok(Value::Str(format!("{a}{}", b.format_display()))),
                        (a, Value::Str(b)) => Ok(Value::Str(format!("{}{b}", a.format_display()))),
                        _ => Err(ClearCodeError::Runtime("Operator '+' requires numbers or strings".into())),
                    },
                    "-" | "*" | "/" | "%" | "<" | "<=" | ">" | ">=" => match (l, r) {
                        (Value::Number(a), Value::Number(b)) => match op.as_str() {
                            "-" => Ok(Value::Number(a - b)),
                            "*" => Ok(Value::Number(a * b)),
                            "/" => Ok(Value::Number(a / b)),
                            "%" => Ok(Value::Number(a % b)),
                            "<" => Ok(Value::Bool(a < b)),
                            "<=" => Ok(Value::Bool(a <= b)),
                            ">" => Ok(Value::Bool(a > b)),
                            ">=" => Ok(Value::Bool(a >= b)),
                            _ => unreachable!(),
                        },
                        _ => Err(ClearCodeError::Runtime(format!("Operator '{op}' requires numbers"))),
                    },
                    _ => Err(ClearCodeError::Runtime(format!("Unknown binary op '{op}'"))),
                }
            }
            Expr::Ternary { cond, consequent, alternate } => {
                if self.eval_expr(cond, env)?.is_truthy() {
                    self.eval_expr(consequent, env)
                } else {
                    self.eval_expr(alternate, env)
                }
            }
            Expr::Assign { op, left, right } => {
                let rhs = self.eval_expr(right, env)?;
                let apply = |cur: Value| -> Result<Value, ClearCodeError> {
                    if op == "=" {
                        return Ok(rhs.clone());
                    }
                    match (cur, &rhs) {
                        (Value::Number(a), Value::Number(b)) => match op.as_str() {
                            "+=" => Ok(Value::Number(a + b)),
                            "-=" => Ok(Value::Number(a - b)),
                            "*=" => Ok(Value::Number(a * b)),
                            "/=" => Ok(Value::Number(a / b)),
                            _ => unreachable!(),
                        },
                        (Value::Str(a), b) if op == "+=" => {
                            Ok(Value::Str(format!("{a}{}", b.format_display())))
                        }
                        _ => Err(ClearCodeError::Runtime(format!("Invalid types for '{op}'"))),
                    }
                };
                match left.as_ref() {
                    Expr::Ident(name) => {
                        let cur = if op == "=" { Value::None } else { env.borrow().get(name)? };
                        let next_val = apply(cur)?;
                        env.borrow_mut().set(name, next_val)
                    }
                    Expr::Member { object, prop, .. } => {
                        if is_blocked_prop(prop) {
                            return Err(ClearCodeError::Runtime(format!(
                                "Property '{prop}' is blocked in ClearCode sandbox"
                            )));
                        }
                        let obj = self.eval_expr(object, env)?;
                        if let Value::Object(map) = obj {
                            let cur = if op == "=" {
                                Value::None
                            } else {
                                map.borrow().get(prop).cloned().unwrap_or(Value::None)
                            };
                            let next_val = apply(cur)?;
                            map.borrow_mut().insert(prop.clone(), next_val.clone());
                            Ok(next_val)
                        } else {
                            Err(ClearCodeError::Runtime("Cannot assign property on non-object".into()))
                        }
                    }
                    _ => Err(ClearCodeError::Runtime("Invalid assignment target".into())),
                }
            }
            Expr::Member { object, prop, optional } => {
                let obj = self.eval_expr(object, env)?;
                if is_blocked_prop(prop) {
                    return Err(ClearCodeError::Runtime(format!(
                        "Access to '{prop}' is blocked in ClearCode sandbox"
                    )));
                }
                if matches!(obj, Value::None) {
                    return if *optional {
                        Ok(Value::None)
                    } else {
                        Err(ClearCodeError::Runtime(format!("Cannot read '.{prop}' of none")))
                    };
                }
                match &obj {
                    Value::Str(s) => match prop.as_str() {
                        "length" => Ok(Value::Number(s.chars().count() as f64)),
                        "trim" | "lower" | "upper" | "includes" | "startsWith" | "endsWith"
                        | "split" | "replace" | "slice" => Ok(Value::BoundMethod {
                            receiver: Box::new(obj),
                            method: prop.clone(),
                        }),
                        _ => Ok(Value::None),
                    },
                    Value::List(l) => match prop.as_str() {
                        "length" => Ok(Value::Number(l.borrow().len() as f64)),
                        "filter" | "map" | "find" | "any" | "all" | "push" | "unshift" | "join"
                        | "slice" | "includes" => Ok(Value::BoundMethod {
                            receiver: Box::new(obj),
                            method: prop.clone(),
                        }),
                        _ => Ok(Value::None),
                    },
                    Value::Object(map) => Ok(map.borrow().get(prop).cloned().unwrap_or(Value::None)),
                    _ => Ok(Value::None),
                }
            }
            Expr::Index { object, index } => {
                let obj = self.eval_expr(object, env)?;
                let idx = self.eval_expr(index, env)?;
                match (obj, idx) {
                    (Value::List(l), Value::Number(n)) => {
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
            Expr::Call { callee, args } => {
                let fn_val = self.eval_expr(callee, env)?;
                let mut eval_args = Vec::with_capacity(args.len());
                for a in args {
                    eval_args.push(self.eval_expr(a, env)?);
                }
                self.invoke(&fn_val, eval_args)
            }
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
                            MatchBody::Block(stmts) => match self.eval_block(stmts, env)? {
                                Flow::Val(v) | Flow::Return(v) => Ok(v),
                            },
                        };
                    }
                }
                Ok(Value::None)
            }
        }
    }

    fn invoke(&mut self, callee: &Value, args: Vec<Value>) -> Result<Value, ClearCodeError> {
        match callee {
            Value::Function { params, body, closure } => {
                let call_env = Env::new(Some(Rc::clone(closure)));
                for (idx, p) in params.iter().enumerate() {
                    let arg = args.get(idx).cloned().unwrap_or(Value::None);
                    call_env.borrow_mut().define(p.clone(), arg);
                }
                match body {
                    LambdaBody::Expr(e) => self.eval_expr(e, &call_env),
                    LambdaBody::Block(stmts) => match self.eval_block(stmts, &call_env)? {
                        Flow::Return(v) => Ok(v),
                        Flow::Val(_) => Ok(Value::None),
                    },
                }
            }
            Value::NativeFn(name) => self.invoke_native(name, args),
            Value::BoundMethod { receiver, method } => self.invoke_method(receiver, method, args),
            _ => Err(ClearCodeError::Runtime("Value is not callable".into())),
        }
    }

    fn invoke_native(&mut self, name: &str, args: Vec<Value>) -> Result<Value, ClearCodeError> {
        match name {
            "print" => {
                let line = args.iter().map(|v| v.format_display()).collect::<Vec<_>>().join(" ");
                if self.print_to_stdout {
                    println!("{line}");
                }
                self.output.push(line);
                Ok(Value::None)
            }
            "str" => Ok(Value::Str(args.first().map(|v| v.format_display()).unwrap_or_default())),
            "bool" => Ok(Value::Bool(args.first().map(|v| v.is_truthy()).unwrap_or(false))),
            "num" => match args.first() {
                Some(Value::Number(n)) => Ok(Value::Number(*n)),
                Some(Value::Str(s)) => Ok(Value::Number(s.parse().unwrap_or(f64::NAN))),
                _ => Ok(Value::Number(0.0)),
            },
            "keys" => match args.first() {
                Some(Value::Object(m)) => {
                    let ks = m.borrow().keys().cloned().map(Value::Str).collect();
                    Ok(Value::List(Rc::new(RefCell::new(ks))))
                }
                _ => Ok(Value::List(Rc::new(RefCell::new(vec![])))),
            },
            "values" => match args.first() {
                Some(Value::Object(m)) => {
                    let vs = m.borrow().values().cloned().collect();
                    Ok(Value::List(Rc::new(RefCell::new(vs))))
                }
                _ => Ok(Value::List(Rc::new(RefCell::new(vec![])))),
            },
            "abs" | "floor" | "ceil" | "round" => {
                let n = match args.first() { Some(Value::Number(x)) => *x, _ => 0.0 };
                Ok(Value::Number(match name {
                    "abs" => n.abs(),
                    "floor" => n.floor(),
                    "ceil" => n.ceil(),
                    "round" => n.round(),
                    _ => n,
                }))
            }
            "min" | "max" => {
                let nums: Vec<f64> = args
                    .iter()
                    .filter_map(|v| if let Value::Number(n) = v { Some(*n) } else { None })
                    .collect();
                let res = if name == "min" {
                    nums.into_iter().reduce(f64::min).unwrap_or(0.0)
                } else {
                    nums.into_iter().reduce(f64::max).unwrap_or(0.0)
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
                "trim" => Ok(Value::Str(s.trim().to_string())),
                "lower" => Ok(Value::Str(s.to_lowercase())),
                "upper" => Ok(Value::Str(s.to_uppercase())),
                "includes" => {
                    let needle = args.first().map(|v| v.format_display()).unwrap_or_default();
                    Ok(Value::Bool(s.contains(&needle)))
                }
                "startsWith" => {
                    let needle = args.first().map(|v| v.format_display()).unwrap_or_default();
                    Ok(Value::Bool(s.starts_with(&needle)))
                }
                "endsWith" => {
                    let needle = args.first().map(|v| v.format_display()).unwrap_or_default();
                    Ok(Value::Bool(s.ends_with(&needle)))
                }
                "split" => {
                    let sep = args.first().map(|v| v.format_display()).unwrap_or_default();
                    let parts = s.split(&sep).map(|p| Value::Str(p.to_string())).collect();
                    Ok(Value::List(Rc::new(RefCell::new(parts))))
                }
                "replace" => {
                    let a = args.first().map(|v| v.format_display()).unwrap_or_default();
                    let b = args.get(1).map(|v| v.format_display()).unwrap_or_default();
                    Ok(Value::Str(s.replace(&a, &b)))
                }
                _ => Ok(Value::None),
            },
            Value::List(list_rc) => match method {
                "filter" => {
                    let cb = args.first().cloned().unwrap_or(Value::None);
                    let snapshot = list_rc.borrow().clone();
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
                    let mut out = Vec::with_capacity(snapshot.len());
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        out.push(self.invoke(&cb, vec![item, Value::Number(idx as f64)])?);
                    }
                    Ok(Value::List(Rc::new(RefCell::new(out))))
                }
                "find" => {
                    let cb = args.first().cloned().unwrap_or(Value::None);
                    let snapshot = list_rc.borrow().clone();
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
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        if !self.invoke(&cb, vec![item, Value::Number(idx as f64)])?.is_truthy() {
                            return Ok(Value::Bool(false));
                        }
                    }
                    Ok(Value::Bool(true))
                }
                "push" => {
                    let v = args.first().cloned().unwrap_or(Value::None);
                    list_rc.borrow_mut().push(v);
                    Ok(Value::Number(list_rc.borrow().len() as f64))
                }
                "unshift" => {
                    let v = args.first().cloned().unwrap_or(Value::None);
                    list_rc.borrow_mut().insert(0, v);
                    Ok(Value::Number(list_rc.borrow().len() as f64))
                }
                "join" => {
                    let sep = args.first().map(|v| v.format_display()).unwrap_or_else(|| ",".into());
                    let joined = list_rc
                        .borrow()
                        .iter()
                        .map(|v| v.format_display())
                        .collect::<Vec<_>>()
                        .join(&sep);
                    Ok(Value::Str(joined))
                }
                "includes" => {
                    let target = args.first().cloned().unwrap_or(Value::None);
                    Ok(Value::Bool(list_rc.borrow().iter().any(|x| x == &target)))
                }
                _ => Ok(Value::None),
            },
            _ => Ok(Value::None),
        }
    }
}

pub fn evaluate(source: &str, opts: EvalOptions) -> Result<EvalResult, ClearCodeError> {
    let stmts = parse(source).map_err(ClearCodeError::Syntax)?;
    let root = Env::new(None);
    for builtin in ["print", "str", "num", "bool", "keys", "values", "min", "max", "round", "floor", "ceil", "abs"] {
        root.borrow_mut().define(builtin.into(), Value::NativeFn(builtin.into()));
    }

    let mut vm = Vm {
        steps: 0,
        max_steps: opts.max_steps,
        output: Vec::new(),
        print_to_stdout: opts.print_to_stdout,
    };

    let mut last = Value::None;
    for stmt in &stmts {
        match vm.eval_stmt(stmt, &root)? {
            Flow::Return(v) => {
                last = v;
                break;
            }
            Flow::Val(v) => last = v,
        }
    }

    Ok(EvalResult {
        value: last,
        output: vm.output,
        steps: vm.steps,
    })
}
