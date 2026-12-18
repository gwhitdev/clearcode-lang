//! ClearCode Native CLI (`clearcode run | ast | check [--json] | fmt [--check] <file.clear>`)

use std::env;
use std::fs;
use std::process;

use clearcode::analysis::{Diagnostic, Severity};
use clearcode::{analyze, evaluate, parse, EvalOptions, LineIndex};

const USAGE: &str = "Usage: clearcode <run|ast|check|fmt> [--json] [--check] <file.clear>";

fn main() {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let mut flag = |name: &str| match args.iter().position(|a| a == name) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    };
    let json = flag("--json");
    let check_only = flag("--check");
    if args.len() != 2 {
        eprintln!("{USAGE}");
        process::exit(1);
    }

    let cmd = args[0].as_str();
    let path = &args[1];
    if json && cmd != "check" {
        eprintln!("--json works only with check.\n{USAGE}");
        process::exit(1);
    }
    if check_only && cmd != "fmt" {
        eprintln!("--check works only with fmt.\n{USAGE}");
        process::exit(1);
    }
    let src = fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("Failed to read '{path}': {e}");
        process::exit(1);
    });

    match cmd {
        "check" => check(path, &src, json),
        "fmt" => fmt(path, &src, check_only),
        "ast" => match parse(&src) {
            Ok(ast) => println!("{ast:#?}"),
            Err(e) => {
                eprintln!("✖ {e}");
                process::exit(1);
            }
        },
        "run" => {
            let opts = EvalOptions {
                print_to_stdout: true,
                allow_print: true,
                ..EvalOptions::default()
            };
            if let Err(e) = evaluate(&src, opts) {
                eprintln!("✖ {e}");
                process::exit(1);
            }
        }
        other => {
            eprintln!("Unknown command '{other}'. Use run, ast, check, or fmt.");
            process::exit(1);
        }
    }
}

/// Format a file in place. With `--check`, only report whether it is
/// formatted (exit status 1 if not), as CI needs.
fn fmt(path: &str, src: &str, check_only: bool) {
    let formatted = match clearcode::format::format(src, &clearcode::format::FormatOptions::default()) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("✖ {path}: cannot format code with a syntax error: {e}");
            process::exit(1);
        }
    };
    if formatted == src {
        return;
    }
    if check_only {
        eprintln!("✖ {path} is not formatted. Run: clearcode fmt {path}");
        process::exit(1);
    }
    if let Err(e) = fs::write(path, formatted) {
        eprintln!("Failed to write '{path}': {e}");
        process::exit(1);
    }
}

/// Report syntax errors and warnings. Exits with 1 when there are errors.
fn check(path: &str, src: &str, json: bool) {
    let analysis = analyze(src);
    let diags = &analysis.diagnostics;
    if json {
        println!("{}", diagnostics_json(diags, &analysis.index));
    } else if diags.is_empty() {
        println!("✔ {path} is valid ClearCode");
    } else {
        for d in diags {
            let (line, col) = analysis.index.line_col(d.span.start);
            let level = match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            eprintln!("{path}:{line}:{col}: {level}[{}]: {}", d.code, d.message);
        }
    }
    if diags.iter().any(|d| d.severity == Severity::Error) {
        process::exit(1);
    }
}

/// A JSON array of diagnostics. Lines and columns are 1-based; columns count
/// characters. `end_line`/`end_col` point just past the problem.
fn diagnostics_json(diags: &[Diagnostic], index: &LineIndex) -> String {
    let items: Vec<String> = diags
        .iter()
        .map(|d| {
            let (line, col) = index.line_col(d.span.start);
            let (end_line, end_col) = index.line_col(d.span.end);
            let severity = match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            format!(
                "{{\"severity\":\"{severity}\",\"code\":\"{}\",\"message\":{},\"line\":{line},\"col\":{col},\"end_line\":{end_line},\"end_col\":{end_col}}}",
                d.code,
                json_string(&d.message)
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
