use std::fs;
use clearcode::{evaluate, parse, ClearCodeError, EvalOptions, Value};

// ---------------------------------------------------------------------------
// Minimal Zero-Dependency JSON Parser for `conformance/tests.json`
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum JsonVal {
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
    Arr(Vec<JsonVal>),
    Obj(Vec<(String, JsonVal)>),
}

impl JsonVal {
    fn get(&self, key: &str) -> Option<&JsonVal> {
        if let JsonVal::Obj(entries) = self {
            entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
        } else {
            None
        }
    }
    fn as_str(&self) -> &str {
        match self {
            JsonVal::Str(s) => s,
            other => panic!("Expected JSON string, got {other:?}"),
        }
    }
    fn to_clearcode_value(&self) -> Value {
        match self {
            JsonVal::Str(s) => Value::Str(s.clone()),
            JsonVal::Num(n) => Value::Number(*n),
            JsonVal::Bool(b) => Value::Bool(*b),
            JsonVal::Null => Value::None,
            other => panic!("Unsupported expected JSON value in conformance test: {other:?}"),
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    fn parse_val(&mut self) -> JsonVal {
        self.skip_ws();
        match self.bytes[self.pos] {
            b'"' => JsonVal::Str(self.parse_str()),
            b'[' => {
                self.pos += 1;
                let mut out = Vec::new();
                loop {
                    self.skip_ws();
                    if self.bytes[self.pos] == b']' {
                        self.pos += 1;
                        return JsonVal::Arr(out);
                    }
                    out.push(self.parse_val());
                    self.skip_ws();
                    if self.bytes[self.pos] == b',' {
                        self.pos += 1;
                    }
                }
            }
            b'{' => {
                self.pos += 1;
                let mut out = Vec::new();
                loop {
                    self.skip_ws();
                    if self.bytes[self.pos] == b'}' {
                        self.pos += 1;
                        return JsonVal::Obj(out);
                    }
                    let k = self.parse_str();
                    self.skip_ws();
                    assert_eq!(self.bytes[self.pos], b':');
                    self.pos += 1;
                    let v = self.parse_val();
                    out.push((k, v));
                    self.skip_ws();
                    if self.bytes[self.pos] == b',' {
                        self.pos += 1;
                    }
                }
            }
            b't' => {
                self.pos += 4;
                JsonVal::Bool(true)
            }
            b'f' => {
                self.pos += 5;
                JsonVal::Bool(false)
            }
            b'n' => {
                self.pos += 4;
                JsonVal::Null
            }
            _ => {
                let start = self.pos;
                while self.pos < self.bytes.len()
                    && (self.bytes[self.pos].is_ascii_digit()
                        || matches!(self.bytes[self.pos], b'-' | b'+' | b'.' | b'e' | b'E'))
                {
                    self.pos += 1;
                }
                let s = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap();
                JsonVal::Num(s.parse().unwrap())
            }
        }
    }
    fn parse_str(&mut self) -> String {
        assert_eq!(self.bytes[self.pos], b'"');
        self.pos += 1;
        let mut out = String::new();
        while self.bytes[self.pos] != b'"' {
            if self.bytes[self.pos] == b'\\' {
                self.pos += 1;
                match self.bytes[self.pos] {
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    other => out.push(other as char),
                }
                self.pos += 1;
            } else {
                let ch = std::str::from_utf8(&self.bytes[self.pos..])
                    .unwrap()
                    .chars()
                    .next()
                    .unwrap();
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        self.pos += 1;
        out
    }
}

// ---------------------------------------------------------------------------
// 1. Language-Neutral JSON Conformance Runner (loads `conformance/tests.json`)
// ---------------------------------------------------------------------------

#[test]
fn run_json_conformance_suite() {
    let raw = fs::read_to_string("conformance/tests.json").unwrap();
    let mut parser = JsonParser { bytes: raw.as_bytes(), pos: 0 };
    let root = parser.parse_val();
    let cases = match root {
        JsonVal::Arr(arr) => arr,
        _ => panic!("conformance/tests.json must be a JSON array"),
    };
    assert!(cases.len() >= 17, "Expected at least 17 conformance cases");

    for case in cases {
        let name = case.get("name").unwrap().as_str();
        let code = case.get("code").unwrap().as_str();
        let expected = case.get("expect").unwrap().to_clearcode_value();
        let res = evaluate(code, EvalOptions::default())
            .unwrap_or_else(|e| panic!("Conformance case '{name}' failed with error: {e}"));
        assert_eq!(res.value, expected, "Conformance case '{name}' mismatch");
    }
}

// ---------------------------------------------------------------------------
// 2. Critical Sandbox Safety Tests (Audit #1 - #3)
// ---------------------------------------------------------------------------

#[test]
fn sandbox_enforces_call_depth_limit_with_default_steps() {
    // Previously caused a native stack overflow under default 100_000 max_steps!
    let err = evaluate("fn f(n) { return f(n + 1) }\nf(0)", EvalOptions::default())
        .err()
        .unwrap();
    assert_eq!(err, ClearCodeError::CallDepthExceeded(64));
}

#[test]
fn sandbox_enforces_memory_budget_on_string_doubling() {
    // Doubling a string 30 times previously tried to allocate 16 GiB in ~100 steps!
    let code = r#"
let s = "aaaaaaaaaaaaaaaa"
let steps = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25]
for i in steps {
  s += s
}
s.length
"#;
    let err = evaluate(
        code,
        EvalOptions {
            max_bytes: 1024 * 1024, // 1 MiB
            ..EvalOptions::default()
        },
    )
    .err()
    .unwrap();
    assert!(
        matches!(
            err,
            ClearCodeError::MemoryLimitExceeded(_) | ClearCodeError::StepLimitExceeded(_)
        ),
        "Expected memory or step limit error, got {err:?}"
    );
}

#[test]
fn sandbox_handles_self_referencing_lists_safely() {
    let code = r#"
let l = [1]
l.push(l)
let s = str(l)
let same = l == l
[s, same]
"#;
    let res = evaluate(code, EvalOptions::default()).unwrap();
    assert_eq!(res.value.format_display(), "[[1, [Circular]], true]");
}

#[test]
fn sandbox_gates_print_capability_by_default() {
    let err = evaluate("print(\"hi\")", EvalOptions::default()).err().unwrap();
    assert!(err.to_string().contains("Capability 'print'"));

    let ok = evaluate(
        "print(\"hi\")",
        EvalOptions {
            allow_print: true,
            ..EvalOptions::default()
        },
    )
    .unwrap();
    assert_eq!(ok.output, vec!["hi".to_string()]);
}

#[test]
fn sandbox_blocks_prototype_and_ambient_globals() {
    let err1 = evaluate("let o = {}\no.__proto__", EvalOptions::default())
        .err()
        .unwrap();
    assert!(err1.to_string().contains("blocked in ClearCode sandbox"));

    let err2 = evaluate("process", EvalOptions::default()).err().unwrap();
    assert!(err2.to_string().contains("Unknown variable 'process'"));
}

#[test]
fn sandbox_enforces_step_limit() {
    let err = evaluate(
        "fn loop(n) { return loop(n + 1) }\nloop(0)",
        EvalOptions {
            max_steps: 200,
            max_call_depth: 500,
            ..EvalOptions::default()
        },
    )
    .err()
    .unwrap();
    assert_eq!(err, ClearCodeError::StepLimitExceeded(200));
}

// ---------------------------------------------------------------------------
// 3. Parser, Lexer & Runtime Edge Cases (Audit #4 - #10 + Spec Gaps)
// ---------------------------------------------------------------------------

#[test]
fn negative_and_fractional_list_indices_return_none() {
    let res = evaluate("let l = [10, 20, 30]\n[l[-1], l[1.9], l[99]]", EvalOptions::default()).unwrap();
    assert_eq!(res.value.format_display(), "[none, none, none]");
}

#[test]
fn unclosed_block_comment_is_syntax_error() {
    let err = parse("/* never closed").err().unwrap();
    assert!(err.contains("Unclosed block comment"), "Got: {err}");
}

#[test]
fn string_interpolation_rejects_statements_and_trailing_tokens_with_source_pos() {
    assert!(parse("\"{let y = 1}\"").is_err());
    let err = parse("\n\n\"{a b}\"").err().unwrap();
    assert!(err.contains("3:"), "Expected line 3 in error, got: {err}");
}

#[test]
fn parser_rejects_missing_commas_and_duplicate_params() {
    assert!(parse("[1 2 3]").is_err());
    assert!(parse("f(a b)").is_err());
    assert!(parse("fn f(a b) { return a }").is_err());
    assert!(parse("fn f(a, a) { return a }").is_err());
    assert!(parse("let f = (a, a) => a").is_err());
}

#[test]
fn lexer_reserves_all_spec_keywords() {
    for kw in ["live", "auto", "load", "stream", "action", "shape", "before", "after", "proxy", "deny", "reply"] {
        let code = format!("let {kw} = 1");
        assert!(parse(&code).is_err(), "Expected keyword '{kw}' to be reserved");
    }
}

#[test]
fn unknown_properties_on_list_and_string_return_runtime_error() {
    let err1 = evaluate("[1, 2].lenght", EvalOptions::default()).err().unwrap();
    assert!(err1.to_string().contains("Unknown property 'lenght' on List"));

    let err2 = evaluate("\"hi\".nope", EvalOptions::default()).err().unwrap();
    assert!(err2.to_string().contains("Unknown property 'nope' on String"));
}

#[test]
fn example_hello_clear_runs_natively_with_print_capability() {
    let src = fs::read_to_string("examples/hello.clear").unwrap();
    let res = evaluate(
        &src,
        EvalOptions {
            allow_print: true,
            ..EvalOptions::default()
        },
    )
    .unwrap();
    assert_eq!(res.output, vec!["You have 2 tasks left to do!".to_string()]);
}
