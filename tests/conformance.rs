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
            JsonVal::Arr(items) => Value::new_list(items.iter().map(|v| v.to_clearcode_value()).collect()),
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
                // Decode one UTF-8 character. (Validating the whole rest of the
                // file for every character made parsing quadratic.)
                let width = match self.bytes[self.pos] {
                    b if b < 0x80 => 1,
                    b if b >= 0xF0 => 4,
                    b if b >= 0xE0 => 3,
                    _ => 2,
                };
                let ch = std::str::from_utf8(&self.bytes[self.pos..self.pos + width])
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
    // Cases nest up to 200 levels deep; see `test_stack_size`.
    on_test_stack(run_json_conformance_cases);
}

/// Runs `conformance/analysis.json`: each case lists the diagnostics that
/// `analyze` must report, in order, with 1-based line and character column.
#[test]
fn run_analysis_conformance_suite() {
    let raw = fs::read_to_string("conformance/analysis.json").unwrap();
    let mut parser = JsonParser { bytes: raw.as_bytes(), pos: 0 };
    let JsonVal::Arr(cases) = parser.parse_val() else {
        panic!("conformance/analysis.json must be a JSON array")
    };
    assert!(cases.len() >= 10, "Expected at least 10 analysis cases");
    for case in cases {
        let name = case.get("name").unwrap().as_str();
        let code = case.get("code").unwrap().as_str();
        let JsonVal::Arr(expected) = case.get("expect").unwrap() else { panic!("'{name}': expect must be a list") };
        let analysis = clearcode::analyze(code);
        let got: Vec<String> = analysis
            .diagnostics
            .iter()
            .map(|d| {
                let (line, col) = analysis.index.line_col(d.span.start);
                let severity = match d.severity {
                    clearcode::analysis::Severity::Error => "error",
                    clearcode::analysis::Severity::Warning => "warning",
                };
                format!("{severity} {} {line}:{col} {}", d.code, d.message)
            })
            .collect();
        let want: Vec<String> = expected
            .iter()
            .map(|e| {
                let num = |k: &str| match e.get(k) {
                    Some(JsonVal::Num(n)) => *n as usize,
                    other => panic!("'{name}': {k} must be a number, got {other:?}"),
                };
                format!(
                    "{} {} {}:{} {}",
                    e.get("severity").unwrap().as_str(),
                    e.get("code").unwrap().as_str(),
                    num("line"),
                    num("col"),
                    e.get("message").unwrap().as_str()
                )
            })
            .collect();
        assert_eq!(got, want, "Analysis case '{name}'");
    }
}

fn run_json_conformance_cases() {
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
        // Error-path cases: `expect_error` is a prefix of the error's display text.
        if let Some(want) = case.get("expect_error") {
            let want = want.as_str();
            match evaluate(code, EvalOptions::default()) {
                Err(e) => assert!(
                    e.to_string().starts_with(want),
                    "Conformance case '{name}': expected error starting with '{want}', got '{e}'"
                ),
                Ok(res) => panic!(
                    "Conformance case '{name}': expected error '{want}', got value {:?}",
                    res.value
                ),
            }
            continue;
        }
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
    assert!(err.message.contains("Unclosed block comment"), "Got: {err}");
}

