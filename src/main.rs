//! ClearCode Native CLI (`clearcode run | ast | check <file.clear>`)

use std::env;
use std::fs;
use std::process;

use clearcode::{evaluate, parse, EvalOptions};

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: clearcode <run|ast|check> <file.clear>");
        process::exit(1);
    }

    let cmd = args[1].as_str();
    let path = &args[2];
    let src = fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("Failed to read '{path}': {e}");
        process::exit(1);
    });

    match cmd {
        "check" => match parse(&src) {
            Ok(_) => println!("✔ {path} is valid ClearCode"),
            Err(e) => {
                eprintln!("✖ {e}");
                process::exit(1);
            }
        },
        "ast" => match parse(&src) {
            Ok(ast) => println!("{ast:#?}"),
            Err(e) => {
                eprintln!("✖ {e}");
                process::exit(1);
            }
        },
        "run" => {
            let opts = EvalOptions {
                allow_print: true,
                print_to_stdout: true,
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
