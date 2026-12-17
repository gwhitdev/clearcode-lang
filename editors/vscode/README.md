# ClearCode for VS Code

Language support for [ClearCode](https://github.com/gwhitdev/clearcode-lang) (`.clear` files).

## Features

- Syntax highlighting, including code inside `"{interpolation}"`.
- Errors and warnings as you type: syntax errors, unknown names (typos such as `prnt`), names used before they are declared, and assignments to undeclared variables.
- Hover: declarations, and the documentation and an example for every built-in function and String / List method.
- Go to definition, find all references, and highlighting of a name's other uses.
- Rename (object shorthand `{ name }` keeps its key).
- Outline of functions and variables.
- Format Document (indentation, trailing whitespace and blank lines; the code is otherwise left as written).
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

Set `clearcode.server.path` to `target/release/clearcode-lsp`, or put it on your `PATH`.

## Development

```bash
npm install
npm test                   # compile the extension and run the grammar tests
npm run package            # universal .vsix without a server: uses clearcode.server.path or PATH
npm run package:platform   # .vsix for this machine's platform, with the server bundled
npm run package:platform -- aarch64-apple-darwin   # cross-compile for another platform
```

A bundled server runs only on its own platform, so it goes only into a platform-specific package (`vsce package --target`). Publish one per platform: Linux x64 / arm64, macOS x64 / arm64 and Windows x64 / arm64.

`npm run test:integration` downloads VS Code and runs the extension in it against `test/fixture/` (CI does this on every pull request; set `CLEARCODE_LSP_PATH` to the server to test).

The grammar tests in `test/syntax.test.clear` are generated: edit `test/generate.py` and run `python3 test/generate.py`.

## Releasing

Push a tag `vscode-v<version>` that matches `version` in package.json. The release workflow packages the extension for every platform and publishes it to the VS Code Marketplace and Open VSX, if the repository has the `VSCE_PAT` and `OVSX_PAT` secrets. The publisher in package.json (`gwhitdev`) must match your Marketplace publisher ID.

## Settings

| Setting | Default | Meaning |
| :--- | :--- | :--- |
| `clearcode.server.path` | empty | Path to `clearcode-lsp`. |
| `clearcode.trace.server` | `off` | Log the messages between VS Code and the server in the Output panel. |

Command: **ClearCode: Restart Language Server**.
