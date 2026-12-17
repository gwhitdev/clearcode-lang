//! ClearCode (.clear) — Native Rust Parser & Sandboxed VM (v0.2)

pub mod ast;
pub mod lexer;
pub mod parser;
pub mod vm;

pub use lexer::tokenize;
pub use parser::parse;
pub use vm::{evaluate, ClearCodeError, EvalOptions, EvalResult, Value};
