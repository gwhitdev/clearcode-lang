# ClearCode

**ClearCode** (`.clear`) is a plain-English, sandboxed, reactive programming language written in **pure Rust (zero external dependencies, zero Node.js)**, designed to power [ClearUI](https://github.com/gwhitdev/clearui) apps and the JS-free [ClearView](https://github.com/gwhitdev/clearview) browser.

There is one implementation. It runs natively, and compiled to WebAssembly in the browser. There is no JavaScript VM and no compiler to JavaScript.

## Quick Taste

```clear
// hello.clear — Plain English, zero boilerplate, runs natively in Rust
let tasks = [
  { id: "1", text: "Learn ClearCode", done: true },
  { id: "2", text: "Build a ClearUI app", done: false },
  { id: "3", text: "Run it natively in ClearView", done: false }
]

fn remaining(list) {
  return list.filter(t => !t.done).length
}

let left = remaining(tasks)
print("You have {left} tasks left to do!")
```

## Quick Start

Requires Rust (`cargo`). The language crate has **zero external crates**; the language server in `lsp/` uses `lsp-types` and `serde_json`.

```bash
# Run every test: language, conformance & sandbox suites, and the language server
cargo test --workspace

# Run a ClearCode program natively
cargo run -- run examples/hello.clear

# Check syntax and names without running (add --json for machine-readable output)
cargo run -- check examples/hello.clear
cargo run -- check --json examples/hello.clear

# Format a file in place (or check that it is formatted, for CI)
cargo run -- fmt examples/hello.clear
cargo run -- fmt --check examples/hello.clear

# Inspect the parsed AST
cargo run -- ast examples/hello.clear
```

### WebAssembly

The library builds for the browser target:

```bash
rustup target add wasm32-unknown-unknown
cargo build --lib --release --target wasm32-unknown-unknown
```

To run the full test suite inside WebAssembly, use the WASI target and [wasmtime](https://wasmtime.dev). A WASM module has a 1 MiB stack, so this also checks that every sandbox limit holds on a 1 MiB stack.

```bash
rustup target add wasm32-wasip1
CARGO_TARGET_WASM32_WASIP1_RUNNER="wasmtime run --dir=." cargo test --release --target wasm32-wasip1
```

### Editor Support (VS Code)

`editors/vscode/` is a VS Code extension: syntax highlighting, errors and warnings as you type, hover documentation, go to definition, find references, rename, outline, completion and signature help. The features come from the `clearcode-lsp` language server, which works with any editor that speaks the Language Server Protocol.

```bash
# Build the language server
cargo build --release -p clearcode-lsp

# Build and test the extension
cd editors/vscode && npm install && npm test
```

See [editors/vscode/README.md](./editors/vscode/README.md) for installing and packaging.

## Repository Contents

- [**SPEC.md**](./SPEC.md) — Canonical ClearCode Language Specification (grammar, types, `shape`, reactive primitives, portable stdlib, sandbox guarantees).
- [**ROADMAP.md**](./ROADMAP.md) — Phased roadmap: native Rust VM -> WebAssembly build & ClearUI integration -> tooling -> ClearView integration.
- `src/` — Zero-dependency Rust **Lexer** (`lexer.rs`), **AST** with source spans (`ast.rs`), **Parser** with error recovery (`parser.rs`), **Sandboxed VM** (`vm.rs`), **Standard-library table** (`stdlib.rs`), **Static analysis** (`analysis.rs`), source positions (`source.rs`), and **CLI** (`main.rs`).
- `lsp/` — `clearcode-lsp`, the language server.
- `editors/vscode/` — The VS Code extension.
- `conformance/tests.json`, `conformance/analysis.json` & `tests/conformance.rs` — Conformance, static-check & sandbox security test suites.
- `examples/` — Sample `.clear` programs.
