# ClearCode

**ClearCode** (`.clear`) is a plain-English, sandboxed, reactive programming language written in **pure Rust (zero external dependencies, zero Node.js)**, designed to power [ClearUI](https://github.com/gwhitdev/clearui) apps and the JS-free [ClearView](https://github.com/gwhitdev/clearview) browser.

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

# Validate syntax or inspect the parsed AST
cargo run -- check examples/hello.clear
cargo run -- ast examples/hello.clear
```

## Repository Contents

- [**SPEC.md**](./SPEC.md) — Canonical ClearCode Language Specification (grammar, types, `shape`, reactive primitives, portable stdlib, sandbox guarantees).
- [**ROADMAP.md**](./ROADMAP.md) — Phased roadmap from v0.2 Native Rust VM -> Binary IR (`.clear.bin`) -> WASM -> ClearView integration.
- `src/` — Zero-dependency Rust **Lexer** (`lexer.rs`), **AST** (`ast.rs`), **Parser** (`parser.rs`), **Sandboxed VM** (`vm.rs`), and **CLI** (`main.rs`).
- `conformance/tests.json` & `tests/conformance.rs` — Conformance & sandbox security test suite.
- `examples/` — Sample `.clear` programs.
