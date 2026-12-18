//! In-process tests: messages go through `Server::handle` as from an editor.

use serde_json::{json, Value};

use crate::server::Server;

const URI: &str = "file:///project/main.clear";

struct Client {
    server: Server,
    next_id: i64,
}

impl Client {
    fn new() -> Self {
        let mut c = Client { server: Server::default(), next_id: 1 };
        let init = c.request("initialize", json!({ "capabilities": {} }));
        assert_eq!(init["result"]["capabilities"]["positionEncoding"], "utf-16");
        c.notify("initialized", json!({}));
        c
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let out = self.server.handle(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        assert_eq!(out.len(), 1, "one response to {method}");
        assert_eq!(out[0]["id"], id);
        out.into_iter().next().unwrap()
    }

    fn notify(&mut self, method: &str, params: Value) -> Vec<Value> {
        self.server.handle(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    fn open(&mut self, text: &str) -> Value {
        let out = self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": URI, "languageId": "clearcode", "version": 1, "text": text } }),
        );
        assert_eq!(out[0]["method"], "textDocument/publishDiagnostics");
        out[0]["params"]["diagnostics"].clone()
    }

    /// A request at the position of the first `|` in `marked` (the text that
    /// was opened, with the marker added).
    fn at(&mut self, method: &str, marked: &str, extra: Value) -> Value {
        let offset = marked.find('|').expect("marker");
        let before = &marked[..offset];
        let line = before.matches('\n').count();
        let col: usize = before.rsplit('\n').next().unwrap().chars().map(char::len_utf16).sum();
        let mut params = json!({ "textDocument": { "uri": URI }, "position": { "line": line, "character": col } });
        if let (Some(p), Some(e)) = (params.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        self.request(method, params)["result"].clone()
    }
}

/// Open `marked` without its `|` marker, then send a request at the marker.
fn ask(marked: &str, method: &str, extra: Value) -> Value {
    let mut c = Client::new();
    c.open(&marked.replacen('|', "", 1));
    c.at(method, marked, extra)
}

fn range(v: &Value) -> (u64, u64, u64, u64) {
    let n = |k: &str, f: &str| v[k][f].as_u64().unwrap();
    (n("start", "line"), n("start", "character"), n("end", "line"), n("end", "character"))
}

#[test]
fn diagnostics_have_utf16_ranges_and_codes() {
    let mut c = Client::new();
    let diags = c.open("let s = \"😀\"\nprnt(s)\nlet x = (1");
    assert_eq!(diags.as_array().unwrap().len(), 2, "{diags:#}");
    let syntax = &diags[0];
    assert_eq!(syntax["severity"], 1);
    assert_eq!(syntax["code"], "syntax");
    assert_eq!(syntax["source"], "clearcode");
    let warning = &diags[1];
    assert_eq!(warning["severity"], 2);
    assert_eq!(warning["message"], "Unknown name 'prnt'");
    assert_eq!(range(&warning["range"]), (1, 0, 1, 4));
    // Fixing the code clears the diagnostics.
    let out = c.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": URI, "version": 2 }, "contentChanges": [{ "text": "let s = 1" }] }),
    );
    assert_eq!(out[0]["params"]["diagnostics"], json!([]));
    assert_eq!(out[0]["params"]["version"], 2);
    let out = c.notify("textDocument/didClose", json!({ "textDocument": { "uri": URI } }));
    assert_eq!(out[0]["params"]["diagnostics"], json!([]));
}

#[test]
fn lifecycle_follows_the_protocol() {
    let mut s = Server::default();
    let early = s.handle(json!({ "jsonrpc": "2.0", "id": 1, "method": "textDocument/hover", "params": {} }));
    assert_eq!(early[0]["error"]["code"], -32002);
    let mut c = Client::new();
    let again = c.request("initialize", json!({ "capabilities": {} }));
    assert_eq!(again["error"]["code"], -32600);
    let unknown = c.request("workspace/symbol", json!({}));
    assert_eq!(unknown["error"]["code"], -32601);
    let bad = c.request("textDocument/hover", json!({ "nonsense": true }));
    assert_eq!(bad["error"]["code"], -32602);
    assert_eq!(c.request("shutdown", Value::Null)["result"], Value::Null);
    assert_eq!(c.request("textDocument/hover", json!({}))["error"]["code"], -32600);
    c.notify("exit", Value::Null);
    assert_eq!(c.server.exit_code(), Some(0));
}

#[test]
fn hover_shows_declarations_builtins_and_members() {
    let v = ask("fn greet(name) { return name }\ng|reet(\"x\")", "textDocument/hover", json!({}));
    assert_eq!(v["contents"]["value"], "```clearcode\nfn greet(name)\n```");
    assert_eq!(range(&v["range"]), (1, 0, 1, 5));
    let v = ask("pri|nt(1)", "textDocument/hover", json!({}));
    let text = v["contents"]["value"].as_str().unwrap();
    assert!(text.starts_with("Built-in function\n\n```clearcode\nprint(...values)\n```"), "{text}");
    let v = ask("[1].sl|ice(1)", "textDocument/hover", json!({}));
    let text = v["contents"]["value"].as_str().unwrap();
    assert!(text.contains("String.slice(start, end?)") && text.contains("List.slice(start, end?)"), "{text}");
    assert_eq!(ask("let x = |1", "textDocument/hover", json!({})), Value::Null);
}

#[test]
fn definition_references_and_highlights() {
    let src = "let total = 1\nfn add(n) { return total + n }\ntotal = add(to|tal)";
    let def = ask(src, "textDocument/definition", json!({}));
    assert_eq!(def["uri"], URI);
    assert_eq!(range(&def["range"]), (0, 4, 0, 9));
    let refs = ask(src, "textDocument/references", json!({ "context": { "includeDeclaration": false } }));
    let lines: Vec<u64> = refs.as_array().unwrap().iter().map(|l| l["range"]["start"]["line"].as_u64().unwrap()).collect();
    assert_eq!(lines, [1, 2, 2]);
    let refs = ask(src, "textDocument/references", json!({ "context": { "includeDeclaration": true } }));
    assert_eq!(refs.as_array().unwrap().len(), 4);
    let hl = ask(src, "textDocument/documentHighlight", json!({}));
    let kinds: Vec<u64> = hl.as_array().unwrap().iter().map(|h| h["kind"].as_u64().unwrap()).collect();
    assert_eq!(kinds, [3, 2, 2, 2]); // write (declaration), then reads
    assert_eq!(ask("pri|nt(1)", "textDocument/definition", json!({})), Value::Null);
}

#[test]
fn outline_lists_functions_and_variables() {
    let mut c = Client::new();
    c.open("let a = 1\nfn f(x) {\n  let inner = 2\n}\nlet g = (p, q) => p\nprint(a)");
    let v = c.request("textDocument/documentSymbol", json!({ "textDocument": { "uri": URI } }))["result"].clone();
    let names: Vec<&str> = v.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["a", "f", "g"]);
    assert_eq!(v[1]["kind"], 12); // function
    assert_eq!(v[1]["detail"], "(x)");
    assert_eq!(v[1]["children"][0]["name"], "inner");
    assert_eq!(v[2]["kind"], 12);
    assert_eq!(v[2]["detail"], "(p, q) =>");
    assert_eq!(range(&v[1]["range"]), (1, 0, 3, 1));
    assert_eq!(range(&v[1]["selectionRange"]), (1, 3, 1, 4));
}

#[test]
fn rename_edits_every_reference_and_keeps_shorthand_keys() {
    let src = "let name = \"x\"\nlet o = { name }\nprint(\"{na|me}!\")";
    let prep = ask(src, "textDocument/prepareRename", json!({}));
    assert_eq!(prep["placeholder"], "name");
    let edit = ask(src, "textDocument/rename", json!({ "newName": "label" }));
    let edits = edit["changes"][URI].as_array().unwrap();
    let mut got: Vec<(u64, u64, String)> = edits
        .iter()
        .map(|e| (e["range"]["start"]["line"].as_u64().unwrap(), e["range"]["start"]["character"].as_u64().unwrap(), e["newText"].as_str().unwrap().to_string()))
        .collect();
    got.sort();
    assert_eq!(got, [(0, 4, "label".into()), (1, 10, "name: label".into()), (2, 8, "label".into())]);

    let mut c = Client::new();
    c.open("let a = 1\na");
    let bad = c.request(
        "textDocument/rename",
        json!({ "textDocument": { "uri": URI }, "position": { "line": 1, "character": 0 }, "newName": "if" }),
    );
    assert_eq!(bad["error"]["code"], -32803, "{bad}");
    let builtin = c.request(
        "textDocument/rename",
        json!({ "textDocument": { "uri": URI }, "position": { "line": 1, "character": 0 }, "newName": "print" }),
    );
    assert!(builtin["error"]["message"].as_str().unwrap().contains("built-in"), "{builtin}");
    assert_eq!(ask("pri|nt(1)", "textDocument/prepareRename", json!({})), Value::Null);
}

#[test]
fn completion_offers_names_keywords_and_members() {
    let v = ask("let alpha = 1\nfn f(beta) {\n  |\n}\nlet gamma = 2", "textDocument/completion", json!({}));
    let labels: Vec<&str> = v.as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap()).collect();
    for want in ["beta", "alpha", "gamma", "f", "print", "let", "match"] {
        assert!(labels.contains(&want), "missing {want} in {labels:?}");
    }
    assert!(!labels.contains(&"live"), "future keywords are not offered");
    let v = ask("let xs = [1]\nxs.|", "textDocument/completion", json!({}));
    let items = v.as_array().unwrap();
    let slice = items.iter().find(|i| i["label"] == "slice").unwrap();
    assert_eq!(slice["detail"], "String.slice(start, end?) | List.slice(start, end?)");
    assert!(items.iter().any(|i| i["label"] == "filter" && i["kind"] == 2));
    assert!(items.iter().any(|i| i["label"] == "length" && i["kind"] == 10));
    assert_eq!(ask("let s = \"te|", "textDocument/completion", json!({})), Value::Null);
}

