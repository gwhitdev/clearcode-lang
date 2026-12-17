//! ClearCode (.clear) — Native Rust Parser & Sandboxed VM (v0.4)

pub mod ast;
pub mod lexer;
pub mod parser;
pub mod source;
pub mod vm;

pub use lexer::tokenize;
pub use parser::parse;
pub use source::{LineIndex, SyntaxError};
pub use vm::{evaluate, ClearCodeError, EvalOptions, EvalResult, Value};
