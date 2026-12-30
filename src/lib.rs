//! Goctl plugin for OpenIDEA: `.api` language support and goctl code generation.

pub mod analyzer;
mod formatter;
mod generator;
mod lexer;
pub mod parser;
mod syntax;

use std::collections::HashMap;

use openidea_plugin::diagnostics::{DiagnosticsProvider, Document as DiagDocument};
use openidea_plugin::indexing::{Anchor, Document as IndexDocument, DocumentIndexer, Edges};
use openidea_plugin::language_features::{FormatOptions, LanguageFeatures};
use openidea_plugin::providers::{Document as ProviderDocument, Providers};
use openidea_plugin::semantic_tokens::{Document as SemanticDocument, SemanticTokens};
use openidea_plugin::syntax::{
    Fold, Symbol, SyntaxProvider, Token as SyntaxToken,
};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Diagnostic, Error, Invocation, Location, Plugin, Position, Range, TextEdit, host, register_plugin, text,
};

use analyzer::ParseCache;
use generator::OUTPUT_CHANNEL;

pub const DIALOG_GO: &str = "go-gen-dialog";
pub const DIALOG_RPC: &str = "rpc-gen-dialog";
pub const DIALOG_MODEL: &str = "model-gen-dialog";

#[derive(Clone, Debug)]
struct PendingDialog {
    kind: String,
    file: String,
}

#[derive(Default)]
pub struct Goctl {
    cache: ParseCache,
    pending: HashMap<String, PendingDialog>,
}

fn window_key(ctx: &Invocation) -> String {
    ctx.project().and_then(|project| project.root().ok()).unwrap_or_default()
}

fn pending_key(ctx: &Invocation, view: &str) -> String {
    format!("{}|{}", window_key(ctx), view)
}

fn has_extension(path: &str, ext: &str) -> bool {
    path.to_ascii_lowercase().ends_with(&format!(".{ext}"))
}

fn resolve_target(ctx: &Invocation, arg: Option<&str>, ext: &str) -> Result<String, String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(arg) = arg.filter(|a| !a.trim().is_empty()) {
        candidates.push(arg.trim().trim_matches('"').to_string());
    }
    candidates.extend(ctx.selected_paths());
    if let Some(editor) = ctx.editor() {
        candidates.push(editor.path());
    }
    for candidate in &candidates {
        if has_extension(candidate, ext) {
            return Ok(candidate.clone());
        }
    }
    if let Some(first) = candidates.first() {
        return Err(format!(
            "This command needs a .{ext} file, but '{}' was selected.",
            analyzer::file_name_for_message(first)
        ));
    }
    Err(format!("Open a .{ext} file or run this command from its context menu."))
}

impl Goctl {
    fn open_generator(&mut self, kind: &str, dialog: &str, ext: &str, ctx: &Invocation, arg: Option<&str>) -> Result<(), Error> {
        let file = match resolve_target(ctx, arg, ext) {
            Ok(file) => file,
            Err(message) => return Err(Error::Failed(message)),
        };
        self.pending.insert(pending_key(ctx, dialog), PendingDialog { kind: kind.to_string(), file });
        if let Err(err) = host::reveal_view(dialog) {
            self.pending.remove(&pending_key(ctx, dialog));
            return Err(err);
        }
        Ok(())
    }

