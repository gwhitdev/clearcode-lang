// Runs inside VS Code: opens a .clear file and uses the editor's own
// commands, so these tests cover the extension, the client and the server.
import * as assert from "assert";
import * as path from "path";
import * as vscode from "vscode";

const fixture = path.resolve(__dirname, "../../../test/fixture/sample.clear");

async function until<T>(what: string, get: () => T | undefined | Promise<T | undefined>, ms = 30_000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const value = await get();
    if (value !== undefined) {
      return value;
    }
    if (Date.now() > end) {
      throw new Error(`Timed out waiting for ${what}`);
    }
    await new Promise((r) => setTimeout(r, 200));
  }
}

function positionOf(doc: vscode.TextDocument, text: string, nth = 0): vscode.Position {
  let at = -1;
  for (let i = 0; i <= nth; i++) {
    at = doc.getText().indexOf(text, at + 1);
  }
  assert.ok(at >= 0, `"${text}" not in the fixture`);
  return doc.positionAt(at);
}

suite("ClearCode extension", () => {
  let doc: vscode.TextDocument;

  suiteSetup(async () => {
    const server = process.env.CLEARCODE_LSP_PATH;
    assert.ok(server, "CLEARCODE_LSP_PATH must name the server binary");
    await vscode.workspace.getConfiguration("clearcode").update("server.path", server, vscode.ConfigurationTarget.Global);
    doc = await vscode.workspace.openTextDocument(fixture);
    await vscode.window.showTextDocument(doc);
    assert.strictEqual(doc.languageId, "clearcode");
  });

  test("diagnostics come from the server", async () => {
    const diags = await until("diagnostics", () => {
      const d = vscode.languages.getDiagnostics(doc.uri);
      return d.length > 0 ? d : undefined;
    });
    assert.deepStrictEqual(diags.map((d) => d.message), ["Unknown name 'prnt'"]);
    assert.strictEqual(diags[0].severity, vscode.DiagnosticSeverity.Warning);
  });

  test("hover shows a declaration", async () => {
    const hovers = await until("hover", async () => {
      const h = await vscode.commands.executeCommand<vscode.Hover[]>("vscode.executeHoverProvider", doc.uri, positionOf(doc, "greet", 1));
      return h.length > 0 ? h : undefined;
    });
    const text = (hovers[0].contents[0] as vscode.MarkdownString).value;
    assert.ok(text.includes("fn greet(name)"), text);
  });

  test("go to definition", async () => {
    const defs = await vscode.commands.executeCommand<vscode.Location[]>("vscode.executeDefinitionProvider", doc.uri, positionOf(doc, "greet", 1));
    assert.strictEqual(defs.length, 1);
    assert.deepStrictEqual(defs[0].range.start, positionOf(doc, "greet", 0));
  });

  test("completion offers methods after a dot", async () => {
    const list = await vscode.commands.executeCommand<vscode.CompletionList>(
      "vscode.executeCompletionItemProvider",
      doc.uri,
      positionOf(doc, "upper"), // just after the `.` inside "{name.upper()}"
      ".",
    );
    const labels = list.items.map((i) => (typeof i.label === "string" ? i.label : i.label.label));
    assert.ok(labels.includes("upper") && labels.includes("split"), labels.join(", "));
  });

  test("rename edits every use", async () => {
    const edit = await vscode.commands.executeCommand<vscode.WorkspaceEdit>("vscode.executeDocumentRenameProvider", doc.uri, positionOf(doc, "name"), "who");
    // The parameter and its use inside the string.
    assert.strictEqual(edit.get(doc.uri).length, 2);
  });

  test("format document", async () => {
    const edits = await vscode.commands.executeCommand<vscode.TextEdit[]>("vscode.executeFormatDocumentProvider", doc.uri, {
      tabSize: 2,
      insertSpaces: true,
    });
    // VS Code turns the server's whole-document edit into minimal edits:
    // apply them and compare the result.
    const apply = new vscode.WorkspaceEdit();
    apply.set(doc.uri, edits);
    assert.ok(await vscode.workspace.applyEdit(apply));
    assert.strictEqual(
      doc.getText(),
      'fn greet(name) {\n  return "Hello, {name.upper()}!"\n}\nlet message = greet("world")\nprnt(message)\n',
    );
  });
});
