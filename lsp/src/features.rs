//! Language features: diagnostics, and the requests that the server answers.

use std::collections::HashMap;

use clearcode::analysis::{self, call_context, completion_context, Analysis, Callee, CompletionContext, SymbolKind as Kind};
use clearcode::ast::{ExprKind, Stmt, StmtKind};
use clearcode::lexer::is_keyword;
use clearcode::stdlib::{self, Entry, Receiver};
use lsp_types::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::convert::{offset, range};
use crate::server::{Document, Server};

/// Keywords offered by completion: the ones the language implements.
const KEYWORDS: &[&str] = &[
    "let", "fn", "return", "if", "else", "for", "in", "match", "true", "false", "none", "and", "or", "not",
];

/// The capabilities of the features in this module.
pub fn capabilities() -> ServerCapabilities {
    ServerCapabilities {
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        definition_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        document_highlight_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        document_formatting_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: WorkDoneProgressOptions::default(),
        })),
        completion_provider: Some(CompletionOptions {
            trigger_characters: Some(vec![".".into()]),
            ..CompletionOptions::default()
        }),
        signature_help_provider: Some(SignatureHelpOptions {
            trigger_characters: Some(vec!["(".into(), ",".into()]),
            retrigger_characters: None,
            work_done_progress_options: WorkDoneProgressOptions::default(),
        }),
        ..ServerCapabilities::default()
    }
}

/// Why a request failed.
pub enum Failure {
    /// The params do not match the method (JSON-RPC InvalidParams).
    InvalidParams(String),
    /// The request was understood but cannot be done (LSP RequestFailed),
    /// e.g. renaming to a keyword.
    RequestFailed(String),
}

/// Answer a request. `None` when the method is not supported.
pub fn request(server: &mut Server, method: &str, msg: &Value) -> Option<Result<Value, Failure>> {
    fn parse<P: DeserializeOwned>(msg: &Value) -> Result<P, Failure> {
        serde_json::from_value(msg.get("params").cloned().unwrap_or(Value::Null))
            .map_err(|e| Failure::InvalidParams(e.to_string()))
    }
    fn to_json(v: impl Serialize) -> Result<Value, Failure> {
        serde_json::to_value(v).map_err(|e| Failure::RequestFailed(e.to_string()))
    }
    fn run<P: DeserializeOwned, R: Serialize>(
        server: &Server,
        msg: &Value,
        f: impl FnOnce(&Server, P) -> R,
    ) -> Result<Value, Failure> {
        to_json(f(server, parse(msg)?))
    }
    Some(match method {
        "textDocument/hover" => run(server, msg, |s, p: HoverParams| hover(s, p)),
        "textDocument/definition" => run(server, msg, |s, p: GotoDefinitionParams| definition(s, p)),
        "textDocument/references" => run(server, msg, |s, p: ReferenceParams| references(s, p)),
        "textDocument/documentHighlight" => run(server, msg, |s, p: DocumentHighlightParams| highlights(s, p)),
        "textDocument/documentSymbol" => run(server, msg, |s, p: DocumentSymbolParams| document_symbols(s, p)),
        "textDocument/prepareRename" => run(server, msg, |s, p: TextDocumentPositionParams| prepare_rename(s, p)),
        "textDocument/rename" => {
            // An invalid new name is an error, not an empty edit.
            parse(msg).and_then(|p| rename(server, p).map_err(Failure::RequestFailed)).and_then(to_json)
        }
        "textDocument/completion" => run(server, msg, |s, p: CompletionParams| completion(s, p)),
        "textDocument/formatting" => run(server, msg, |s, p: DocumentFormattingParams| formatting(s, p)),
        "textDocument/signatureHelp" => run(server, msg, |s, p: SignatureHelpParams| signature_help(s, p)),
        _ => return None,
    })
}

pub fn diagnostics(a: &Analysis) -> Vec<Diagnostic> {
    a.diagnostics
        .iter()
        .map(|d| Diagnostic {
            range: range(&a.index, d.span),
            severity: Some(match d.severity {
                analysis::Severity::Error => DiagnosticSeverity::ERROR,
                analysis::Severity::Warning => DiagnosticSeverity::WARNING,
            }),
            code: Some(NumberOrString::String(d.code.to_string())),
            source: Some("clearcode".into()),
            message: d.message.clone(),
            ..Diagnostic::default()
        })
        .collect()
}

