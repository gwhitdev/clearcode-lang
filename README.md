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

Requires Rust (`cargo`) — **zero external crates**, compiles in ~3 seconds.

```bash
# Run the full ClearCode conformance & sandbox test suite
cargo test

# Run a ClearCode program natively
cargo run -- run examples/hello.clear

# Check syntax and names without running (add --json for machine-readable output)
cargo run -- check examples/hello.clear
cargo run -- check --json examples/hello.clear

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

## Repository Contents

- [**SPEC.md**](./SPEC.md) — Canonical ClearCode Language Specification (grammar, types, `shape`, reactive primitives, portable stdlib, sandbox guarantees).
- [**ROADMAP.md**](./ROADMAP.md) — Phased roadmap: native Rust VM -> WebAssembly build & ClearUI integration -> tooling -> ClearView integration.
- `src/` — Zero-dependency Rust **Lexer** (`lexer.rs`), **AST** (`ast.rs`), **Parser** (`parser.rs`), **Sandboxed VM** (`vm.rs`), and **CLI** (`main.rs`).
- `conformance/tests.json` & `tests/conformance.rs` — Conformance & sandbox security test suite.
- `examples/` — Sample `.clear` programs.
