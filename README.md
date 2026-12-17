# ClearCode

**ClearCode** (`.clear`) is a plain-English, sandboxed, reactive programming language designed to power [ClearUI](https://github.com/gwhitdev/clearui) apps and the JS-free [ClearView](https://github.com/gwhitdev/clearview) browser.

ClearCode replaces cryptic syntax and web-dev jargon with one readable, deterministic language that compiles cleanly to **JavaScript**, **ClearCode Binary Bytecode (`.clear.bin`)**, **WebAssembly (WASM)**, and **native Rust**.

## Quick Taste

```clear
// hello.clear — Plain English, zero boilerplate, runs identically in JS, WASM, or ClearView
let tasks = [
  { id: "1", text: "Learn ClearCode", done: true },
  { id: "2", text: "Build a ClearUI app", done: false },
  { id: "3", text: "Run it in ClearView", done: false }
]

fn remaining(list) {
  return list.filter(t => !t.done).length
}

let left = remaining(tasks)
print("You have {left} tasks left to do!")
```

## Quick Start

Requires Node.js 18+ for the zero-dependency reference VM (zero `npm install` needed).

```bash
# Run the ClearCode reference VM & conformance test suite
npm test

# Run a ClearCode program
node bin/clearcode.js run examples/hello.clear

# Inspect the parsed AST as JSON
node bin/clearcode.js ast examples/hello.clear
```

## Repository Contents

- [**SPEC.md**](./SPEC.md) — Canonical ClearCode Language Specification (grammar, types, `shape`, reactive primitives, portable stdlib, sandbox guarantees).
- [**ROADMAP.md**](./ROADMAP.md) — Phased roadmap from v0.1 Reference VM -> Rust Core & Binary IR -> WASM -> ClearView integration.
- `src/` — Zero-dependency reference **Lexer**, **Parser**, and **Sandboxed Expression/Statement VM** (with bounded step limits).
- `bin/clearcode.js` — CLI (`clearcode run`, `clearcode ast`, `clearcode check`).
- `conformance/tests.json` — Language-agnostic conformance test suite (reusable by the future Rust `clearcode-vm` crate to guarantee 100% parity).
- `examples/` — Sample `.clear` programs.