    fn handle_message(&mut self, view: &str, text: &str, ctx: &Invocation) -> Result<(), Error> {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(text) else {
            return Ok(());
        };
        let op = message.get("op").and_then(|value| value.as_str()).unwrap_or("");
        let key = pending_key(ctx, view);
        let reply = match op {
            "init" | "ready" => match self.pending.get(&key) {
                Some(pending) => {
                    let settings = generator::Settings::load();
                    generator::dialog_payload(&pending.kind, &pending.file, &settings)
                }
                None => serde_json::json!({
                    "op": "error",
                    "message": "No pending Goctl request. Run the command again from the file's context menu."
                }),
            },
            "pickDir" => {
                let field = message.get("field").and_then(|value| value.as_str()).unwrap_or("");
                let title = message.get("title").and_then(|value| value.as_str()).unwrap_or("Select folder");
                let initial = message.get("initial").and_then(|value| value.as_str()).filter(|s| !s.is_empty());
                match host::pick_directory(title, initial) {
                    Ok(path) => serde_json::json!({ "op": "pickDirResult", "field": field, "path": path }),
                    Err(err) => serde_json::json!({
                        "op": "pickDirResult",
                        "field": field,
                        "path": null,
                        "error": err.to_string()
                    }),
                }
            }
            "fetchBranches" => {
                let remote = message.get("remote").and_then(|value| value.as_str()).unwrap_or("");
                match generator::list_branches(remote) {
                    Ok(branches) => serde_json::json!({
                        "op": "branches",
                        "branches": branches,
                        "error": null
                    }),
                    Err(err) => serde_json::json!({
                        "op": "branches",
                        "branches": [],
                        "error": err
                    }),
                }
            }
            "submit" => {
                let Some(pending) = self.pending.get(&key).cloned() else {
                    let reply = serde_json::json!({
                        "op": "error",
                        "message": "No pending Goctl request. Run the command again from the file's context menu."
                    });
                    let _ = host::post_view_message(view, &reply.to_string());
                    return Ok(());
                };
                let values = message.get("values").cloned().unwrap_or_else(|| serde_json::json!({}));
                match generator::args_from_values(&pending.kind, &pending.file, &values) {
                    Err(err) => serde_json::json!({ "op": "error", "message": err }),
                    Ok(args) => {
                        let project = ctx.project();
                        match generator::run_goctl(&args, project.as_ref()) {
                            Ok(0) => serde_json::json!({ "op": "done" }),
                            Ok(code) => serde_json::json!({
                                "op": "error",
                                "message": format!("goctl exited with code {code}. See the Goctl output window for details.")
                            }),
                            Err(Error::Cancelled) => {
                                serde_json::json!({ "op": "error", "message": "goctl was cancelled." })
                            }
                            Err(err) => serde_json::json!({
                                "op": "error",
                                "message": format!("goctl failed: {err}")
                            }),
                        }
                    }
                }
            }
            _ => return Ok(()),
        };
        let _ = host::post_view_message(view, &reply.to_string());
        Ok(())
    }
}

