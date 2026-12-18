// VS Code client for the ClearCode language server (`clearcode-lsp`).
import * as fs from "fs";
import * as path from "path";
import { commands, ExtensionContext, window, workspace } from "vscode";
import { LanguageClient, LanguageClientOptions, ServerOptions, TransportKind } from "vscode-languageclient/node";

let client: LanguageClient | undefined;
/** Starts and stops run one after another, so two quick restarts cannot leave two servers running. */
let queue: Promise<void> = Promise.resolve();

function enqueue(step: () => Promise<void>): Promise<void> {
  queue = queue.then(step, step);
  return queue;
}

export async function activate(context: ExtensionContext): Promise<void> {
  const restart = () => enqueue(async () => {
    await stop();
    await start(context);
  });
  context.subscriptions.push(
    commands.registerCommand("clearcode.restartServer", restart),
    workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("clearcode.server.path")) {
        return restart();
      }
    }),
  );
  await enqueue(() => start(context));
}

export function deactivate(): Thenable<void> {
  return enqueue(stop);
}

async function start(context: ExtensionContext): Promise<void> {
  const command = serverCommand(context);
  const serverOptions: ServerOptions = { command, transport: TransportKind.stdio };
  const clientOptions: LanguageClientOptions = {
    documentSelector: [
      { scheme: "file", language: "clearcode" },
      { scheme: "untitled", language: "clearcode" },
    ],
  };
  client = new LanguageClient("clearcode", "ClearCode", serverOptions, clientOptions);
  try {
    await client.start();
  } catch (err) {
    client = undefined;
    const choice = await window.showErrorMessage(
      `ClearCode: could not start the language server "${command}". ` +
        `Build it with "cargo build --release -p clearcode-lsp" and set "clearcode.server.path", ` +
        `or put clearcode-lsp on your PATH. (${String(err)})`,
      "Open Settings",
    );
    if (choice === "Open Settings") {
      await commands.executeCommand("workbench.action.openSettings", "clearcode.server.path");
    }
  }
}

async function stop(): Promise<void> {
  const c = client;
  client = undefined;
  if (c) {
    await c.stop();
  }
}

/** The setting, else the binary bundled in `server/`, else `clearcode-lsp` on PATH. */
function serverCommand(context: ExtensionContext): string {
  const configured = workspace.getConfiguration("clearcode").get<string>("server.path");
  if (configured) {
    return configured;
  }
  const exe = process.platform === "win32" ? "clearcode-lsp.exe" : "clearcode-lsp";
  const bundled = context.asAbsolutePath(path.join("server", exe));
  return fs.existsSync(bundled) ? bundled : exe;
}