#[test]
fn signature_help_while_typing_a_call() {
    let v = ask("fn greet(name, greeting) { return name }\ngreet(\"a\", |", "textDocument/signatureHelp", json!({}));
    assert_eq!(v["signatures"][0]["label"], "greet(name, greeting)");
    assert_eq!(v["activeParameter"], 1);
    let v = ask("\"a,b\".split(|", "textDocument/signatureHelp", json!({}));
    assert_eq!(v["signatures"][0]["label"], "String.split(sep)");
    let v = ask("print(1, 2, 3|", "textDocument/signatureHelp", json!({}));
    assert_eq!(v["signatures"][0]["label"], "print(...values)");
    assert_eq!(v["activeParameter"], 0, "rest parameter stays active");
    let v = ask("let f = (a, b) => a\nf(1, |)", "textDocument/signatureHelp", json!({}));
    assert_eq!(v["signatures"][0]["label"], "f(a, b)");
    assert_eq!(v["activeParameter"], 1);
    assert_eq!(ask("unknownFn(|", "textDocument/signatureHelp", json!({})), Value::Null);
}

#[test]
fn formatting_replaces_the_document_with_the_indent_asked_for() {
    let mut c = Client::new();
    c.open("if true {\nprint(1)\n}");
    let opts = json!({ "textDocument": { "uri": URI }, "options": { "tabSize": 4, "insertSpaces": true } });
    let edits = c.request("textDocument/formatting", opts.clone())["result"].clone();
    assert_eq!(edits[0]["newText"], "if true {\n    print(1)\n}\n");
    assert_eq!(range(&edits[0]["range"]), (0, 0, 2, 1));
    c.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": URI, "version": 2 }, "contentChanges": [{ "text": "let x = (1" }] }),
    );
    assert_eq!(c.request("textDocument/formatting", opts)["result"], Value::Null, "broken code is not formatted");
}

