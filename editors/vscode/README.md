# ClearCode for VS Code

Language support for [ClearCode](https://github.com/gwhitdev/clearcode-lang) (`.clear` files).

## Features

- Syntax highlighting, including code inside `"{interpolation}"`.
- Errors and warnings as you type: syntax errors, unknown names (typos such as `prnt`), names used before they are declared, and assignments to undeclared variables.
- Hover: declarations, and the documentation and an example for every built-in function and String / List method.
- Go to definition, find all references, and highlighting of a name's other uses.
- Rename (object shorthand `{ name }` keeps its key).
- Outline of functions and variables.
- Completion of names in scope, keywords, and methods after `.`.
- Signature help while you type a call.
- Comment toggling, bracket matching, auto-closing quotes, indentation, and snippets.

## The language server

The editor features come from `clearcode-lsp`. The extension looks for it in this order:

1. The `clearcode.server.path` setting.
2. A copy bundled in the extension's `server/` folder.
3. `clearcode-lsp` on your `PATH`.

To build it from the repository:

```bash
cargo build --release -p clearcode-lsp
```

Set `clearcode.server.path` to `target/release/clearcode-lsp`, or run `scripts/build-server.sh` to copy it into `server/` before packaging.

## Development

```bash
npm install
npm test          # compile the extension and run the grammar tests
npm run package   # build a .vsix (run scripts/build-server.sh first to bundle the server)
```

The grammar tests in `test/syntax.test.clear` are generated: edit `test/generate.py` and run `python3 test/generate.py`.

## Settings

| Setting | Default | Meaning |
| :--- | :--- | :--- |
| `clearcode.server.path` | empty | Path to `clearcode-lsp`. |
| `clearcode.trace.server` | `off` | Log the messages between VS Code and the server in the Output panel. |

Command: **ClearCode: Restart Language Server**.
