//! ClearCode Native CLI (`clearcode run | ast | check [--json] <file.clear>`)

use std::env;
use std::fs;
use std::process;

use clearcode::analysis::{Diagnostic, Severity};
use clearcode::{analyze, evaluate, parse, EvalOptions, LineIndex};

const USAGE: &str = "Usage: clearcode <run|ast|check> [--json] <file.clear>";

fn main() {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let json = if let Some(i) = args.iter().position(|a| a == "--json") {
        args.remove(i);
        true
    } else {
        false
    };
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
    let src = fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("Failed to read '{path}': {e}");
        process::exit(1);
    });

    match cmd {
        "check" => check(path, &src, json),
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
            eprintln!("Unknown command '{other}'. Use run, ast, or check.");
            process::exit(1);
        }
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
