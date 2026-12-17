# ClearCode — Language Roadmap

## v0.1 — Specification & Reference VM (Current)
- [x] Author [SPEC.md](./SPEC.md) aligned 100% with [ClearUI SYNTAX.md](https://github.com/gwhitdev/clearui/blob/main/SYNTAX.md)
- [x] Zero-dependency reference Lexer, Parser, and Sandboxed VM (step-budget enforced, strict equality, prototype-safe, `{expr}` string interpolation, `and`/`or`/`not`, `match`, `for ... in`, lambdas, portable stdlib)
- [x] Language-agnostic `conformance/tests.json` suite
- [x] `clearcode` CLI (`run`, `ast`, `check`)

## v0.2 — Native Rust Core (`clearcode-rs`) & Binary IR (`.clear.bin`)
- [ ] Rust crate workspace (`clearcode-parser`, `clearcode-ir`, `clearcode-vm`)
- [ ] Compact binary bytecode format (`.clear.bin`) for sub-2ms network loading in ClearView
- [ ] Pass 100% of `conformance/tests.json` identically in both Node reference VM and Rust VM

## v0.3 — Compiler Backends (JS, WASM, & ClearUI Integration)
- [ ] Emit optimized JS from ClearCode AST (replacing regex/token rewriter in `gwhitdev/clearui`)
- [ ] Compile pure `auto` / `shape` / `fn` blocks to WebAssembly (`.wasm`)
- [ ] Unified `clearcode` + `clearui` single-pass compiler pipeline

## v0.4 — Static Analyzer & Editor Tooling (LSP)
- [ ] Optional gradual type annotations & static type checking (`let x: number = 1`)
- [ ] Language Server Protocol (LSP) for VS Code / Antigravity (syntax highlighting, autocomplete, hover docs, inline diagnostics)

## v1.0 — ClearView Native Runtime Parity
- [ ] Embed `clearcode-vm` directly inside [ClearView](https://github.com/gwhitdev/clearview) with zero JS dependency
- [ ] Stable v1.0 specification & backward-compatibility guarantee