impl Plugin for Goctl {
    fn run_command(&mut self, id: &str, ctx: &Invocation, arg: Option<&str>) -> Result<Option<String>, Error> {
        match id {
            "generate-go" => {
                self.open_generator("go", DIALOG_GO, "api", ctx, arg)?;
                Ok(None)
            }
            "generate-rpc" => {
                self.open_generator("rpc", DIALOG_RPC, "proto", ctx, arg)?;
                Ok(None)
            }
            "generate-model" => {
                self.open_generator("model", DIALOG_MODEL, "sql", ctx, arg)?;
                Ok(None)
            }
            "open-permissions" => {
                host::open_permissions()?;
                Ok(None)
            }
            "show-output" => {
                host::output_reveal(OUTPUT_CHANNEL)?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }
}

impl SyntaxProvider for Goctl {
    fn highlights(&mut self, language: &str, text: &str) -> Vec<SyntaxToken> {
        if language != "api" {
            return Vec::new();
        }
        syntax::highlights(text)
    }

    fn outline(&mut self, language: &str, text: &str) -> Vec<Symbol> {
        if language != "api" {
            return Vec::new();
        }
        syntax::outline(text)
    }

    fn folding(&mut self, language: &str, text: &str) -> Vec<Fold> {
        if language != "api" {
            return Vec::new();
        }
        syntax::folding(text)
    }
}

impl Providers for Goctl {
    fn completion(
        &mut self,
        doc: &ProviderDocument,
        at: Position,
        _trigger: Option<&str>,
    ) -> Vec<openidea_plugin::providers::CompletionItem> {
        analyzer::completion(doc, at, &mut self.cache)
    }

    fn definition(&mut self, doc: &ProviderDocument, at: Position) -> Vec<Location> {
        analyzer::definition(doc, at, &mut self.cache)
    }
}

impl DiagnosticsProvider for Goctl {
    fn diagnostics(&mut self, doc: &DiagDocument) -> Vec<Diagnostic> {
        analyzer::diagnostics(doc, &mut self.cache)
    }
}

impl SemanticTokens for Goctl {
    fn semantic_tokens(&mut self, doc: &SemanticDocument) -> Vec<openidea_plugin::semantic_tokens::SemanticToken> {
        analyzer::semantic_tokens(doc, &mut self.cache)
    }
}

impl LanguageFeatures for Goctl {
    fn format(
        &mut self,
        doc: &ProviderDocument,
        _range: Option<Range>,
        options: FormatOptions,
    ) -> Result<Vec<TextEdit>, Error> {
        let Some(formatted) = formatter::format(&doc.text, &options) else {
            return Ok(Vec::new());
        };
        if formatted == doc.text {
            return Ok(Vec::new());
        }
        let end = text::position(&doc.text, doc.text.len());
        Ok(vec![TextEdit {
            range: Range::new(Position::new(0, 0), end),
            text: formatted,
        }])
    }
}

impl DocumentIndexer for Goctl {
    fn index(&mut self, doc: &IndexDocument) -> Edges {
        let (definitions, references) = analyzer::index_edges(&doc.text);
        let to_anchor = |(key, span): (String, parser::Span)| Anchor {
            key,
            range: analyzer::to_range(&doc.text, span),
        };
        Edges {
            definitions: definitions.into_iter().map(to_anchor).collect(),
            references: references.into_iter().map(to_anchor).collect(),
            aliases: Vec::new(),
            markers: Vec::new(),
        }
    }
}

impl Views for Goctl {
    fn render(&mut self, _view: &str, _viewport: Option<Viewport>, _ctx: &Invocation) -> Result<View, Error> {
        Ok(View::message(""))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        match event {
            ViewEvent::Message(text) => self.handle_message(view, &text, ctx),
            other if other.closed() => {
                self.pending.remove(&pending_key(ctx, view));
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

register_plugin!(
    Goctl,
    syntax,
    providers,
    diagnostics,
    semantic_tokens,
    language_features,
    indexing,
    views
);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;
    use openidea_plugin::views::ViewEvent;

    fn editor_context(host: &MockHost, path: &str, lang: &str, content: &str) {
        host.open_editor(path, lang, content, &[]);
    }

    #[test]
    fn generate_go_opens_dialog_and_streams_output() {
        let host = MockHost::install()
            .with_capabilities(&["project.read", "process:goctl"]);
        host.set_project_root(Some("/project"));
        host.add_file("/project/user.api", "syntax = \"v1\"\n");
        editor_context(&host, "/project/user.api", "api", "syntax = \"v1\"\n");
        let ctx = host.invocation();
        let mut plugin = Goctl::default();

        plugin.run_command("generate-go", &ctx, None).unwrap();
        assert_eq!(host.revealed_views(), vec![DIALOG_GO.to_string()]);

        plugin
            .handle(DIALOG_GO, ViewEvent::Message(r#"{"op":"init"}"#.into()), &ctx)
            .unwrap();
        let init = host.view_messages();
        let payload: serde_json::Value = serde_json::from_str(&init.last().unwrap().1).unwrap();
        assert_eq!(payload["kind"], "go");
        assert_eq!(payload["file"], "/project/user.api");
        assert_eq!(payload["defaults"]["outputDir"], "/project");

        plugin
            .handle(
                DIALOG_GO,
                ViewEvent::Message(
                    r#"{"op":"submit","values":{"outputDir":"/project/internal","style":"gozero","templateSource":"default"}}"#.into(),
                ),
                &ctx,
            )
            .unwrap();
        let last = host.view_messages().last().unwrap().1.clone();
        let done: serde_json::Value = serde_json::from_str(&last).unwrap();
        assert_eq!(done["op"], "done");
        let output = host.output();
        let goctl_output = output.get("Goctl").cloned().unwrap_or_default();
        assert!(goctl_output.contains("$ goctl api go --api /project/user.api --dir /project/internal"), "{goctl_output}");
        assert!(goctl_output.contains("[SUCCESS] goctl exited with code 0."), "{goctl_output}");

        plugin.handle(DIALOG_GO, ViewEvent::Other { kind: "closed".into(), data: "{}".into() }, &ctx).unwrap();
        plugin
            .handle(DIALOG_GO, ViewEvent::Message(r#"{"op":"init"}"#.into()), &ctx)
            .unwrap();
        let after_close: serde_json::Value = serde_json::from_str(&host.view_messages().last().unwrap().1).unwrap();
        assert_eq!(after_close["op"], "error");
    }

    #[test]
    fn rejects_wrong_file_extension() {
        let host = MockHost::install().with_capabilities(&["project.read"]);
        host.set_project_root(Some("/project"));
        editor_context(&host, "/project/main.go", "go", "package main\n");
        let mut plugin = Goctl::default();
        let err = plugin.run_command("generate-go", &host.invocation(), None).unwrap_err();
        assert!(matches!(err, Error::Failed(_)));
    }

    #[test]
    fn fetch_branches_uses_git() {
        let host = MockHost::install().with_capabilities(&["process:git"]);
        host.on_process("git", |args, _stdin| {
            assert_eq!(args, ["ls-remote", "--heads", "https://example.com/repo.git"]);
            Ok(openidea_plugin::ProcessOutput {
                status: Some(0),
                stdout: "abc\trefs/heads/main\ndef\trefs/heads/dev\n".into(),
                stderr: String::new(),
            })
        });
        let branches = generator::list_branches("https://example.com/repo.git").unwrap();
        assert_eq!(branches, vec!["main".to_string(), "dev".to_string()]);
    }
}
