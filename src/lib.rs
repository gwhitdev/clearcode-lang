//! ClearCode (.clear) — Native Rust Parser & Sandboxed VM (v0.4)

pub mod analysis;
pub mod format;
pub mod ast;
pub mod lexer;
pub mod parser;
pub mod source;
pub mod stdlib;
pub mod vm;

pub use analysis::analyze;
pub use lexer::tokenize;
pub use parser::parse;
pub use source::{LineIndex, SyntaxError};
pub use vm::{evaluate, ClearCodeError, EvalOptions, EvalResult, Value};
