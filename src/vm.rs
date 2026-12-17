//! ClearCode Sandboxed VM (v0.3, Rust)
//!
//! Enforces SPEC.md guarantees:
//!   - Bounded step budget (`max_steps`, default 100_000) with size-weighted charging
//!   - Bounded call depth (`max_call_depth`, default 64) preventing native stack overflow
//!   - Bounded memory budget (`max_bytes`, default 16 MiB) preventing host OOM
//!   - Cycle-safe `==` equality and `format_display` (no crash on self-referencing lists/objects)
//!   - Capability-gated `print` (`allow_print`, default `false`)
//!   - Strict value equality, prototype-safe property access, and JavaScript-compatible stdlib (SPEC §8)

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::rc::Rc;

use crate::ast::*;
use crate::parser::parse;
use crate::source::SyntaxError;
use crate::stdlib::{self, Receiver};

#[derive(Debug, Clone, PartialEq)]
pub enum ClearCodeError {
    Syntax(SyntaxError),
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

/// A user-defined function or lambda, with the environment it closes over.
pub struct Function {
    pub params: Vec<String>,
    pub body: LambdaBody,
    pub closure: Rc<RefCell<Env>>,
    pub is_lambda: bool,
}

/// Bytes charged against `max_bytes` for each list element, object entry or
/// list copy slot. A fixed number, not `size_of::<Value>()`: the real size
/// differs between 64-bit native builds and 32-bit WebAssembly, and between
/// versions, and a program must hit its limits at the same point everywhere.
const VALUE_SLOT_BYTES: usize = 64;

#[derive(Clone)]
pub enum Value {
    Number(f64),
    Str(String),
    Bool(bool),
    None,
    List(Rc<ListCell>),
    Object(Rc<ObjectCell>),
    /// Shared, so reading a function variable does not copy its body.
    Function(Rc<Function>),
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

type ListRc = Rc<ListCell>;
type ObjRc = Rc<ObjectCell>;

/// Storage of a list. Derefs to `RefCell<Vec<Value>>`.
///
/// Its `Drop` frees nested lists and objects with a loop, not recursion:
/// the default drop of a list nested 10,000 levels deep (`l = [l]` in a loop)
/// overflows the native stack.
pub struct ListCell(RefCell<Vec<Value>>);

/// Storage of an object. Derefs to `RefCell<BTreeMap<String, Value>>`.
/// Its `Drop` is iterative, like `ListCell`'s.
pub struct ObjectCell(RefCell<BTreeMap<String, Value>>);

impl ListCell {
    pub fn new(items: Vec<Value>) -> Self {
        Self(RefCell::new(items))
    }
}

impl ObjectCell {
    pub fn new(map: BTreeMap<String, Value>) -> Self {
        Self(RefCell::new(map))
    }
}

impl std::ops::Deref for ListCell {
    type Target = RefCell<Vec<Value>>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::Deref for ObjectCell {
    type Target = RefCell<BTreeMap<String, Value>>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for ListCell {
    fn drop(&mut self) {
        drop_iteratively(std::mem::take(self.0.get_mut()));
    }
}

impl Drop for ObjectCell {
    fn drop(&mut self) {
        drop_iteratively(std::mem::take(self.0.get_mut()).into_values().collect());
    }
}

/// Free `values`. A child list or object that only this value refers to is
/// emptied into the work list first, so dropping it does not recurse.
fn drop_iteratively(mut work: Vec<Value>) {
    while let Some(v) = work.pop() {
        match v {
            Value::List(rc) => {
                if let Ok(cell) = Rc::try_unwrap(rc) {
                    work.append(&mut cell.0.borrow_mut());
                }
            }
            Value::Object(rc) => {
                if let Ok(cell) = Rc::try_unwrap(rc) {
                    work.extend(std::mem::take(&mut *cell.0.borrow_mut()).into_values());
                }
            }
            _ => {}
        }
    }
}

impl Value {
    pub fn new_list(items: Vec<Value>) -> Value {
        Value::List(Rc::new(ListCell::new(items)))
    }

    pub fn new_object(map: BTreeMap<String, Value>) -> Value {
        Value::Object(Rc::new(ObjectCell::new(map)))
    }
}

/// A pair of containers still to compare in `Value::eq`.
enum EqWork {
    Lists(ListRc, ListRc),
    Objects(ObjRc, ObjRc),
}

/// A container being rendered by `Value::write_display`.
enum DisplayFrame {
    List { items: ListRc, next: usize },
    Object { map: ObjRc, keys: Vec<String>, next: usize },
}

impl PartialEq for Value {
    /// Strict structural equality. Uses an explicit work stack, not recursion,
    /// so values nested thousands of levels deep cannot overflow the native
    /// stack. A pair of containers already being compared counts as equal, which
    /// makes cyclic values terminate and visits each pair at most once.
    fn eq(&self, other: &Self) -> bool {
        let mut seen: HashSet<(usize, usize)> = HashSet::new();
        let mut work: Vec<EqWork> = Vec::new();
        if !Value::eq_shallow(self, other, &mut seen, &mut work) {
            return false;
        }
        while let Some(item) = work.pop() {
            match item {
                EqWork::Lists(a, b) => {
                    let (a, b) = (a.borrow(), b.borrow());
                    if a.len() != b.len() {
                        return false;
                    }
                    for (x, y) in a.iter().zip(b.iter()) {
                        if !Value::eq_shallow(x, y, &mut seen, &mut work) {
                            return false;
                        }
                    }
                }
                EqWork::Objects(a, b) => {
                    let (a, b) = (a.borrow(), b.borrow());
                    if a.len() != b.len() {
                        return false;
                    }
                    for (k, x) in a.iter() {
                        match b.get(k) {
                            Some(y) if Value::eq_shallow(x, y, &mut seen, &mut work) => {}
                            _ => return false,
                        }
                    }
                }
            }
        }
        true
    }
}

impl Value {
    /// Compare scalars now; queue container pairs on `work`.
    fn eq_shallow(
        a: &Value,
        b: &Value,
        seen: &mut HashSet<(usize, usize)>,
        work: &mut Vec<EqWork>,
    ) -> bool {
        match (a, b) {
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::None, Value::None) => true,
            (Value::List(a), Value::List(b)) => {
                let key = (Rc::as_ptr(a) as usize, Rc::as_ptr(b) as usize);
                if key.0 != key.1 && seen.insert(key) {
                    work.push(EqWork::Lists(Rc::clone(a), Rc::clone(b)));
                }
                true
            }
            (Value::Object(a), Value::Object(b)) => {
                let key = (Rc::as_ptr(a) as usize, Rc::as_ptr(b) as usize);
                if key.0 != key.1 && seen.insert(key) {
                    work.push(EqWork::Objects(Rc::clone(a), Rc::clone(b)));
                }
                true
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
        self.write_display(&mut out, usize::MAX);
        out
    }

    /// Render into `out`, stopping as soon as `out` grows past `limit` bytes.
    /// Returns `false` if the limit was exceeded.
    ///
    /// Uses an explicit stack, not recursion, so deeply nested values cannot
    /// overflow the native stack. Every list or object visited appends at
    /// least two bytes, so the work done is bounded by `limit` even for values
    /// that share sub-lists and would expand exponentially.
    fn write_display(&self, out: &mut String, limit: usize) -> bool {
        let mut seen: HashSet<usize> = HashSet::new();
        let mut stack: Vec<DisplayFrame> = Vec::new();
        if !Value::open_display(self, out, &mut seen, &mut stack, limit) {
            return false;
        }
        while let Some(frame) = stack.last_mut() {
            if out.len() > limit {
                return false;
            }
            let child = match frame {
                DisplayFrame::List { items, next } => {
                    let child = items.borrow().get(*next).cloned();
                    match child {
                        Some(child) => {
                            if *next > 0 {
                                out.push_str(", ");
                            }
                            *next += 1;
                            child
                        }
                        None => {
                            out.push(']');
                            seen.remove(&(Rc::as_ptr(items) as usize));
                            stack.pop();
                            continue;
                        }
                    }
                }
                DisplayFrame::Object { map, keys, next } => {
                    let Some(key) = keys.get(*next) else {
                        out.push_str(" }");
                        seen.remove(&(Rc::as_ptr(map) as usize));
                        stack.pop();
                        continue;
                    };
                    if *next > 0 {
                        out.push_str(", ");
                    }
                    if out.len().saturating_add(key.len()) > limit {
                        return false;
                    }
                    out.push_str(key);
                    out.push_str(": ");
                    *next += 1;
                    map.borrow().get(key.as_str()).cloned().unwrap_or(Value::None)
                }
            };
            if !Value::open_display(&child, out, &mut seen, &mut stack, limit) {
                return false;
            }
        }
        out.len() <= limit
    }

    /// Write a scalar, or open a container: write its opening bracket and push
    /// a frame. A container already open further up the stack is a cycle.
    fn open_display(
        v: &Value,
        out: &mut String,
        seen: &mut HashSet<usize>,
        stack: &mut Vec<DisplayFrame>,
        limit: usize,
    ) -> bool {
        match v {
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
                if seen.insert(Rc::as_ptr(items) as usize) {
                    out.push('[');
                    stack.push(DisplayFrame::List { items: Rc::clone(items), next: 0 });
                } else {
                    out.push_str("[Circular]");
                }
            }
            Value::Object(map) => {
                if seen.insert(Rc::as_ptr(map) as usize) {
                    out.push_str("{ ");
                    let keys = map.borrow().keys().cloned().collect();
                    stack.push(DisplayFrame::Object { map: Rc::clone(map), keys, next: 0 });
                } else {
                    out.push_str("{Circular}");
                }
            }
            Value::Function(_) | Value::NativeFn(_) | Value::BoundMethod { .. } => out.push_str("<fn>"),
        }
        out.len() <= limit
    }
}

fn is_even_digit(d: u8) -> bool {
    matches!(d, b'0' | b'2' | b'4' | b'6' | b'8')
}

/// Rust and JS both print the fewest digits that round-trip. When two such
/// digit strings are equally close to `x` (x lies exactly halfway between
/// them, e.g. 744106116989913.25), ECMAScript picks the one whose last digit is
/// even; Rust rounds up. Return the even one in that case.
fn js_tie_to_even(x: f64, digits: String, exp: i32) -> String {
    let k = digits.len();
    // Two different decimals of 15 or fewer digits are always more than one
    // ulp apart, so they cannot both round-trip: a tie needs 16+ digits.
    if k < 16 || is_even_digit(digits.as_bytes()[k - 1]) {
        return digits;
    }
    // The exact decimal value of `x` (at most 767 significant digits).
    let exact = format!("{x:.800e}");
    let (mantissa, exact_exp) = exact.split_once('e').expect("has exponent");
    if exact_exp.parse::<i32>().ok() != Some(exp) {
        return digits;
    }
    let exact_digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let exact_digits = exact_digits.trim_end_matches('0');
    // A tie: exactly one more digit than the shortest form, and it is a 5.
    if exact_digits.len() != k + 1 || !exact_digits.ends_with('5') {
        return digits;
    }
    let lower = &exact_digits[..k];
    let other = if digits == lower {
        // Rust rounded down to an odd digit; the alternative is one unit up.
        let last = lower.as_bytes()[k - 1] - b'0';
        if last == 9 {
            return digits; // the alternative would carry; never even anyway
        }
        format!("{}{}", &lower[..k - 1], last + 1)
    } else {
        lower.to_string()
    };
    let round_trips = format!("{}.{}e{exp}", &other[..1], &other[1..])
        .parse::<f64>()
        .is_ok_and(|y| y == x);
    if round_trips && is_even_digit(other.as_bytes()[k - 1]) {
        other
    } else {
        digits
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
    // Fast path: integers below 2^53 are exact, and JS prints all their digits.
    if n.fract() == 0.0 && n.abs() < 9007199254740992.0 {
        return (n as i64).to_string();
    }
    // ECMAScript Number::toString(10). Rust's `{:e}` gives the shortest digits
    // that round-trip, as JS requires; only the layout differs.
    let sci = format!("{:e}", n.abs()); // e.g. "1.2345e-7", "1e21"
    let (mantissa, exp) = sci.split_once('e').expect("`{:e}` always has an exponent");
    let exp = exp.parse::<i32>().expect("`{:e}` exponent is an integer");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let digits = js_tie_to_even(n.abs(), digits, exp);
    let k = digits.len() as i32;
    // Decimal point position: the value is 0.<digits> x 10^point.
    let point = exp + 1;
    let body = if k <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - k) as usize))
    } else if 0 < point && point <= 21 {
        let (int, frac) = digits.split_at(point as usize);
        format!("{int}.{frac}")
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let (first, rest) = digits.split_at(1);
        let frac = if rest.is_empty() { String::new() } else { format!(".{rest}") };
        let e = point - 1;
        format!("{first}{frac}e{}{}", if e >= 0 { "+" } else { "-" }, e.abs())
    };
    if n < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/// JS `StringToNumber` (what `Number(s)` does): surrounding whitespace is
/// ignored, an empty string is 0, `Infinity` with an optional sign, decimal
/// numbers with an optional exponent, and unsigned `0x` / `0o` / `0b`
/// integers. Anything else, including Rust-only forms such as `inf`, `nan`
/// or `1_000`, is NaN.
fn js_string_to_number(s: &str) -> f64 {
    // JS WhiteSpace and LineTerminator characters (not Rust's
    // `char::is_whitespace`, which also includes U+0085).
    let is_js_space = |c: char| {
        matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}'
            | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
    };
    let t = s.trim_matches(is_js_space);
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let radix = match t.get(..2) {
        Some("0x" | "0X") => 16,
        Some("0o" | "0O") => 8,
        Some("0b" | "0B") => 2,
        _ => 10,
    };
    if radix != 10 {
        let digits = &t[2..];
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return f64::NAN;
        }
        // Exact up to 2^128 (u128 -> f64 rounds to nearest, like JS). Longer
        // literals accumulate in f64, which may differ from JS in the last bit.
        if let Ok(n) = u128::from_str_radix(digits, radix) {
            return n as f64;
        }
        return digits.chars().fold(0.0, |acc, c| acc * f64::from(radix) + f64::from(c.to_digit(radix).unwrap()));
    }
    // Decimal: [+-] digits [. digits] [e [+-] digits], with at least one digit
    // before or after the point.
    let b = t.as_bytes();
    let mut i = usize::from(matches!(b[0], b'+' | b'-'));
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - int_start;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        digits += i - frac_start;
    }
    if digits == 0 {
        return f64::NAN;
    }
    if i < b.len() && matches!(b[i], b'e' | b'E') {
        i += 1;
        if i < b.len() && matches!(b[i], b'+' | b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            return f64::NAN;
        }
    }
    if i != b.len() {
        return f64::NAN;
    }
    t.parse().unwrap_or(f64::NAN)
}

