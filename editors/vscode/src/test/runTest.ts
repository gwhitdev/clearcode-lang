// Downloads VS Code, starts it with this extension and runs the suite in
// src/test/suite. Set CLEARCODE_LSP_PATH to the server to test (CI builds it
// first); the default is the workspace's debug build.
import * as path from "path";
import { runTests } from "@vscode/test-electron";

async function main(): Promise<void> {
  const extensionDevelopmentPath = path.resolve(__dirname, "../..");
  const extensionTestsPath = path.resolve(__dirname, "./suite/index");
  const fixture = path.resolve(extensionDevelopmentPath, "test/fixture");
  const server =
    process.env.CLEARCODE_LSP_PATH ??
    path.resolve(extensionDevelopmentPath, "../../target/debug/clearcode-lsp" + (process.platform === "win32" ? ".exe" : ""));
  await runTests({
    extensionDevelopmentPath,
    extensionTestsPath,
    launchArgs: [fixture, "--disable-extensions"],
    extensionTestsEnv: { CLEARCODE_LSP_PATH: server },
  });
}

main().catch((err) => {
  console.error("Extension tests failed:", err);
  process.exit(1);
});
