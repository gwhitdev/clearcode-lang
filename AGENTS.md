# ClearCode Engineering & Safety Rules

Every contributor and AI agent modifying `clearcode-lang` **must** follow these invariants:

1. **Test Sandbox Limits at Default Options**: Never weaken `max_steps`, `max_call_depth`, or `max_bytes` just to make a recursion or allocation test pass. Every sandbox invariant (call depth, byte budget, step budget, cycle safety, blocked properties, capability-gated I/O) must be tested under `EvalOptions::default()`.
2. **No Silent Catch-Alls**: Never use `_ => Ok(Value::None)` as a fallback in VM property/method dispatch or parser branches. Unknown properties on built-in types (`String`, `List`), unimplemented stdlib methods, unclosed comments/strings, and invalid syntax must fail loudly with a clear error.
3. **No Unchecked Numeric Casts**: Never cast `f64 as usize` directly for indexing or slicing. Always validate `is_finite()`, non-negativity, and integer bounds explicitly.
4. **Preserve Significant Newlines**: Never discard `\n` in the lexer. Statement termination by newline is a core language rule (`SPEC.md §1.5`).
5. **Reserve All Spec Keywords Up Front**: Every keyword listed in `SPEC.md §2.3` must be reserved in the lexer immediately — never defer keyword reservation until a feature is implemented.
6. **Verify JavaScript-Compatible Semantics Explicitly**: ClearCode follows JavaScript's number and string rules (`SPEC.md §8`) because its values cross into JavaScript in the browser. There is no JavaScript implementation to compare against, so never assume Rust `std` matches JS: any new math, string, or coercion builtin must define its exact edge cases in `SPEC.md §8` and include conformance cases in `conformance/tests.json`.
7. **Drive Tests From `conformance/tests.json`**: Never copy conformance cases by hand into Rust test files. Every language feature or bug fix must add both a happy-path case and an adversarial/error-path test in the same PR.
8. **Zero Warnings & Release Parity**: Both `cargo test` and `cargo test --release` must pass with zero compiler warnings before pushing.
9. **Stay WebAssembly-Compatible**: The library is the only ClearCode implementation and must run as WebAssembly (`SPEC.md §9.6`). No threads, filesystem, process or environment access outside the CLI (`src/main.rs`), and no dependency that does not build for `wasm32-unknown-unknown`. Run the test suite on `wasm32-wasip1` before pushing (see README).