#[test]
fn string_interpolation_rejects_statements_and_trailing_tokens_with_source_pos() {
    assert!(parse("\"{let y = 1}\"").is_err());
    let err = parse("\n\n\"{a b}\"").err().unwrap();
    // `b` is on line 3, column 5; its byte offset is 6.
    assert_eq!((err.line, err.col, err.span.start), (3, 5, 6), "got: {err}");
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

// ---------------------------------------------------------------------------
// Nesting depth: untrusted source must never overflow the native stack
// ---------------------------------------------------------------------------

/// Deeply nested shapes, as functions of the nesting level `n`.
fn nested_programs(n: usize) -> Vec<(&'static str, String)> {
    let mut compounding = "1".to_string();
    for _ in 0..n / 5 {
        // Each level adds a parenthesis plus 4 operators on top of the left operand.
        compounding = format!("({compounding} + 1 + 1 + 1 + 1)");
    }
    vec![
        ("parens", format!("{}1{}", "(".repeat(n), ")".repeat(n))),
        ("lists", format!("{}{}", "[".repeat(n), "]".repeat(n))),
        ("unary minus", format!("{}1", "-".repeat(n))),
        ("not", format!("{}true", "not ".repeat(n))),
        ("operator chain", format!("1{}", " + 1".repeat(n))),
        ("or chain", format!("false{}", " or false".repeat(n))),
        ("compounding chains", compounding),
        ("assignment chain", format!("let a = 1\na{}", " = a".repeat(n))),
        ("lambdas", format!("{}1", "x => ".repeat(n))),
        ("calls", format!("{}1{}", "abs(".repeat(n), ")".repeat(n))),
        ("blocks", format!("{}1{}", "if true {\n".repeat(n), "\n}".repeat(n))),
        (
            "else if chain",
            format!("if false {{ 1 }}{} else {{ 2 }}", " else if false { 1 }".repeat(n)),
        ),
        (
            "interpolation",
            format!("let x = 1\n\"{{{}x{}}}\"", "(".repeat(n), ")".repeat(n)),
        ),
    ]
}

/// 1 MiB (the Windows main-thread default) in release builds. Unoptimised
/// debug frames are ~20x larger (~20 KiB per nesting level, ~5 MiB at
/// `MAX_NESTING_DEPTH`), so debug builds get 16 MiB.
#[cfg(not(target_family = "wasm"))]
fn test_stack_size() -> usize {
    let mib = if cfg!(debug_assertions) { 16 } else { 1 };
    mib * 1024 * 1024
}

/// Run `f` on a thread with `test_stack_size()`. A stack overflow aborts the
/// whole test process, so returning at all means no crash.
///
/// WebAssembly has no threads here, so `f` runs inline. Rust's WASM targets
/// link with a 1 MiB stack by default, so this checks the same 1 MiB claim
/// inside WASM (release builds only, as on native targets).
#[cfg(target_family = "wasm")]
fn on_test_stack<T>(f: impl FnOnce() -> T) -> T {
    f()
}

#[cfg(not(target_family = "wasm"))]
fn on_test_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(test_stack_size())
        .spawn(f)
        .unwrap()
        .join()
        .unwrap_or_else(|e| std::panic::resume_unwind(e))
}

fn eval_on_small_stack(src: String) -> Result<(), ClearCodeError> {
    on_test_stack(move || evaluate(&src, EvalOptions::default()).map(|_| ()))
}

#[test]
fn deep_nesting_within_limit_runs_on_small_stack() {
    let n = clearcode::parser::MAX_NESTING_DEPTH - 8;
    for (name, src) in nested_programs(n) {
        if let Err(e) = eval_on_small_stack(src) {
            panic!("{name}: nesting {n} should be allowed, got {e}");
        }
    }
}

#[test]
fn excessive_nesting_is_syntax_error_not_stack_overflow() {
    for (name, src) in nested_programs(20_000) {
        match eval_on_small_stack(src) {
            Err(ClearCodeError::Syntax(e)) if e.message.contains("Nesting too deep") => {}
            other => panic!("{name}: expected nesting syntax error, got {other:?}"),
        }
    }
}

/// The words in every `(?<![\\w$])(a|b|c)(?![\\w$])` alternation of a grammar rule.
fn grammar_words(rule: &JsonVal) -> Vec<String> {
    let mut words = Vec::new();
    let mut texts = Vec::new();
    if let Some(m) = rule.get("match") {
        texts.push(m.as_str().to_string());
    }
    if let Some(JsonVal::Arr(patterns)) = rule.get("patterns") {
        for p in patterns {
            if let Some(m) = p.get("match") {
                texts.push(m.as_str().to_string());
            }
        }
    }
    for t in texts {
        if let Some(inner) = t.strip_prefix("(?<![\\w$])(").and_then(|r| r.split(")(?![\\w$])").next()) {
            words.extend(inner.split('|').map(str::to_string));
        }
    }
    words.sort();
    words
}

/// The VS Code grammar must highlight exactly the lexer's keywords and the
/// standard library's built-in functions.
#[test]
fn editor_grammar_matches_the_language() {
    let raw = fs::read_to_string("editors/vscode/syntaxes/clear.tmLanguage.json").unwrap();
    let grammar = JsonParser { bytes: raw.as_bytes(), pos: 0 }.parse_val();
    let repo = grammar.get("repository").unwrap();

    let mut keywords: Vec<String> = clearcode::lexer::KEYWORDS.iter().map(|k| k.to_string()).collect();
    keywords.sort();
    assert_eq!(grammar_words(repo.get("keywords").unwrap()), keywords, "grammar keywords");

    let mut builtins: Vec<String> = clearcode::stdlib::FUNCTIONS.iter().map(|f| f.name.to_string()).collect();
    builtins.sort();
    assert_eq!(grammar_words(repo.get("builtins").unwrap()), builtins, "grammar built-ins");
}