/// The document and byte offset of a position, if the document is open.
fn locate<'a>(server: &'a Server, doc: &TextDocumentIdentifier, pos: Position) -> Option<(&'a Document, usize)> {
    let d = server.document(doc.uri.as_str())?;
    Some((d, offset(&d.analysis.index, pos)))
}

fn markdown(value: String) -> Hover {
    Hover { contents: HoverContents::Markup(MarkupContent { kind: MarkupKind::Markdown, value }), range: None }
}

fn entry_markdown(prefix: &str, e: &Entry) -> String {
    format!("```clearcode\n{prefix}{}\n```\n{}\n\nExample: `{}` gives `{}`", e.signature, e.doc, e.example.0, e.example.1)
}

/// Members with a name, from String and List.
fn members_named(name: &str) -> Vec<(Receiver, &'static Entry)> {
    [Receiver::String, Receiver::List]
        .into_iter()
        .filter_map(|r| stdlib::member(r, name).map(|e| (r, e)))
        .collect()
}

fn hover(server: &Server, p: HoverParams) -> Option<Hover> {
    let (d, off) = locate(server, &p.text_document_position_params.text_document, p.text_document_position_params.position)?;
    let a = &d.analysis;
    if let Some(sym) = a.symbol_at(off) {
        let s = &a.symbols[sym];
        let mut text = if s.kind == Kind::Builtin {
            stdlib::function(&s.name).map_or_else(|| s.detail.clone(), |e| entry_markdown("", e))
        } else {
            format!("```clearcode\n{}\n```", s.detail)
        };
        if s.kind == Kind::Builtin {
            text.insert_str(0, "Built-in function\n\n");
        }
        let r = a.references.iter().find(|r| r.span.contains(off)).map(|r| range(&a.index, r.span));
        return Some(Hover { range: r, ..markdown(text) });
    }
    let m = a.member_at(off)?;
    let found = members_named(&m.name);
    if found.is_empty() {
        return None;
    }
    let text = found
        .iter()
        .map(|(r, e)| entry_markdown(&format!("{}.", r.name()), e))
        .collect::<Vec<_>>()
        .join("\n\n---\n\n");
    Some(Hover { range: Some(range(&a.index, m.span)), ..markdown(text) })
}

fn definition(server: &Server, p: GotoDefinitionParams) -> Option<GotoDefinitionResponse> {
    let pos = p.text_document_position_params;
    let (d, off) = locate(server, &pos.text_document, pos.position)?;
    let a = &d.analysis;
    let decl = a.symbols[a.symbol_at(off)?].decl?;
    Some(GotoDefinitionResponse::Scalar(Location { uri: d.uri.clone(), range: range(&a.index, decl) }))
}

fn references(server: &Server, p: ReferenceParams) -> Option<Vec<Location>> {
    let pos = p.text_document_position;
    let (d, off) = locate(server, &pos.text_document, pos.position)?;
    let a = &d.analysis;
    let sym = a.symbol_at(off)?;
    Some(
        a.references_to(sym)
            .into_iter()
            .filter(|r| p.context.include_declaration || !r.is_decl)
            .map(|r| Location { uri: d.uri.clone(), range: range(&a.index, r.span) })
            .collect(),
    )
}

fn highlights(server: &Server, p: DocumentHighlightParams) -> Option<Vec<DocumentHighlight>> {
    let pos = p.text_document_position_params;
    let (d, off) = locate(server, &pos.text_document, pos.position)?;
    let a = &d.analysis;
    let sym = a.symbol_at(off)?;
    Some(
        a.references_to(sym)
            .into_iter()
            .map(|r| DocumentHighlight {
                range: range(&a.index, r.span),
                kind: Some(if r.is_decl { DocumentHighlightKind::WRITE } else { DocumentHighlightKind::READ }),
            })
            .collect(),
    )
}

fn document_symbols(server: &Server, p: DocumentSymbolParams) -> Option<DocumentSymbolResponse> {
    let d = server.document(p.text_document.uri.as_str())?;
    Some(DocumentSymbolResponse::Nested(outline(&d.analysis, &d.analysis.program)))
}

