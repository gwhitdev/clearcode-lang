use std::fs;
use clearcode::{evaluate, ClearCodeError, EvalOptions, Value};

#[test]
fn conformance_arithmetic_and_durations() {
    let res = evaluate("let wait = 150ms\nlet cache = 30s\nwait + cache + 2 * 5", EvalOptions::default()).unwrap();
    assert_eq!(res.value, Value::Number(30160.0));
}

#[test]
fn conformance_string_interpolation() {
    let res = evaluate("let name = \"ClearCode\"\nlet ver = 1\n\"Welcome to {name} v{ver}!\"", EvalOptions::default()).unwrap();
    assert_eq!(res.value, Value::Str("Welcome to ClearCode v1!".into()));
}

#[test]
fn conformance_strict_equality() {
    let res = evaluate("(\"0\" == 0) or (\"\" == false) or (none == 0)", EvalOptions::default()).unwrap();
    assert_eq!(res.value, Value::Bool(false));
}

#[test]
fn conformance_plain_english_logic_and_nullish() {
    let res = evaluate("let user = { name: none }\nlet ok = true and not false\nok ? (user.name ?? \"Guest\") : \"No\"", EvalOptions::default()).unwrap();
    assert_eq!(res.value, Value::Str("Guest".into()));
}

#[test]
fn conformance_lambdas_and_portable_stdlib() {
    let res = evaluate(
        "let items = [\"  Apple \", \"banana\", \"Apricot\"]\nitems.map(s => s.trim().lower()).filter(s => s.startsWith(\"a\")).join(\", \")",
        EvalOptions::default(),
    ).unwrap();
    assert_eq!(res.value, Value::Str("apple, apricot".into()));
}

#[test]
fn conformance_if_else_and_for_in() {
    let res = evaluate(
        "let nums = [1, 2, 3, 4, 5]\nlet sum = 0\nfor n in nums {\n  if n % 2 == 0 { sum += n }\n}\nsum",
        EvalOptions::default(),
    ).unwrap();
    assert_eq!(res.value, Value::Number(6.0));
}

#[test]
fn conformance_match_expression() {
    let res = evaluate(
        "let code = 404\nmatch code {\n  200 => \"OK\"\n  404 => \"Not Found\"\n  _ => \"Other\"\n}",
        EvalOptions::default(),
    ).unwrap();
    assert_eq!(res.value, Value::Str("Not Found".into()));
}

#[test]
fn sandbox_blocks_prototype_and_ambient_globals() {
    let err1 = evaluate("let o = {}\no.__proto__", EvalOptions::default()).err().unwrap();
    assert!(err1.to_string().contains("blocked in ClearCode sandbox"));

    let err2 = evaluate("process", EvalOptions::default()).err().unwrap();
    assert!(err2.to_string().contains("Unknown variable 'process'"));
}

#[test]
fn sandbox_enforces_step_limit() {
    let err = evaluate(
        "fn loop(n) { return loop(n + 1) }\nloop(0)",
        EvalOptions { max_steps: 200, ..EvalOptions::default() },
    )
    .err()
    .unwrap();
    assert_eq!(err, ClearCodeError::StepLimitExceeded(200));
}

#[test]
fn example_hello_clear_runs_natively() {
    let src = fs::read_to_string("examples/hello.clear").unwrap();
    let res = evaluate(&src, EvalOptions::default()).unwrap();
    assert_eq!(res.output, vec!["You have 2 tasks left to do!".to_string()]);
}
