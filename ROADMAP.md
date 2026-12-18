# ClearCode — Language Roadmap

## v0.1 — Specification & Conformance Suite (Complete)
- [x] Author [SPEC.md](./SPEC.md) aligned 100% with [ClearUI SYNTAX.md](https://github.com/gwhitdev/clearui/blob/main/SYNTAX.md)
- [x] Language-agnostic `conformance/tests.json` suite

## v0.2 — Native Rust Core (`clearcode`) & Binary IR (In Progress)
- [x] Zero-dependency Rust lexer, AST, parser, sandboxed VM (bounded step budget, strict equality, prototype-safe, `{expr}` interpolation, `match`, `for ... in`, lambdas, portable stdlib), and native `clearcode` CLI
- [x] 10/10 conformance & sandbox security tests passing in Rust (`cargo test`)
- [ ] Compact binary bytecode format (`.clear.bin`) for sub-2ms network loading in ClearView

## v0.3 — WebAssembly Build & ClearUI Integration
One Rust VM everywhere: native in ClearView and the CLI, WebAssembly in the browser. No JavaScript VM and no compiler to JavaScript.
- [x] Library builds for `wasm32-unknown-unknown`; full test suite passes on `wasm32-wasip1` within the default 1 MiB WASM stack
- [ ] Browser bindings: a small JS bridge that passes events into the WASM VM and returns results and errors
- [ ] Host capabilities for `load` / `stream` / `action` I/O, supplied by the bridge in the browser and by ClearView natively
- [ ] Replace the regex/token rewriter in `gwhitdev/clearui` with calls into the WASM VM
- [ ] Run the WASM test suite in CI

## v0.4 — Static Analyzer & Editor Tooling (LSP)
- [x] Source spans on the AST, structured syntax errors, and parser error recovery
- [x] Static analysis: scopes, references, and warnings for unknown names, use before declaration and undeclared assignment (`clearcode check`, `--json`)
- [x] Language server `clearcode-lsp`: diagnostics, hover, go to definition, references, highlights, outline, rename, completion, signature help
- [x] VS Code extension in `editors/vscode/` (also for VS Code forks such as Antigravity): grammar, language configuration, snippets, language client
- [x] CI (`.github/workflows/ci.yml`): Rust tests, clippy, WebAssembly tests, grammar tests, the extension running in VS Code, and one package per platform (Linux x64 / arm64, macOS arm64 / x64, Windows x64)
- [x] Release workflow (`.github/workflows/release-extension.yml`): tag `vscode-v<version>` to package and publish
- [ ] Publish the extension: add the `VSCE_PAT` and `OVSX_PAT` repository secrets and push the first `vscode-v0.1.0` tag
- [x] Formatter: `clearcode fmt`, `fmt --check`, and document formatting in the language server (indentation, trailing whitespace, blank lines)
- [ ] Optional gradual type annotations & static type checking (`let x: number = 1`)

## v1.0 — ClearView Native Runtime Parity
- [ ] Embed `clearcode-vm` directly inside [ClearView](https://github.com/gwhitdev/clearview) with zero JS dependency
- [ ] Stable v1.0 specification & backward-compatibility guarantee
