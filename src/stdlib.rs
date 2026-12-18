//! The standard library as data: every built-in function and every String /
//! List member, with its signature, a one-line description and an example.
//!
//! This table is the single source of truth. The VM only accepts members
//! listed here, editors use it for completion, hover and signature help, and
//! a test runs every example against the VM.

/// What a member belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receiver {
    String,
    List,
}

impl Receiver {
    pub fn name(self) -> &'static str {
        match self {
            Receiver::String => "String",
            Receiver::List => "List",
        }
    }
}

/// A built-in function (`print`, `str`, ...) or a String / List member.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry {
    pub name: &'static str,
    /// e.g. `split(sep)` or `length`.
    pub signature: &'static str,
    /// Parameter names, for signature help. Empty for properties.
    pub params: &'static [&'static str],
    pub doc: &'static str,
    /// A ClearCode expression and the text that `str()` of its value gives.
    pub example: (&'static str, &'static str),
    /// `true` for `.length`: read without a call.
    pub is_property: bool,
}

const fn f(
    name: &'static str,
    signature: &'static str,
    params: &'static [&'static str],
    doc: &'static str,
    example: (&'static str, &'static str),
) -> Entry {
    Entry { name, signature, params, doc, example, is_property: false }
}

const fn prop(name: &'static str, doc: &'static str, example: (&'static str, &'static str)) -> Entry {
    Entry { name, signature: name, params: &[], doc, example, is_property: true }
}

/// Built-in functions, defined in every program's root scope.
pub const FUNCTIONS: &[Entry] = &[
    f("print", "print(...values)", &["...values"],
      "Write the values, separated by spaces, as one line of output. Needs the host's `print` capability.",
      ("print(1)", "none")),
    f("str", "str(value)", &["value"], "Convert a value to text.", ("str([1, 2])", "[1, 2]")),
    f("num", "num(value)", &["value"],
      "Convert to a number: `true` is 1, `none` and `\"\"` are 0. Text converts like JavaScript's `Number()` (`\"0x10\"` is 16); text that is not a number is `NaN`.",
      ("num(\" 42 \")", "42")),
    f("bool", "bool(value)", &["value"],
      "`false` for `none`, `false`, `0`, `NaN` and `\"\"`; otherwise `true`.", ("bool(\"\")", "false")),
    f("keys", "keys(object)", &["object"], "The keys of an object, in sorted order.", ("keys({ b: 1, a: 2 })", "[a, b]")),
    f("values", "values(object)", &["object"], "The values of an object, in key order.", ("values({ b: 1, a: 2 })", "[2, 1]")),
    f("min", "min(...numbers)", &["...numbers"],
      "The smallest number. Ignores non-numbers; `Infinity` when there are none; `NaN` if any is `NaN`.", ("min(3, 1, 2)", "1")),
    f("max", "max(...numbers)", &["...numbers"],
      "The largest number. Ignores non-numbers; `-Infinity` when there are none; `NaN` if any is `NaN`.", ("max(3, 1, 2)", "3")),
    f("round", "round(n)", &["n"], "Round to the nearest integer; halves round up (`round(-2.5)` is -2).", ("round(2.5)", "3")),
    f("floor", "floor(n)", &["n"], "Round down.", ("floor(-1.5)", "-2")),
    f("ceil", "ceil(n)", &["n"], "Round up.", ("ceil(1.2)", "2")),
    f("abs", "abs(n)", &["n"], "The absolute value.", ("abs(-3)", "3")),
];