/// `fn` and `let` declarations, with the declarations inside function bodies
/// as children.
fn outline(a: &Analysis, stmts: &[Stmt]) -> Vec<DocumentSymbol> {
    let mut out = Vec::new();
    for stmt in stmts {
        let (name, kind, detail, children) = match &stmt.kind {
            StmtKind::FnDecl { name, params, body } => {
                let params: Vec<&str> = params.iter().map(|p| p.text.as_str()).collect();
                (name, SymbolKind::FUNCTION, format!("({})", params.join(", ")), outline(a, &body.stmts))
            }
            StmtKind::LetDecl { name, init } => match &init.kind {
                ExprKind::Lambda { params, .. } => {
                    let params: Vec<&str> = params.iter().map(|p| p.text.as_str()).collect();
                    (name, SymbolKind::FUNCTION, format!("({}) =>", params.join(", ")), Vec::new())
                }
                _ => (name, SymbolKind::VARIABLE, String::new(), Vec::new()),
            },
            _ => continue,
        };
        #[allow(deprecated)] // `deprecated` is a required field of the struct
        out.push(DocumentSymbol {
            name: name.text.clone(),
            detail: (!detail.is_empty()).then_some(detail),
            kind,
            tags: None,
            deprecated: None,
            range: range(&a.index, stmt.span),
            selection_range: range(&a.index, name.span),
            children: (!children.is_empty()).then_some(children),
        });
    }
    out
}

/// The symbol at a position, if it can be renamed (not a built-in).
fn renameable(d: &Document, off: usize) -> Option<(usize, analysis::Reference)> {
    let a = &d.analysis;
    let r = *a.references.iter().find(|r| r.span.contains(off))?;
    (a.symbols[r.symbol].kind != Kind::Builtin).then_some((r.symbol, r))
}