/// JS `Math.round` semantics: ties round toward +Infinity (`round(-2.5) == -2`).
fn js_round(n: f64) -> f64 {
    if n.is_nan() || n.is_infinite() || n == 0.0 {
        return n;
    }
    if (-0.5..0.0).contains(&n) {
        return -0.0;
    }
    // `n - floor(n)` is exact for every f64. The textbook `(n + 0.5).floor()`
    // is not: the addition rounds, so round(0.49999999999999994) gave 1 and
    // round(4503599627370497) gave 4503599627370498.
    let floor = n.floor();
    if n - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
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
    /// Cumulative allocation budget for one evaluation (SPEC §7.3): every
    /// allocation adds to it and freed memory is not subtracted, so the limit
    /// is deterministic across VMs. Each `evaluate` call starts at zero.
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
    fn new(opts: &EvalOptions) -> Self {
        Vm {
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
        }
    }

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
        if v.write_display(&mut out, limit) {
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
        match &stmt.kind {
            StmtKind::LetDecl { name, init } => {
                let val = self.eval_expr(init, env)?;
                env.borrow_mut().define(name.text.clone(), val.clone());
                Ok(val)
            }
            StmtKind::FnDecl { name, params, body } => {
                let func = Value::Function(Rc::new(Function {
                    params: params.iter().map(|p| p.text.clone()).collect(),
                    body: LambdaBody::Block(body.clone()),
                    closure: Rc::clone(env),
                    is_lambda: false,
                }));
                env.borrow_mut().define(name.text.clone(), func.clone());
                Ok(func)
            }
            StmtKind::Return(expr) => {
                let val = match expr {
                    Some(e) => self.eval_expr(e, env)?,
                    None => Value::None,
                };
                Err(EvalControl::Return(val))
            }
            StmtKind::If { test, consequent, alternate } => {
                if self.eval_expr(test, env)?.is_truthy() {
                    self.eval_block(&consequent.stmts, env)
                } else if let Some(alt) = alternate {
                    self.eval_block(&alt.stmts, env)
                } else {
                    Ok(Value::None)
                }
            }
            StmtKind::For { item, iterable, body } => {
                let iter_val = self.eval_expr(iterable, env)?;
                let elements = match iter_val {
                    Value::List(l) => {
                        let len = l.borrow().len();
                        self.charge_bytes(len * VALUE_SLOT_BYTES)?;
                        l.borrow().clone()
                    }
                    _ => return Err(ClearCodeError::Runtime("for ... in expects a list".into()).into()),
                };
                let mut last = Value::None;
                for el in elements {
                    self.tick()?;
                    let loop_env = self.new_env(Some(Rc::clone(env)));
                    loop_env.borrow_mut().define(item.text.clone(), el);
                    last = self.eval_block(&body.stmts, &loop_env)?;
                }
                Ok(last)
            }
            StmtKind::Expr(e) => self.eval_expr(e, env),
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
            // Members come from the standard-library table (`stdlib.rs`).
            Value::Str(s) => match stdlib::member(Receiver::String, prop) {
                Some(e) if e.name == "length" => Ok(Value::Number(s.encode_utf16().count() as f64)),
                Some(e) => Ok(Value::BoundMethod { receiver: Box::new(obj.clone()), method: e.name.to_string() }),
                None => Err(ClearCodeError::Runtime(format!("Unknown property '{prop}' on String"))),
            },
            Value::List(l) => match stdlib::member(Receiver::List, prop) {
                Some(e) if e.name == "length" => Ok(Value::Number(l.borrow().len() as f64)),
                Some(e) => Ok(Value::BoundMethod { receiver: Box::new(obj.clone()), method: e.name.to_string() }),
                None => Err(ClearCodeError::Runtime(format!("Unknown property '{prop}' on List"))),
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
        match &expr.kind {
            ExprKind::Literal(lit) => Ok(match lit {
                Literal::Number(n) => Value::Number(*n),
                Literal::Str(s) => {
                    self.charge_bytes(s.len())?;
                    Value::Str(s.clone())
                }
                Literal::Bool(b) => Value::Bool(*b),
                Literal::None => Value::None,
            }),
            ExprKind::Ident(name) => Ok(env.borrow().get(name)?),
            ExprKind::Template(parts) => {
                let mut out = String::new();
                for p in parts {
                    let v = self.eval_expr(p, env)?;
                    let s = self.display(&v)?;
                    self.charge_bytes(s.len())?;
                    out.push_str(&s);
                }
                Ok(Value::Str(out))
            }
            ExprKind::List(items) => {
                self.charge_bytes(items.len() * VALUE_SLOT_BYTES)?;
                let mut vals = Vec::with_capacity(items.len());
                for it in items {
                    vals.push(self.eval_expr(it, env)?);
                }
                Ok(Value::new_list(vals))
            }
            ExprKind::Object(entries) => {
                self.charge_bytes(entries.len() * 64)?;
                let mut map = BTreeMap::new();
                for (k, v) in entries {
                    let k = &k.text;
                    if is_blocked_prop(k) {
                        return Err(ClearCodeError::Runtime(format!(
                            "Property '{k}' is blocked in ClearCode sandbox"
                        ))
                        .into());
                    }
                    map.insert(k.clone(), self.eval_expr(v, env)?);
                }
                Ok(Value::new_object(map))
            }
            ExprKind::Lambda { params, body } => Ok(Value::Function(Rc::new(Function {
                params: params.iter().map(|p| p.text.clone()).collect(),
                body: body.clone(),
                closure: Rc::clone(env),
                is_lambda: true,
            }))),
            ExprKind::Unary { op, arg } => {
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
            ExprKind::Binary { op, left, right } => {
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
            ExprKind::Ternary { cond, consequent, alternate } => {
                if self.eval_expr(cond, env)?.is_truthy() {
                    self.eval_expr(consequent, env)
                } else {
                    self.eval_expr(alternate, env)
                }
            }
            ExprKind::Assign { op, left, right } => self.eval_assign(op, left, right, env),
            ExprKind::Member { object, prop, optional } => {
                let obj = self.eval_expr(object, env)?;
                Ok(self.eval_member(obj, &prop.text, *optional)?)
            }
            ExprKind::Index { object, index } => {
                let obj = self.eval_expr(object, env)?;
                let idx = self.eval_expr(index, env)?;
                Ok(self.eval_index(obj, idx)?)
            }
            ExprKind::Call { callee, args } => {
                let fn_val = self.eval_expr(callee, env)?;
                let mut eval_args = Vec::with_capacity(args.len());
                for a in args {
                    eval_args.push(self.eval_expr(a, env)?);
                }
                Ok(self.invoke(&fn_val, eval_args)?)
            }
            ExprKind::OptionalChain { base, ops } => self.eval_optional_chain(base, ops, env),
            ExprKind::Match { subject, arms } => {
                let subj = self.eval_expr(subject, env)?;
                for arm in arms {
                    let matched = match &arm.pattern {
                        MatchPattern::Wildcard => true,
                        MatchPattern::Expr(pe) => self.eval_expr(pe, env)? == subj,
                    };
                    if matched {
                        return match &arm.body {
                            MatchBody::Expr(e) => self.eval_expr(e, env),
                            MatchBody::Block(b) => self.eval_block(&b.stmts, env),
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
        match &left.kind {
            ExprKind::Ident(name) => {
                let cur = if op == "=" { Value::None } else { env.borrow().get(name)? };
                let next_val = apply(self, cur)?;
                Ok(env.borrow_mut().set(name, next_val)?)
            }
            ExprKind::Member { object, prop, .. } => {
                let prop = &prop.text;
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
            ExprKind::Index { object, index } => {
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
                    cur = self.eval_member(cur, &prop.text, *optional)?;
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
            Value::Function(f) => {
                let Function { params, body, closure, is_lambda } = &**f;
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
                    LambdaBody::Block(b) => match self.eval_block(&b.stmts, &call_env) {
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
                Some(Value::Str(s)) => Ok(Value::Number(js_string_to_number(s))),
                _ => Ok(Value::Number(f64::NAN)),
            },
            "keys" => match args.first() {
                Some(Value::Object(m)) => {
                    let ks: Vec<Value> = m.borrow().keys().cloned().map(Value::Str).collect();
                    self.charge_bytes(ks.len() * VALUE_SLOT_BYTES)?;
                    Ok(Value::new_list(ks))
                }
                _ => Ok(Value::new_list(vec![])),
            },
            "values" => match args.first() {
                Some(Value::Object(m)) => {
                    let vs: Vec<Value> = m.borrow().values().cloned().collect();
                    self.charge_bytes(vs.len() * VALUE_SLOT_BYTES)?;
                    Ok(Value::new_list(vs))
                }
                _ => Ok(Value::new_list(vec![])),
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
                // JS `Math.min` / `Math.max` over the numeric arguments: NaN
                // if any is NaN, and -0 is smaller than +0. (Rust's f64::min
                // would skip NaN.)
                let is_min = name == "min";
                let mut res = if is_min { f64::INFINITY } else { f64::NEG_INFINITY };
                for v in &args {
                    let Value::Number(n) = v else { continue };
                    let n = *n;
                    if n.is_nan() {
                        res = f64::NAN;
                        break;
                    }
                    let better = if is_min {
                        n < res || (n == res && n.is_sign_negative())
                    } else {
                        n > res || (n == res && n.is_sign_positive())
                    };
                    if better {
                        res = n;
                    }
                }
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
                        // JS parity: split into UTF-16 code units. Half of a
                        // surrogate pair becomes U+FFFD (SPEC §8: strings are
                        // well-formed), as JS `toWellFormed()` would give.
                        s.encode_utf16().map(|u| Value::Str(String::from_utf16_lossy(&[u]))).collect()
                    } else {
                        s.split(&sep).map(|p| Value::Str(p.to_string())).collect()
                    };
                    self.charge_bytes(parts.len() * VALUE_SLOT_BYTES + s.len())?;
                    Ok(Value::new_list(parts))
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
                    self.charge_bytes(snapshot.len() * VALUE_SLOT_BYTES)?;
                    let mut out = Vec::new();
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        if self.invoke(&cb, vec![item.clone(), Value::Number(idx as f64)])?.is_truthy() {
                            out.push(item);
                        }
                    }
                    Ok(Value::new_list(out))
                }
                "map" => {
                    let cb = args.first().cloned().unwrap_or(Value::None);
                    let snapshot = list_rc.borrow().clone();
                    self.charge_bytes(snapshot.len() * VALUE_SLOT_BYTES)?;
                    let mut out = Vec::with_capacity(snapshot.len());
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        out.push(self.invoke(&cb, vec![item, Value::Number(idx as f64)])?);
                    }
                    Ok(Value::new_list(out))
                }
                "find" => {
                    let cb = args.first().cloned().unwrap_or(Value::None);
                    let snapshot = list_rc.borrow().clone();
                    self.charge_bytes(snapshot.len() * VALUE_SLOT_BYTES)?;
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
                    self.charge_bytes(snapshot.len() * VALUE_SLOT_BYTES)?;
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
                    self.charge_bytes(snapshot.len() * VALUE_SLOT_BYTES)?;
                    for (idx, item) in snapshot.into_iter().enumerate() {
                        if !self.invoke(&cb, vec![item, Value::Number(idx as f64)])?.is_truthy() {
                            return Ok(Value::Bool(false));
                        }
                    }
                    Ok(Value::Bool(true))
                }
                "push" => {
                    self.charge_bytes(VALUE_SLOT_BYTES)?;
                    let v = args.first().cloned().unwrap_or(Value::None);
                    list_rc.borrow_mut().push(v);
                    Ok(Value::Number(list_rc.borrow().len() as f64))
                }
                "unshift" => {
                    let len = list_rc.borrow().len();
                    self.charge_bytes((len + 1) * VALUE_SLOT_BYTES)?;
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
                    self.charge_bytes(slice_vec.len() * VALUE_SLOT_BYTES)?;
                    Ok(Value::new_list(slice_vec))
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

/// A reference that `reachable_envs` still has to visit.
enum Reach {
    List(ListRc),
    Object(ObjRc),
    Env(Rc<RefCell<Env>>),
}

/// The addresses of every environment `root` can reach through closures,
/// bound-method receivers, list and object contents, and environment
/// variables and parents. Uses a loop, so deep or cyclic values are safe.
fn reachable_envs(root: &Value) -> HashSet<usize> {
    fn push(v: &Value, work: &mut Vec<Reach>) {
        match v {
            Value::List(l) => work.push(Reach::List(Rc::clone(l))),
            Value::Object(o) => work.push(Reach::Object(Rc::clone(o))),
            Value::Function(f) => work.push(Reach::Env(Rc::clone(&f.closure))),
            Value::BoundMethod { receiver, .. } => push(receiver, work),
            _ => {}
        }
    }

    let mut envs = HashSet::new();
    let mut containers = HashSet::new();
    let mut work = Vec::new();
    push(root, &mut work);
    while let Some(item) = work.pop() {
        match item {
            Reach::List(l) => {
                if containers.insert(Rc::as_ptr(&l) as usize) {
                    for v in l.borrow().iter() {
                        push(v, &mut work);
                    }
                }
            }
            Reach::Object(o) => {
                if containers.insert(Rc::as_ptr(&o) as usize) {
                    for v in o.borrow().values() {
                        push(v, &mut work);
                    }
                }
            }
            Reach::Env(e) => {
                if envs.insert(Rc::as_ptr(&e) as usize) {
                    let env = e.borrow();
                    for v in env.vars.values() {
                        push(v, &mut work);
                    }
                    if let Some(parent) = &env.parent {
                        work.push(Reach::Env(Rc::clone(parent)));
                    }
                }
            }
        }
    }
    envs
}

/// Clear every environment in `envs` that `result` cannot reach, which frees
/// closure <-> environment reference cycles among them.
fn break_unreachable_cycles(envs: &[Rc<RefCell<Env>>], result: &Value) {
    let keep = reachable_envs(result);
    for env in envs {
        if !keep.contains(&(Rc::as_ptr(env) as usize)) {
            let mut env = env.borrow_mut();
            env.vars.clear();
            env.parent = None;
        }
    }
}

pub fn evaluate(source: &str, opts: EvalOptions) -> Result<EvalResult, ClearCodeError> {
    let stmts = parse(source).map_err(ClearCodeError::Syntax)?;

    let mut vm = Vm::new(&opts);

    let root = vm.new_env(None);
    for builtin in stdlib::FUNCTIONS {
        root.borrow_mut()
            .define(builtin.name.into(), Value::NativeFn(builtin.name.into()));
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

    // Break closure Env Rc cycles, but only in environments the result cannot
    // reach. A returned closure, or a list or object that holds one, keeps
    // every environment it needs, so the host can still call it.
    break_unreachable_cycles(&vm.tracked_envs, &last);

    Ok(EvalResult {
        value: last,
        output: vm.output,
        steps: vm.steps,
        allocated_bytes: vm.allocated_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Evaluate `src`, then call the function found at `path` in the result
    /// (as the host would) with a fresh VM.
    fn call_returned(src: &str, path: &[&str]) -> Result<Value, ClearCodeError> {
        let result = evaluate(src, EvalOptions::default())?;
        let mut f = result.value.clone();
        for key in path {
            f = match (&f, key.parse::<usize>()) {
                (Value::List(l), Ok(i)) => l.borrow()[i].clone(),
                (Value::Object(o), _) => o.borrow()[*key].clone(),
                _ => panic!("no '{key}' in {:?}", f),
            };
        }
        let mut vm = Vm::new(&EvalOptions::default());
        vm.invoke(&f, vec![])
    }

    #[test]
    fn closure_in_returned_object_keeps_its_variables() {
        // Before: every environment was cleared unless the result itself was a
        // function, so this failed with "Unknown variable 'c'".
        let v = call_returned("let c = 41\n{ get: () => c + 1 }", &["get"]).unwrap();
        assert_eq!(v, Value::Number(42.0));
    }

    #[test]
    fn closures_in_returned_list_keep_their_call_environments() {
        let src = "fn make(n) {\n  let twice = n * 2\n  return () => twice\n}\n[make(1), make(5)]";
        assert_eq!(call_returned(src, &["1"]).unwrap(), Value::Number(10.0));
        assert_eq!(call_returned(src, &["0"]).unwrap(), Value::Number(2.0));
    }

    #[test]
    fn cyclic_result_with_closure_terminates_and_stays_callable() {
        let src = "let o = { n: 7 }\no.me = o\no.f = () => o.me.me.n\no";
        assert_eq!(call_returned(src, &["f"]).unwrap(), Value::Number(7.0));
    }

    #[test]
    fn unreachable_closure_cycles_are_freed_and_reachable_ones_kept() {
        let func = |env: &Rc<RefCell<Env>>| {
            Value::Function(Rc::new(Function {
                params: vec![],
                body: LambdaBody::Expr(Box::new(Expr::new(ExprKind::Literal(Literal::None), Span::default()))),
                closure: Rc::clone(env),
                is_lambda: true,
            }))
        };
        // Two environments, each holding a closure over itself: a cycle each.
        let kept = Env::new(None);
        let dropped = Env::new(None);
        kept.borrow_mut().define("f".into(), func(&kept));
        dropped.borrow_mut().define("f".into(), func(&dropped));
        let (kept_weak, dropped_weak) = (Rc::downgrade(&kept), Rc::downgrade(&dropped));

        let result = func(&kept);
        break_unreachable_cycles(&[kept, dropped], &result);

        assert!(dropped_weak.upgrade().is_none(), "unreachable cycle was not freed");
        let kept = kept_weak.upgrade().expect("reachable environment was freed");
        assert!(kept.borrow().get("f").is_ok(), "reachable environment was cleared");
    }

    #[test]
    fn numbers_format_like_javascript() {
        // Expected strings are what `String(x)` gives in JavaScript.
        let cases: [(f64, &str); 19] = [
            // Exact ties between two shortest forms round to the even digit.
            // (Written as sums so the literals hold exactly the tie values.)
            (744106116989913.0 + 0.25, "744106116989913.2"),
            (29530311387535.0 + 0.8125, "29530311387535.812"),
            (100.0, "100"),
            (123.456, "123.456"),
            (-1.5, "-1.5"),
            (0.1 + 0.2, "0.30000000000000004"),
            (9007199254740992.0, "9007199254740992"),
            (1e20, "100000000000000000000"),
            (123456789012345680000.0, "123456789012345680000"),
            (1e21, "1e+21"),
            (-1e21, "-1e+21"),
            (1.5e300, "1.5e+300"),
            (f64::MAX, "1.7976931348623157e+308"),
            (0.000001, "0.000001"),
            (0.0000015, "0.0000015"),
            (1e-7, "1e-7"),
            (-1.5e-7, "-1.5e-7"),
            (5e-324, "5e-324"),
            (-0.0, "0"),
        ];
        for (n, want) in cases {
            assert_eq!(format_js_number(n), want, "format of {n:e}");
        }
    }

    #[test]
    fn round_matches_javascript_math_round() {
        // Expected values are what `Math.round(x)` gives in JavaScript.
        let cases: [(f64, f64); 8] = [
            (2.5, 3.0),
            (-2.5, -2.0),
            (0.49999999999999994, 0.0),
            (4503599627370497.0, 4503599627370497.0),
            (-4503599627370497.0, -4503599627370497.0),
            (1.5, 2.0),
            (-1.5, -1.0),
            (-0.7, -1.0),
        ];
        for (n, want) in cases {
            assert_eq!(js_round(n), want, "round({n})");
        }
        assert!(js_round(-0.3).is_sign_negative(), "round(-0.3) is -0 in JS");
    }
}
