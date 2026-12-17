# ClearCode — Language Roadmap

## v0.1 — Specification & Conformance Suite (Complete)
- [x] Author [SPEC.md](./SPEC.md) aligned 100% with [ClearUI SYNTAX.md](https://github.com/gwhitdev/clearui/blob/main/SYNTAX.md)
- [x] Language-agnostic `conformance/tests.json` suite

## v0.2 — Native Rust Core (`clearcode`) & Binary IR (In Progress)
- [x] Zero-dependency Rust lexer, AST, parser, sandboxed VM (bounded step budget, strict equality, prototype-safe, `{expr}` interpolation, `match`, `for ... in`, lambdas, portable stdlib), and native `clearcode` CLI
- [x] 10/10 conformance & sandbox security tests passing in Rust (`cargo test`)
- [ ] Compact binary bytecode format (`.clear.bin`) for sub-2ms network loading in ClearView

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