fn prepare_rename(server: &Server, p: TextDocumentPositionParams) -> Option<PrepareRenameResponse> {
    let (d, off) = locate(server, &p.text_document, p.position)?;
    let (sym, r) = renameable(d, off)?;
    Some(PrepareRenameResponse::RangeWithPlaceholder {
        range: range(&d.analysis.index, r.span),
        placeholder: d.analysis.symbols[sym].name.clone(),
    })
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn rename(server: &Server, p: RenameParams) -> Result<Option<WorkspaceEdit>, String> {
    let pos = p.text_document_position;
    let Some((d, off)) = locate(server, &pos.text_document, pos.position) else { return Ok(None) };
    let Some((sym, _)) = renameable(d, off) else { return Ok(None) };
    let new = p.new_name;
    if !is_identifier(&new) || is_keyword(&new) {
        return Err(format!("'{new}' is not a valid name"));
    }
    if stdlib::function(&new).is_some() {
        // `let print = 1` would hide the built-in from every later call.
        return Err(format!("'{new}' is a built-in function; choose another name"));
    }
    let a = &d.analysis;
    let old = &a.symbols[sym].name;
    let edits = a
        .references_to(sym)
        .into_iter()
        .map(|r| TextEdit {
            range: range(&a.index, r.span),
            // `{ name }` is both the key and the value: keep the key.
            new_text: if r.is_shorthand { format!("{old}: {new}") } else { new.clone() },
        })
        .collect();
    Ok(Some(WorkspaceEdit { changes: Some(HashMap::from([(d.uri.clone(), edits)])), ..WorkspaceEdit::default() }))
}

/// One edit that replaces the whole document, or none when it is already
/// formatted. Code with a syntax error is left alone (no edits).
fn formatting(server: &Server, p: DocumentFormattingParams) -> Option<Vec<TextEdit>> {
    let d = server.document(p.text_document.uri.as_str())?;
    let text = d.analysis.index.text();
    let indent = if p.options.insert_spaces { " ".repeat(p.options.tab_size.clamp(1, 16) as usize) } else { "\t".into() };
    let formatted = clearcode::format::format(text, &clearcode::format::FormatOptions { indent }).ok()?;
    if formatted == text {
        return Some(Vec::new());
    }
    let whole = clearcode::ast::Span::new(0, text.len());
    Some(vec![TextEdit { range: range(&d.analysis.index, whole), new_text: formatted }])
}

fn completion(server: &Server, p: CompletionParams) -> Option<CompletionResponse> {
    let pos = p.text_document_position;
    let (d, off) = locate(server, &pos.text_document, pos.position)?;
    let a = &d.analysis;
    let items = match completion_context(a.index.text(), off) {
        CompletionContext::None => return None,
        CompletionContext::Member { .. } => member_items(),
        CompletionContext::Name { .. } => {
            let mut items: Vec<CompletionItem> = a
                .visible_at(off)
                .into_iter()
                .map(|sym| {
                    let s = &a.symbols[sym];
                    let (kind, doc) = match s.kind {
                        Kind::Builtin => (CompletionItemKind::FUNCTION, stdlib::function(&s.name).map(|e| e.doc)),
                        Kind::Function => (CompletionItemKind::FUNCTION, None),
                        Kind::Variable if s.params.is_some() => (CompletionItemKind::FUNCTION, None),
                        Kind::Variable => (CompletionItemKind::VARIABLE, None),
                        Kind::Parameter | Kind::LoopVariable => (CompletionItemKind::VARIABLE, None),
                    };
                    CompletionItem {
                        label: s.name.clone(),
                        kind: Some(kind),
                        detail: Some(s.detail.clone()),
                        documentation: doc.map(|d| Documentation::String(d.into())),
                        ..CompletionItem::default()
                    }
                })
                .collect();
            items.extend(KEYWORDS.iter().map(|k| CompletionItem {
                label: (*k).into(),
                kind: Some(CompletionItemKind::KEYWORD),
                ..CompletionItem::default()
            }));
            items
        }
    };
    Some(CompletionResponse::Array(items))
}

/// String and List members. A member of both (`length`, `slice`,
/// `includes`) is offered once, with both descriptions.
fn member_items() -> Vec<CompletionItem> {
    let mut items: Vec<CompletionItem> = Vec::new();
    for receiver in [Receiver::String, Receiver::List] {
        for e in stdlib::members(receiver) {
            if items.iter().any(|i| i.label == e.name) {
                continue;
            }
            let all = members_named(e.name);
            let detail = all.iter().map(|(r, e)| format!("{}.{}", r.name(), e.signature)).collect::<Vec<_>>().join(" | ");
            let doc = all.iter().map(|(r, e)| format!("{}: {}", r.name(), e.doc)).collect::<Vec<_>>().join("\n\n");
            items.push(CompletionItem {
                label: e.name.into(),
                kind: Some(if e.is_property { CompletionItemKind::PROPERTY } else { CompletionItemKind::METHOD }),
                detail: Some(detail),
                documentation: Some(Documentation::String(doc)),
                ..CompletionItem::default()
            });
        }
    }
    items
}

fn signature(label: String, params: &[String], doc: Option<&str>) -> SignatureInformation {
    SignatureInformation {
        label,
        documentation: doc.map(|d| Documentation::String(d.into())),
        parameters: Some(
            params.iter().map(|p| ParameterInformation { label: ParameterLabel::Simple(p.clone()), documentation: None }).collect(),
        ),
        active_parameter: None,
    }
}

fn signature_help(server: &Server, p: SignatureHelpParams) -> Option<SignatureHelp> {
    let pos = p.text_document_position_params;
    let (d, off) = locate(server, &pos.text_document, pos.position)?;
    let a = &d.analysis;
    let (callee, arg) = call_context(a.index.text(), off)?;
    let to_strings = |ps: &[&str]| ps.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let signatures: Vec<SignatureInformation> = match callee {
        Callee::Function { name, .. } => {
            let sym = a.visible_at(off).into_iter().find(|&s| a.symbols[s].name == name)?;
            let s = &a.symbols[sym];
            if s.kind == Kind::Builtin {
                let e = stdlib::function(&name)?;
                vec![signature(e.signature.into(), &to_strings(e.params), Some(e.doc))]
            } else {
                let params = s.params.clone()?;
                vec![signature(format!("{name}({})", params.join(", ")), &params, None)]
            }
        }
        Callee::Method { name } => members_named(&name)
            .into_iter()
            .filter(|(_, e)| !e.is_property)
            .map(|(r, e)| signature(format!("{}.{}", r.name(), e.signature), &to_strings(e.params), Some(e.doc)))
            .collect(),
    };
    if signatures.is_empty() {
        return None;
    }
    // A rest parameter (`...values`) takes every later argument.
    let active = |sig: &SignatureInformation| {
        let n = sig.parameters.as_ref().map_or(0, Vec::len);
        let rest = sig
            .parameters
            .as_ref()
            .and_then(|ps| ps.last())
            .is_some_and(|p| matches!(&p.label, ParameterLabel::Simple(l) if l.starts_with("...")));
        if rest { arg.min(n.saturating_sub(1)) } else { arg }
    };
    let active_parameter = signatures.first().map(|s| active(s) as u32);
    Some(SignatureHelp { signatures, active_signature: Some(0), active_parameter })
}