/// Members of String values.
pub const STRING_MEMBERS: &[Entry] = &[
    prop("length", "The number of UTF-16 code units (`\"😀\".length` is 2).", ("\"abc\".length", "3")),
    f("trim", "trim()", &[], "Remove whitespace from both ends.", ("\"  hi \".trim()", "hi")),
    f("lower", "lower()", &[], "Lower-case copy.", ("\"Hi\".lower()", "hi")),
    f("upper", "upper()", &[], "Upper-case copy.", ("\"Hi\".upper()", "HI")),
    f("includes", "includes(text)", &["text"], "Whether the text occurs in the string.", ("\"hello\".includes(\"ell\")", "true")),
    f("startsWith", "startsWith(text)", &["text"], "Whether the string starts with the text.", ("\"hello\".startsWith(\"he\")", "true")),
    f("endsWith", "endsWith(text)", &["text"], "Whether the string ends with the text.", ("\"hello\".endsWith(\"lo\")", "true")),
    f("split", "split(sep)", &["sep"], "Split into a list at each `sep`; `\"\"` splits into UTF-16 code units.", ("\"a,b\".split(\",\")", "[a, b]")),
    f("replace", "replace(old, new)", &["old", "new"], "Replace every occurrence of `old` with `new`.", ("\"a-b-c\".replace(\"-\", \"+\")", "a+b+c")),
    f("slice", "slice(start, end?)", &["start", "end?"],
      "The part from `start` up to `end` (UTF-16 indices; negative counts from the end).", ("\"hello\".slice(1, 3)", "el")),
];

/// Members of List values.
pub const LIST_MEMBERS: &[Entry] = &[
    prop("length", "The number of items.", ("[1, 2, 3].length", "3")),
    f("filter", "filter(fn)", &["fn"], "A new list of the items for which `fn(item, index)` is truthy.", ("[1, 2, 3].filter(n => n > 1)", "[2, 3]")),
    f("map", "map(fn)", &["fn"], "A new list of `fn(item, index)` for each item.", ("[1, 2].map(n => n * 10)", "[10, 20]")),
    f("find", "find(fn)", &["fn"], "The first item for which `fn(item, index)` is truthy, or `none`.", ("[1, 2, 3].find(n => n > 1)", "2")),
    f("any", "any(fn)", &["fn"], "Whether `fn(item, index)` is truthy for at least one item.", ("[1, 2].any(n => n > 1)", "true")),
    f("all", "all(fn)", &["fn"], "Whether `fn(item, index)` is truthy for every item.", ("[1, 2].all(n => n > 1)", "false")),
    f("push", "push(value)", &["value"], "Add to the end. Returns the new length.", ("[1].push(2)", "2")),
    f("unshift", "unshift(value)", &["value"], "Add to the start. Returns the new length.", ("[1].unshift(0)", "2")),
    f("join", "join(sep?)", &["sep?"], "Join the items as text, separated by `sep` (default `,`).", ("[1, 2].join(\"-\")", "1-2")),
    f("slice", "slice(start, end?)", &["start", "end?"],
      "The items from `start` up to `end` (negative counts from the end).", ("[1, 2, 3].slice(-2)", "[2, 3]")),
    f("includes", "includes(value)", &["value"], "Whether the list contains the value (strict equality).", ("[1, 2].includes(2)", "true")),
];

pub fn function(name: &str) -> Option<&'static Entry> {
    FUNCTIONS.iter().find(|e| e.name == name)
}

pub fn members(receiver: Receiver) -> &'static [Entry] {
    match receiver {
        Receiver::String => STRING_MEMBERS,
        Receiver::List => LIST_MEMBERS,
    }
}

pub fn member(receiver: Receiver, name: &str) -> Option<&'static Entry> {
    members(receiver).iter().find(|e| e.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{evaluate, EvalOptions, Value};

    fn run(example: &str) -> String {
        let opts = EvalOptions { allow_print: true, ..EvalOptions::default() };
        match evaluate(&format!("str({example})"), opts) {
            Ok(r) => match r.value {
                Value::Str(s) => s,
                other => panic!("str() gave {other:?}"),
            },
            Err(e) => panic!("example `{example}` failed: {e}"),
        }
    }

    #[test]
    fn every_example_gives_its_documented_result() {
        for e in FUNCTIONS.iter().chain(STRING_MEMBERS).chain(LIST_MEMBERS) {
            assert_eq!(run(e.example.0), e.example.1, "example of {}", e.name);
        }
    }

    #[test]
    fn every_member_is_used_by_its_example() {
        for (receiver, list) in [(Receiver::String, STRING_MEMBERS), (Receiver::List, LIST_MEMBERS)] {
            for e in list {
                assert!(
                    e.example.0.contains(&format!(".{}", e.name)),
                    "{}.{} example does not use it",
                    receiver.name(),
                    e.name
                );
            }
        }
        for e in FUNCTIONS {
            assert!(e.example.0.starts_with(&format!("{}(", e.name)), "{} example does not call it", e.name);
        }
    }
}
