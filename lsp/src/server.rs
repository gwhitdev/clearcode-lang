//! Server state and message dispatch. `Server::handle` takes one incoming
//! JSON-RPC message and returns the messages to send, so it can be tested
//! without a process or pipes.

use std::collections::HashMap;

use clearcode::analysis::Analysis;
use clearcode::analyze;
use lsp_types::*;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::features::{self, Failure};

/// JSON-RPC error codes used here.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const SERVER_NOT_INITIALIZED: i64 = -32002;
const REQUEST_FAILED: i64 = -32803;

/// An open document and its analysis.
pub struct Document {
    pub uri: Uri,
    pub analysis: Analysis,
}

#[derive(Default)]
pub struct Server {
    initialized: bool,
    shutdown: bool,
    exit_code: Option<i32>,
    docs: HashMap<String, Document>,
}

pub fn parse_error(detail: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": null, "error": { "code": PARSE_ERROR, "message": format!("Parse error: {detail}") } })
}

fn response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn notification(method: &str, params: impl serde::Serialize) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

fn params<T: DeserializeOwned>(msg: &Value) -> Result<T, String> {
    serde_json::from_value(msg.get("params").cloned().unwrap_or(Value::Null)).map_err(|e| e.to_string())
}

pub fn capabilities() -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(PositionEncodingKind::UTF16),
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        ..features::capabilities()
    }
}

impl Server {
    /// `Some(code)` once the client has sent `exit`.
    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }

    pub fn shutdown_requested(&self) -> bool {
        self.shutdown
    }

    pub fn document(&self, uri: &str) -> Option<&Document> {
        self.docs.get(uri)
    }

    pub fn handle(&mut self, msg: Value) -> Vec<Value> {
        let method = msg.get("method").and_then(Value::as_str).map(str::to_string);
        let id = msg.get("id").cloned();
        match (id, method) {
            (Some(id), Some(method)) => vec![self.request(id, &method, &msg)],
            (None, Some(method)) => self.notification(&method, &msg),
            // A response to a request we never send, or garbage: ignore it.
            _ => Vec::new(),
        }
    }

    fn request(&mut self, id: Value, method: &str, msg: &Value) -> Value {
        if method == "initialize" {
            if self.initialized {
                return error(id, INVALID_REQUEST, "The server is already initialized");
            }
            self.initialized = true;
            let result = InitializeResult {
                capabilities: capabilities(),
                server_info: Some(ServerInfo {
                    name: "clearcode-lsp".into(),
                    version: Some(env!("CARGO_PKG_VERSION").into()),
                }),
            };
            return response(id, serde_json::to_value(result).unwrap());
        }
        if !self.initialized {
            return error(id, SERVER_NOT_INITIALIZED, "The server is not initialized");
        }
        if self.shutdown {
            return error(id, INVALID_REQUEST, "The server is shutting down");
        }
        if method == "shutdown" {
            self.shutdown = true;
            return response(id, Value::Null);
        }
        match features::request(self, method, msg) {
            Some(Ok(result)) => response(id, result),
            Some(Err(Failure::InvalidParams(detail))) => error(id, INVALID_PARAMS, &format!("Invalid params: {detail}")),
            Some(Err(Failure::RequestFailed(detail))) => error(id, REQUEST_FAILED, &detail),
            None => error(id, METHOD_NOT_FOUND, &format!("Method not found: {method}")),
        }
    }

    fn notification(&mut self, method: &str, msg: &Value) -> Vec<Value> {
        if method == "exit" {
            self.exit_code = Some(if self.shutdown { 0 } else { 1 });
            return Vec::new();
        }
        if !self.initialized {
            return Vec::new();
        }
        match method {
            "textDocument/didOpen" => match params::<DidOpenTextDocumentParams>(msg) {
                Ok(p) => self.update(p.text_document.uri, p.text_document.version, p.text_document.text),
                Err(e) => log(&format!("bad didOpen: {e}")),
            },
            "textDocument/didChange" => match params::<DidChangeTextDocumentParams>(msg) {
                // Full sync: the last change holds the whole text.
                Ok(mut p) => match p.content_changes.pop() {
                    Some(change) => self.update(p.text_document.uri, p.text_document.version, change.text),
                    None => Vec::new(),
                },
                Err(e) => log(&format!("bad didChange: {e}")),
            },
            "textDocument/didClose" => match params::<DidCloseTextDocumentParams>(msg) {
                Ok(p) => {
                    self.docs.remove(p.text_document.uri.as_str());
                    // Clear the document's diagnostics.
                    vec![notification(
                        "textDocument/publishDiagnostics",
                        PublishDiagnosticsParams { uri: p.text_document.uri, diagnostics: Vec::new(), version: None },
                    )]
                }
                Err(e) => log(&format!("bad didClose: {e}")),
            },
            // `initialized`, `$/cancelRequest`, `$/setTrace`, settings changes...
            _ => Vec::new(),
        }
    }

    /// Analyse a new version of a document and publish its diagnostics.
    fn update(&mut self, uri: Uri, version: i32, text: String) -> Vec<Value> {
        let analysis = analyze(&text);
        let diagnostics = features::diagnostics(&analysis);
        let key = uri.as_str().to_string();
        self.docs.insert(key, Document { uri: uri.clone(), analysis });
        vec![notification(
            "textDocument/publishDiagnostics",
            PublishDiagnosticsParams { uri, diagnostics, version: Some(version) },
        )]
    }
}

/// Log a problem to the client's output panel.
fn log(message: &str) -> Vec<Value> {
    vec![notification(
        "window/logMessage",
        LogMessageParams { typ: MessageType::WARNING, message: format!("clearcode-lsp: {message}") },
    )]
}
