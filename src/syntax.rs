//! `syntax-provider` implementation for `.api` files: highlighting,
//! structure outline and folding.

use openidea_plugin::syntax::{Fold, FoldKind, Highlight, Symbol, SymbolKind, Token as SyntaxToken};

use crate::lexer::TokKind;
use crate::parser::{self, DataType, Span};

pub fn highlights(text: &str) -> Vec<SyntaxToken> {
    let parsed = parser::parse(text);
    let mut out = Vec::new();
    for tok in parsed.tokens {
        let kind = match tok.kind {
            TokKind::Syntax
            | TokKind::Info
            | TokKind::Map
            | TokKind::Struct
            | TokKind::Interface
            | TokKind::Type
            | TokKind::Returns
            | TokKind::Import
            | TokKind::As
            | TokKind::Any
            | TokKind::AtServer
            | TokKind::AtDoc
            | TokKind::AtHandler
            | TokKind::Service
            | TokKind::Get
            | TokKind::Head
            | TokKind::Post
            | TokKind::Put
            | TokKind::Patch
            | TokKind::Delete
            | TokKind::Connect
            | TokKind::Options
            | TokKind::Trace => Some(Highlight::Keyword),
            TokKind::String | TokKind::RawString => Some(Highlight::String),
            TokKind::LineComment | TokKind::BlockComment => Some(Highlight::Comment),
            TokKind::Int | TokKind::Duration => Some(Highlight::Number),
            TokKind::LBrace | TokKind::RBrace | TokKind::LParen | TokKind::RParen | TokKind::LBrack | TokKind::RBrack => {
                Some(Highlight::Punctuation)
            }
            TokKind::Colon
            | TokKind::Comma
            | TokKind::Assign
            | TokKind::Slash
            | TokKind::Minus
            | TokKind::Star
            | TokKind::Dot
            | TokKind::Semicolon
            | TokKind::Ellipsis => Some(Highlight::Operator),
            TokKind::Ident | TokKind::BadChar => None,
        };
        if let Some(kind) = kind {
            out.push(SyntaxToken { range: tok.start..tok.end, kind });
        }
    }
    out
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn line_of(starts: &[usize], offset: usize) -> u32 {
    match starts.binary_search(&offset) {
        Ok(idx) => idx as u32,
        Err(idx) => idx.saturating_sub(1) as u32,
    }
}

fn push_fold(starts: &[usize], span: Span, out: &mut Vec<Fold>) {
    if span.end <= span.start {
        return;
    }
    let last = span.end.saturating_sub(1);
    let start_line = line_of(starts, span.start);
    let end_line = line_of(starts, last);
    if end_line > start_line {
        out.push(Fold { start_line, end_line, kind: FoldKind::Region });
    }
}

pub fn folding(text: &str) -> Vec<Fold> {
    let parsed = parser::parse(text);
    let starts = line_starts(text);
    let mut folds = Vec::new();
    for group in &parsed.type_group_parens {
        push_fold(&starts, *group, &mut folds);
    }
    for info in &parsed.infos {
        push_fold(&starts, info.parens, &mut folds);
    }
    for decl in &parsed.types {
        if let Some(body) = &decl.body {
            parser::walk_inline_structs(body, &mut |struct_type| {
                push_fold(&starts, struct_type.span, &mut folds);
            });
        }
    }
    for svc in &parsed.services {
        if let Some(server) = &svc.server {
            push_fold(&starts, server.parens, &mut folds);
        }
        push_fold(&starts, svc.brace_span, &mut folds);
    }
    folds.sort_by_key(|f| (f.start_line, f.end_line));
    folds
}

fn type_detail(data_type: Option<&DataType>, text: &str) -> String {
    match data_type {
        Some(dt) => {
            let span = dt.span();
            text.get(span.start..span.end).unwrap_or("").trim().to_string()
        }
        None => String::new(),
    }
}

pub fn outline(text: &str) -> Vec<Symbol> {
    let parsed = parser::parse(text);
    let mut symbols: Vec<Symbol> = Vec::new();

    for decl in &parsed.types {
        let type_idx = symbols.len();
        symbols.push(Symbol {
            name: decl.name.clone(),
            detail: Some("type".to_string()),
            kind: SymbolKind::Struct,
            range: decl.span.start..decl.span.end,
            name_range: decl.name_span.start..decl.name_span.end,
            parent: None,
        });
        if let Some(DataType::Struct(struct_type)) = &decl.body {
            for field in &struct_type.fields {
                let Some(first) = field.names.first() else { continue };
                let name = field
                    .names
                    .iter()
                    .map(|n| n.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let detail = if field.embedded {
                    "embedded".to_string()
                } else {
                    type_detail(field.data_type.as_ref(), text)
                };
                symbols.push(Symbol {
                    name: if name.is_empty() { first.name.clone() } else { name },
                    detail: Some(detail),
                    kind: SymbolKind::Field,
                    range: field.span.start..field.span.end,
                    name_range: first.span.start..first.span.end,
                    parent: Some(type_idx),
                });
            }
        }
    }

    for svc in &parsed.services {
        let svc_idx = symbols.len();
        symbols.push(Symbol {
            name: svc.name.clone(),
            detail: Some("service".to_string()),
            kind: SymbolKind::Interface,
            range: svc.spec_span.start..svc.spec_span.end,
            name_range: svc.name_span.start..svc.name_span.end,
            parent: None,
        });
        for item in &svc.items {
            let Some(route) = &item.route else {
                if let Some(handler) = &item.handler {
                    symbols.push(Symbol {
                        name: handler.name.clone(),
                        detail: Some("handler".to_string()),
                        kind: SymbolKind::Method,
                        range: item.span.start..item.span.end,
                        name_range: handler.span.start..handler.span.end,
                        parent: Some(svc_idx),
                    });
                }
                continue;
            };
            let (name, name_range) = match &item.handler {
                Some(handler) if !handler.name.is_empty() => {
                    (handler.name.clone(), handler.span.start..handler.span.end)
                }
                _ => (
                    format!("{} {}", route.method, route.path),
                    route.method_span.start..route.method_span.end,
                ),
            };
            symbols.push(Symbol {
                name,
                detail: Some(format!("{} {}", route.method.to_ascii_uppercase(), route.path)),
                kind: SymbolKind::Function,
                range: item.span.start..item.span.end,
                name_range,
                parent: Some(svc_idx),
            });
        }
    }

    symbols
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_keywords_and_comments() {
        let tokens = highlights("syntax = \"v1\"\n// hi\ntype Foo { Name string }\n");
        assert!(tokens.iter().any(|t| t.kind == Highlight::Keyword));
        assert!(tokens.iter().any(|t| t.kind == Highlight::String));
        assert!(tokens.iter().any(|t| t.kind == Highlight::Comment));
    }

    #[test]
    fn folds_structures_and_outlines_symbols() {
        let src = "type (\n    Req {\n        Id int\n    }\n)\n@server (\n    group: demo\n)\nservice demo {\n    @handler hi\n    get /hi (Req) returns (Resp)\n}\n";
        let folds = folding(src);
        assert!(folds.iter().any(|f| f.start_line == 0 && f.end_line == 4), "{folds:?}");
        assert!(folds.iter().any(|f| f.start_line == 1 && f.end_line == 3), "{folds:?}");
        assert!(folds.iter().any(|f| f.start_line == 5 && f.end_line == 7), "{folds:?}");
        let symbols = outline(src);
        assert_eq!(symbols[0].name, "Req");
        assert_eq!(symbols[1].name, "Id");
        assert_eq!(symbols[1].parent, Some(0));
        let svc = symbols.iter().find(|s| s.name == "demo").unwrap();
        let route = symbols.iter().find(|s| s.name == "hi").unwrap();
        assert!(route.parent.is_some());
        assert!(svc.parent.is_none());
    }
}
