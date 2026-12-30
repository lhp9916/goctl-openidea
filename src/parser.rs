//! Recursive-descent parser for the goctl `.api` grammar.
//!
//! Grammar mirrors the original `Api.bnf` (and is intentionally tolerant for
//! `@server` / `info` / `@doc` key-value values so real-world `.api` files do
//! not produce false syntax errors).
#![allow(dead_code, unused_assignments, unused_mut)]

use crate::lexer::{lex, TokKind, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, PartialOrd, Ord)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub span: Span,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameSpan {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeRef {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ImportValue {
    pub path: String,
    pub path_span: Span,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ImportBlock {
    pub span: Span,
    pub parens: Option<Span>,
    pub values: Vec<ImportValue>,
}

#[derive(Clone, Debug)]
pub struct Kv {
    pub key: String,
    pub key_span: Span,
    pub value: String,
    pub value_span: Span,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct KvBlock {
    /// Whole statement (`info (...)`, `@server (...)` or `@doc (...)`).
    pub span: Span,
    /// The `(` .. `)` range.
    pub parens: Span,
    pub kvs: Vec<Kv>,
}

#[derive(Clone, Debug)]
pub struct Tag {
    pub raw: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub names: Vec<NameSpan>,
    pub data_type: Option<DataType>,
    pub tag: Option<Tag>,
    pub span: Span,
    pub embedded: bool,
}

#[derive(Clone, Debug)]
pub struct StructType {
    pub span: Span,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug)]
pub enum DataType {
    Any(Span),
    Struct(StructType),
    Map { key: Box<DataType>, value: Box<DataType>, span: Span },
    Array { len: String, elem: Box<DataType>, span: Span },
    Slice { elem: Box<DataType>, span: Span },
    Pointer { elem: Box<DataType>, span: Span },
    Base { name: String, span: Span },
}

impl DataType {
    pub fn span(&self) -> Span {
        match self {
            Self::Any(s) => *s,
            Self::Struct(s) => s.span,
            Self::Map { span, .. }
            | Self::Array { span, .. }
            | Self::Slice { span, .. }
            | Self::Pointer { span, .. } => *span,
            Self::Base { span, .. } => *span,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TypeDecl {
    pub name: String,
    pub name_span: Span,
    pub span: Span,
    pub body: Option<DataType>,
}

#[derive(Clone, Debug)]
pub struct BodyType {
    pub is_list: bool,
    pub is_pointer: bool,
    pub name: String,
    pub name_span: Span,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Route {
    pub span: Span,
    pub method: String,
    pub method_span: Span,
    pub path: String,
    pub path_span: Span,
    pub request: Option<BodyType>,
    pub response: Option<BodyType>,
}

#[derive(Clone, Debug)]
pub struct ServiceItem {
    pub span: Span,
    pub doc: Option<Span>,
    /// Full `@handler name` clause range.
    pub handler_clause: Option<Span>,
    pub handler: Option<NameSpan>,
    pub route: Option<Route>,
}

#[derive(Clone, Debug)]
pub struct Service {
    /// From an optional `@server` block through the closing `}`.
    pub stmt_span: Span,
    /// From `service` through the closing `}`.
    pub spec_span: Span,
    /// The `{ ... }` range.
    pub brace_span: Span,
    pub server: Option<KvBlock>,
    pub name: String,
    pub name_span: Span,
    pub items: Vec<ServiceItem>,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedFile {
    pub tokens: Vec<Token>,
    pub syntax: Option<Span>,
    pub imports: Vec<ImportBlock>,
    pub infos: Vec<KvBlock>,
    /// Full `type ( ... )` statements.
    pub type_groups: Vec<Span>,
    /// The `(` .. `)` range of each type group.
    pub type_group_parens: Vec<Span>,
    pub types: Vec<TypeDecl>,
    pub services: Vec<Service>,
    pub top_level: Vec<Span>,
    pub errors: Vec<ParseError>,
}

impl ParsedFile {
    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }
}

pub fn parse(src: &str) -> ParsedFile {
    let tokens = lex(src);
    let code: Vec<Token> = tokens.iter().copied().filter(|t| !t.kind.is_comment()).collect();
    let mut p = Parser { src, tokens: code, pos: 0, errors: Vec::new() };
    let parsed = p.parse_file();
    let mut out = parsed;
    out.tokens = tokens;
    out
}

struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    errors: Vec<ParseError>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<Token> {
        self.tokens.get(self.pos + offset).copied()
    }

    fn next(&mut self) -> Option<Token> {
        let tok = self.peek()?;
        self.pos += 1;
        Some(tok)
    }

    fn at(&self, kind: TokKind) -> bool {
        self.peek().is_some_and(|t| t.kind == kind)
    }

    fn eat(&mut self, kind: TokKind) -> Option<Token> {
        if self.at(kind) { self.next() } else { None }
    }

    fn current_span(&self) -> Span {
        match self.peek() {
            Some(t) => Span::new(t.start, t.end),
            None => Span::new(self.src.len(), self.src.len()),
        }
    }

    fn last_end(&self, fallback: usize) -> usize {
        if self.pos > 0 { self.tokens[self.pos - 1].end } else { fallback }
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        let message = message.into();
        if self.errors.iter().any(|e| e.span == span && e.message == message) {
            return;
        }
        self.errors.push(ParseError { span, message });
    }

    fn error_current(&mut self, message: impl Into<String>) {
        let span = self.current_span();
        self.error(span, message);
    }

    fn expect(&mut self, kind: TokKind, message: &str) -> Option<Token> {
        if self.at(kind) {
            self.next()
        } else {
            self.error_current(message);
            None
        }
    }

    fn same_line(&self, a_end: usize, b_start: usize) -> bool {
        if a_end > b_start || b_start > self.src.len() {
            return false;
        }
        !self.src[a_end..b_start].contains(['\n', '\r'])
    }

    fn parse_file(&mut self) -> ParsedFile {
        let mut file = ParsedFile::default();
        while let Some(tok) = self.peek() {
            let start = tok.start;
            let mut consumed_end = start;
            match tok.kind {
                TokKind::Syntax => {
                    self.next();
                    self.expect(TokKind::Assign, "Expected '=' after 'syntax'");
                    if self.expect(TokKind::String, "Expected a version string after 'syntax ='").is_some() {
                        consumed_end = self.last_end(start);
                        file.syntax = Some(Span::new(start, consumed_end));
                    } else {
                        // Skip the rest of the broken line.
                        while let Some(t) = self.peek() {
                            if t.kind == TokKind::Syntax || t.kind == TokKind::Import || t.kind == TokKind::Info
                                || t.kind == TokKind::Type || t.kind == TokKind::AtServer || t.kind == TokKind::Service
                            {
                                break;
                            }
                            self.next();
                        }
                        consumed_end = self.last_end(start);
                    }
                }
                TokKind::Import => {
                    if let Some(block) = self.parse_import(start) {
                        consumed_end = block.span.end;
                        file.imports.push(block);
                    } else {
                        consumed_end = self.last_end(start);
                    }
                }
                TokKind::Info => {
                    if let Some(block) = self.parse_info(start) {
                        consumed_end = block.span.end;
                        file.infos.push(block);
                    } else {
                        consumed_end = self.last_end(start);
                    }
                }
                TokKind::Type => {
                    let (group, group_parens, decls, end) = self.parse_type_statement(start);
                    consumed_end = end;
                    if let Some(g) = group {
                        file.type_groups.push(g);
                    }
                    if let Some(p) = group_parens {
                        file.type_group_parens.push(p);
                    }
                    file.types.extend(decls);
                }
                TokKind::AtServer => {
                    let server = self.parse_server_block(start);
                    if self.at(TokKind::Service) {
                        let svc = self.parse_service(Some(server), start);
                        consumed_end = svc.stmt_span.end;
                        file.services.push(svc);
                    } else {
                        self.error_current("Expected 'service' after '@server (...)' block");
                        consumed_end = self.last_end(start);
                    }
                }
                TokKind::Service => {
                    let svc = self.parse_service(None, start);
                    consumed_end = svc.stmt_span.end;
                    file.services.push(svc);
                }
                _ => {
                    let tok = self.next().unwrap();
                    let text = tok.text(self.src);
                    self.error(Span::new(tok.start, tok.end), format!("Unexpected token '{text}'"));
                    consumed_end = tok.end;
                }
            }
            if consumed_end > start {
                file.top_level.push(Span::new(start, consumed_end));
            }
            // Guarantee progress.
            if self.pos == 0 && self.peek().is_none() {
                break;
            }
        }
        file.errors = std::mem::take(&mut self.errors);
        file
    }

    fn parse_import(&mut self, start: usize) -> Option<ImportBlock> {
        self.next(); // import
        let mut values = Vec::new();
        let mut parens = None;
        if let Some(tok) = self.peek() {
            if tok.kind == TokKind::String || tok.kind == TokKind::RawString {
                self.next();
                let path = unquote(tok.text(self.src));
                let path_span = inner_span(tok);
                values.push(ImportValue { path, path_span, span: Span::new(tok.start, tok.end) });
                if self.eat(TokKind::As).is_some() {
                    self.expect(TokKind::Ident, "Expected alias name after 'as'");
                }
            } else if tok.kind == TokKind::LParen {
                let lp = self.next().unwrap();
                let mut end = lp.end;
                loop {
                    if let Some(t) = self.peek() {
                        if t.kind == TokKind::RParen {
                            let rp = self.next().unwrap();
                            end = rp.end;
                            break;
                        }
                        if t.kind == TokKind::String || t.kind == TokKind::RawString {
                            self.next();
                            let path = unquote(t.text(self.src));
                            let path_span = inner_span(t);
                            values.push(ImportValue { path, path_span, span: Span::new(t.start, t.end) });
                            if self.eat(TokKind::As).is_some() {
                                self.expect(TokKind::Ident, "Expected alias name after 'as'");
                            }
                        } else {
                            self.error_current("Expected an import path string");
                            self.next();
                        }
                        end = self.last_end(t.end);
                    } else {
                        self.error(Span::new(lp.start, lp.end), "Unclosed import group, expected ')'");
                        end = self.last_end(lp.end);
                        break;
                    }
                }
                parens = Some(Span::new(lp.start, end));
            } else {
                self.error_current("Expected an import path string or '(' after 'import'");
            }
        }
        let end = self.last_end(start);
        Some(ImportBlock { span: Span::new(start, end), parens, values })
    }

    fn parse_info(&mut self, start: usize) -> Option<KvBlock> {
        self.next(); // info
        let lp = self.expect(TokKind::LParen, "Expected '(' after 'info'")?;
        let (kvs, rparen_end) = self.parse_kv_group(lp);
        let end = rparen_end;
        Some(KvBlock { span: Span::new(start, end), parens: Span::new(lp.start, end), kvs })
    }

    /// Parses `key: value` entries until the matching `)`. `lp` is the opening paren.
    fn parse_kv_group(&mut self, lp: Token) -> (Vec<Kv>, usize) {
        let mut kvs = Vec::new();
        loop {
            let Some(tok) = self.peek() else {
                self.error(Span::new(lp.start, lp.end), "Unclosed '(...)': expected ')'");
                return (kvs, self.last_end(lp.end));
            };
            if tok.kind == TokKind::RParen {
                let rp = self.next().unwrap();
                return (kvs, rp.end);
            }
            if tok.kind == TokKind::Ident {
                let key_tok = self.next().unwrap();
                let key = key_tok.text(self.src).to_string();
                if let Some(colon) = self.eat(TokKind::Colon) {
                    let value = self.parse_kv_value(colon);
                    kvs.push(Kv {
                        key,
                        key_span: Span::new(key_tok.start, key_tok.end),
                        value: value.0,
                        value_span: value.1,
                        span: Span::new(key_tok.start, value.1.end.max(colon.end)),
                    });
                } else {
                    self.error_current(format!("Expected ':' after '{key}'"));
                    kvs.push(Kv {
                        key,
                        key_span: Span::new(key_tok.start, key_tok.end),
                        value: String::new(),
                        value_span: Span::new(key_tok.end, key_tok.end),
                        span: Span::new(key_tok.start, key_tok.end),
                    });
                }
                continue;
            }
            self.error_current("Expected 'key: value'");
            self.next();
        }
    }

    fn parse_kv_value(&mut self, colon: Token) -> (String, Span) {
        let mut first_start: Option<usize> = None;
        let mut last_end = colon.end;
        while let Some(tok) = self.peek() {
            if tok.kind == TokKind::RParen {
                break;
            }
            let gap = &self.src[last_end..tok.start];
            let newline = gap.contains(['\n', '\r']);
            if newline {
                break;
            }
            if first_start.is_some()
                && tok.kind == TokKind::Ident
                && self.peek_at(1).is_some_and(|t| t.kind == TokKind::Colon)
            {
                break;
            }
            if first_start.is_none() {
                first_start = Some(tok.start);
            }
            last_end = tok.end;
            self.next();
        }
        match first_start {
            Some(s) => (self.src[s..last_end].trim().to_string(), Span::new(s, last_end)),
            None => (String::new(), Span::new(colon.end, colon.end)),
        }
    }

    fn parse_type_statement(&mut self, start: usize) -> (Option<Span>, Option<Span>, Vec<TypeDecl>, usize) {
        self.next(); // type
        if let Some(lp) = self.eat(TokKind::LParen) {
            let mut decls = Vec::new();
            let mut end;
            loop {
                let Some(tok) = self.peek() else {
                    self.error(Span::new(lp.start, lp.end), "Unclosed type group, expected ')'");
                    end = self.last_end(lp.end);
                    break;
                };
                if tok.kind == TokKind::RParen {
                    let rp = self.next().unwrap();
                    end = rp.end;
                    break;
                }
                let before = self.pos;
                if let Some(decl) = self.parse_type_decl() {
                    decls.push(decl);
                } else {
                    self.error_current(format!("Unexpected token '{}' in type group", tok.text(self.src)));
                    self.next();
                }
                if self.pos == before {
                    self.next();
                }
            }
            let parens = Span::new(lp.start, end);
            return (
                Some(Span::new(start, end)),
                Some(parens),
                decls,
                end,
            );
        }
        let decls = match self.parse_type_decl() {
            Some(d) => vec![d],
            None => vec![],
        };
        let end = self.last_end(start);
        (None, None, decls, end)
    }

    fn parse_type_decl(&mut self) -> Option<TypeDecl> {
        let name_tok = self.eat(TokKind::Ident)?;
        let name = name_tok.text(self.src).to_string();
        let mut assign_span: Option<TokKind> = None;
        if let Some(eq) = self.eat(TokKind::Assign) {
            assign_span = Some(eq.kind);
        }
        // goctl accepts both `type Foo { ... }` and `type Foo struct { ... }`.
        self.eat(TokKind::Struct);
        let body = self.parse_data_type();
        if body.is_none() {
            self.error_current(format!("Expected a type after '{name}'"));
            let end = self.last_end(name_tok.end);
            return Some(TypeDecl {
                name,
                name_span: Span::new(name_tok.start, name_tok.end),
                span: Span::new(name_tok.start, end),
                body: None,
            });
        }
        let _ = assign_span;
        let end = self.last_end(body.as_ref().map(|b| b.span().end).unwrap_or(name_tok.end));
        Some(TypeDecl {
            name,
            name_span: Span::new(name_tok.start, name_tok.end),
            span: Span::new(name_tok.start, end),
            body,
        })
    }

    fn parse_data_type(&mut self) -> Option<DataType> {
        let tok = self.peek()?;
        match tok.kind {
            TokKind::Any => {
                let t = self.next().unwrap();
                Some(DataType::Any(Span::new(t.start, t.end)))
            }
            TokKind::LBrace => Some(DataType::Struct(self.parse_struct())),
            TokKind::Map => {
                let map_tok = self.next().unwrap();
                if self.eat(TokKind::LBrack).is_none() {
                    self.error_current("Expected '[' after 'map'");
                    return None;
                }
                let key = self.parse_data_type();
                if self.eat(TokKind::RBrack).is_none() {
                    self.error_current("Expected ']' after map key type");
                }
                let value = self.parse_data_type();
                let end = self.last_end(map_tok.end);
                let key = key.unwrap_or(DataType::Any(Span::new(end, end)));
                let value = value.unwrap_or(DataType::Any(Span::new(end, end)));
                Some(DataType::Map {
                    key: Box::new(key),
                    value: Box::new(value),
                    span: Span::new(map_tok.start, end),
                })
            }
            TokKind::LBrack => {
                let lb = self.next().unwrap();
                if let Some(rb) = self.eat(TokKind::RBrack) {
                    let elem = self.parse_data_type();
                    if elem.is_none() {
                        self.error_current("Expected element type after '[]'");
                    }
                    let end = self.last_end(rb.end);
                    let elem = elem.unwrap_or(DataType::Any(Span::new(end, end)));
                    Some(DataType::Slice { elem: Box::new(elem), span: Span::new(lb.start, end) })
                } else if let Some(len_tok) = self.next_if(|k| k == TokKind::Int || k == TokKind::Ellipsis) {
                    let len = len_tok.text(self.src).to_string();
                    if self.eat(TokKind::RBrack).is_none() {
                        self.error_current("Expected ']' after array length");
                    }
                    let elem = self.parse_data_type();
                    if elem.is_none() {
                        self.error_current("Expected array element type");
                    }
                    let end = self.last_end(len_tok.end);
                    let elem = elem.unwrap_or(DataType::Any(Span::new(end, end)));
                    Some(DataType::Array { len, elem: Box::new(elem), span: Span::new(lb.start, end) })
                } else {
                    self.error_current("Expected ']' or an array length after '['");
                    None
                }
            }
            TokKind::Star => {
                let star = self.next().unwrap();
                let elem = self.parse_data_type();
                if elem.is_none() {
                    self.error_current("Expected a type after '*'");
                }
                let end = self.last_end(star.end);
                let elem = elem.unwrap_or(DataType::Any(Span::new(end, end)));
                Some(DataType::Pointer { elem: Box::new(elem), span: Span::new(star.start, end) })
            }
            TokKind::Ident => {
                let ident = self.next().unwrap();
                let mut name = ident.text(self.src).to_string();
                let mut end = ident.end;
                if self.at(TokKind::Dot) {
                    if self.peek_at(1).is_some_and(|t| t.kind == TokKind::Ident) {
                        self.next(); // dot
                        let second = self.next().unwrap();
                        name.push('.');
                        name.push_str(second.text(self.src));
                        end = second.end;
                    }
                }
                Some(DataType::Base { name, span: Span::new(ident.start, end) })
            }
            _ => None,
        }
    }

    fn next_if(&mut self, f: impl FnOnce(TokKind) -> bool) -> Option<Token> {
        if self.peek().is_some_and(|t| f(t.kind)) { self.next() } else { None }
    }

    fn parse_struct(&mut self) -> StructType {
        let lb = self.next().unwrap(); // {
        let mut fields = Vec::new();
        let end;
        loop {
            let Some(tok) = self.peek() else {
                self.error(Span::new(lb.start, lb.end), "Unclosed struct body, expected '}'");
                end = self.last_end(lb.end);
                break;
            };
            if tok.kind == TokKind::RBrace {
                let rb = self.next().unwrap();
                end = rb.end;
                break;
            }
            let before = self.pos;
            if let Some(field) = self.parse_field() {
                fields.push(field);
            } else {
                self.error_current(format!("Unexpected token '{}' in struct body", tok.text(self.src)));
                self.next();
            }
            if self.pos == before {
                self.next();
            }
        }
        StructType { span: Span::new(lb.start, end), fields }
    }

    fn parse_field(&mut self) -> Option<Field> {
        let tok = self.peek()?;
        if tok.kind == TokKind::Star {
            let star = self.next().unwrap();
            let name_tok = self.expect(TokKind::Ident, "Expected embedded type name after '*'")?;
            let name = name_tok.text(self.src).to_string();
            let tag = self.parse_optional_tag(name_tok.end);
            let end = tag.as_ref().map_or(name_tok.end, |t| t.span.end);
            return Some(Field {
                names: vec![NameSpan { name, span: Span::new(name_tok.start, name_tok.end) }],
                data_type: None,
                tag,
                span: Span::new(star.start, end),
                embedded: true,
            });
        }
        if tok.kind != TokKind::Ident {
            return None;
        }
        let first = self.next().unwrap();
        let mut names = vec![NameSpan {
            name: first.text(self.src).to_string(),
            span: Span::new(first.start, first.end),
        }];

        if self.at(TokKind::Comma) {
            while self.eat(TokKind::Comma).is_some() {
                if let Some(nt) = self.eat(TokKind::Ident) {
                    names.push(NameSpan {
                        name: nt.text(self.src).to_string(),
                        span: Span::new(nt.start, nt.end),
                    });
                } else {
                    self.error_current("Expected field name after ','");
                    break;
                }
            }
            let data_type = self.parse_data_type();
            if data_type.is_none() {
                self.error_current("Expected field type");
            }
            let tag = self.parse_optional_tag(self.last_end(first.end));
            let end = tag
                .as_ref()
                .map(|t| t.span.end)
                .or_else(|| data_type.as_ref().map(|d| d.span().end))
                .unwrap_or_else(|| self.last_end(first.end));
            return Some(Field {
                names,
                data_type,
                tag,
                span: Span::new(first.start, end),
                embedded: false,
            });
        }

        // Decide between `Name DataType` and an anonymous embedded field.
        let next_starts_type_on_same_line = self.peek().is_some_and(|t| {
            matches!(
                t.kind,
                TokKind::Any
                    | TokKind::LBrace
                    | TokKind::Map
                    | TokKind::LBrack
                    | TokKind::Star
                    | TokKind::Ident
            ) && self.same_line(first.end, t.start)
        });

        if next_starts_type_on_same_line {
            let data_type = self.parse_data_type();
            if data_type.is_none() {
                self.error_current("Expected field type");
            }
            let tag = self.parse_optional_tag(self.last_end(first.end));
            let end = tag
                .as_ref()
                .map(|t| t.span.end)
                .or_else(|| data_type.as_ref().map(|d| d.span().end))
                .unwrap_or_else(|| self.last_end(first.end));
            Some(Field {
                names,
                data_type,
                tag,
                span: Span::new(first.start, end),
                embedded: false,
            })
        } else {
            let tag = self.parse_optional_tag(first.end);
            let end = tag.as_ref().map_or(first.end, |t| t.span.end);
            Some(Field { names, data_type: None, tag, span: Span::new(first.start, end), embedded: true })
        }
    }

    fn parse_optional_tag(&mut self, after: usize) -> Option<Tag> {
        let tok = self.peek()?;
        if tok.kind == TokKind::RawString && self.same_line(after, tok.start) {
            self.next();
            Some(Tag {
                raw: tok.text(self.src).to_string(),
                span: Span::new(tok.start, tok.end),
            })
        } else {
            None
        }
    }

    fn parse_server_block(&mut self, start: usize) -> KvBlock {
        self.next(); // @server
        let Some(lp) = self.expect(TokKind::LParen, "Expected '(' after '@server'") else {
            let end = self.last_end(start);
            return KvBlock { span: Span::new(start, end), parens: Span::new(end, end), kvs: vec![] };
        };
        let (kvs, rparen_end) = self.parse_kv_group(lp);
        KvBlock { span: Span::new(start, rparen_end), parens: Span::new(lp.start, rparen_end), kvs }
    }

    fn parse_service(&mut self, server: Option<KvBlock>, stmt_start: usize) -> Service {
        let service_tok = self.next().unwrap(); // service
        let mut name = String::new();
        let mut name_span = self.current_span();
        if let Some(first) = self.eat(TokKind::Ident) {
            name.push_str(first.text(self.src));
            let start = first.start;
            let mut end = first.end;
            while self.at(TokKind::Minus) {
                let minus = self.next().unwrap();
                if let Some(part) = self.eat(TokKind::Ident) {
                    name.push('-');
                    name.push_str(part.text(self.src));
                    end = part.end;
                } else {
                    end = minus.end;
                    self.error_current("Expected service name part after '-'");
                    break;
                }
            }
            name_span = Span::new(start, end);
        } else {
            self.error_current("Expected service name");
        }
        let brace = self.expect(TokKind::LBrace, "Expected '{' after service name");
        let mut items = Vec::new();
        let (brace_span, end) = if let Some(brace) = brace {
            let mut end;
            loop {
                let Some(tok) = self.peek() else {
                    self.error(Span::new(brace.start, brace.end), "Unclosed service body, expected '}'");
                    end = self.last_end(brace.end);
                    break;
                };
                if tok.kind == TokKind::RBrace {
                    let rb = self.next().unwrap();
                    end = rb.end;
                    break;
                }
                let before = self.pos;
                let item_start = tok.start;
                let doc = if self.at(TokKind::AtDoc) { Some(self.parse_doc_clause()) } else { None };
                let (handler_clause, handler) = if self.at(TokKind::AtHandler) {
                    let (clause, name) = self.parse_handler_clause();
                    (Some(clause), Some(name))
                } else {
                    (None, None)
                };
                let route = if self.peek().is_some_and(|t| t.kind.is_http_method()) {
                    Some(self.parse_route())
                } else if doc.is_none() && handler.is_none() {
                    self.error_current(format!(
                        "Expected '@doc', '@handler', or an HTTP method in service body, found '{}'",
                        tok.text(self.src)
                    ));
                    self.next();
                    if self.pos == before {
                        self.next();
                    }
                    continue;
                } else {
                    self.error_current("Expected a route (get/post/put/...) after the service clause");
                    None
                };
                let item_end = self.last_end(item_start);
                items.push(ServiceItem {
                    span: Span::new(item_start, item_end),
                    doc,
                    handler_clause,
                    handler,
                    route,
                });
                if self.pos == before {
                    self.next();
                }
            }
            (Span::new(brace.start, end), end)
        } else {
            let end = self.last_end(service_tok.end);
            (Span::new(end, end), end)
        };
        Service {
            stmt_span: Span::new(stmt_start, end),
            spec_span: Span::new(service_tok.start, end),
            brace_span,
            server,
            name,
            name_span,
            items,
        }
    }

    fn parse_doc_clause(&mut self) -> Span {
        let doc = self.next().unwrap(); // @doc
        if let Some(lp) = self.eat(TokKind::LParen) {
            let (_kvs, rparen_end) = self.parse_kv_group(lp);
            Span::new(doc.start, rparen_end)
        } else if let Some(tok) = self.next_if(|k| k == TokKind::String || k == TokKind::RawString) {
            Span::new(doc.start, tok.end)
        } else {
            self.error_current("Expected a string or '(' after '@doc'");
            Span::new(doc.start, doc.end)
        }
    }

    fn parse_handler_clause(&mut self) -> (Span, NameSpan) {
        let handler = self.next().unwrap(); // @handler
        if let Some(ident) = self.eat(TokKind::Ident) {
            (
                Span::new(handler.start, ident.end),
                NameSpan { name: ident.text(self.src).to_string(), span: Span::new(ident.start, ident.end) },
            )
        } else {
            self.error_current("Expected a handler name after '@handler'");
            (
                Span::new(handler.start, handler.end),
                NameSpan { name: String::new(), span: Span::new(handler.end, handler.end) },
            )
        }
    }

    fn parse_route(&mut self) -> Route {
        let method_tok = self.next().unwrap();
        let method = method_tok.text(self.src).to_ascii_lowercase();
        let method_span = Span::new(method_tok.start, method_tok.end);
        let path_start_pos = self.pos;
        while let Some(tok) = self.peek() {
            if is_path_token(tok.kind) {
                self.next();
            } else {
                break;
            }
        }
        let (path, path_span) = if self.pos > path_start_pos {
            let first = self.tokens[path_start_pos];
            let last = self.tokens[self.pos - 1];
            if first.kind != TokKind::Slash {
                self.error(Span::new(first.start, first.end), "Route path must start with '/'");
            }
            (self.src[first.start..last.end].to_string(), Span::new(first.start, last.end))
        } else {
            self.error_current("Expected a route path (for example '/users/:id')");
            (String::new(), Span::new(self.current_span().start, self.current_span().start))
        };

        let request = if self.at(TokKind::LParen) { self.parse_body_clause() } else { None };
        let mut response = None;
        if self.eat(TokKind::Returns).is_some() {
            if self.at(TokKind::LParen) {
                response = self.parse_body_clause();
            } else {
                self.error_current("Expected '(' after 'returns'");
            }
        }
        self.eat(TokKind::Semicolon);
        let end = self.last_end(method_tok.end);
        Route {
            span: Span::new(method_tok.start, end),
            method,
            method_span,
            path,
            path_span,
            request,
            response,
        }
    }

    fn parse_body_clause(&mut self) -> Option<BodyType> {
        let lp = self.next()?; // (
        if let Some(rp) = self.eat(TokKind::RParen) {
            let _ = rp;
            return None;
        }
        let mut is_list = false;
        if self.eat(TokKind::LBrack).is_some() {
            is_list = true;
            if self.eat(TokKind::RBrack).is_none() {
                self.error_current("Expected ']' after '[' in body type");
            }
        }
        let is_pointer = self.eat(TokKind::Star).is_some();
        if let Some(ident) = self.eat(TokKind::Ident) {
            let mut name = ident.text(self.src).to_string();
            let mut name_end = ident.end;
            if self.at(TokKind::Dot) && self.peek_at(1).is_some_and(|t| t.kind == TokKind::Ident) {
                self.next();
                let second = self.next().unwrap();
                name.push('.');
                name.push_str(second.text(self.src));
                name_end = second.end;
            }
            let name_span = Span::new(ident.start, name_end);
            let end = if self.at(TokKind::RParen) {
                let rp = self.next().unwrap();
                rp.end
            } else {
                self.error_current("Expected ')' after body type");
                self.last_end(name_end)
            };
            Some(BodyType { is_list, is_pointer, name, name_span, span: Span::new(lp.start, end) })
        } else {
            self.error_current("Expected a type name in body clause");
            if let Some(rp) = self.eat(TokKind::RParen) {
                let _ = rp;
            }
            None
        }
    }
}

/// Tokens that may appear inside a route path. Keywords such as `delete`,
/// `get`, `info` or `service` are ordinary path segments when they follow the
/// HTTP method (the original lexer's `AFTER_HTTP_METHOD` state did the same).
fn is_path_token(kind: TokKind) -> bool {
    matches!(
        kind,
        TokKind::Slash | TokKind::Colon | TokKind::Minus | TokKind::Dot | TokKind::Ident | TokKind::Int | TokKind::Duration
    ) || (kind.is_keyword()
        && !matches!(
            kind,
            TokKind::Returns | TokKind::AtServer | TokKind::AtDoc | TokKind::AtHandler | TokKind::Any
        ))
}

fn unquote(text: &str) -> String {
    if text.len() >= 2 {
        let bytes = text.as_bytes();
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'`' && last == b'`') {
            return text[1..text.len() - 1].to_string();
        }
    }
    text.to_string()
}

fn inner_span(tok: Token) -> Span {
    if tok.end >= tok.start + 2 {
        Span::new(tok.start + 1, tok.end - 1)
    } else {
        Span::new(tok.start, tok.end)
    }
}

/// Collect every user-type reference in source order.
pub fn collect_refs(file: &ParsedFile) -> Vec<TypeRef> {
    let mut refs = Vec::new();
    for decl in &file.types {
        if let Some(body) = &decl.body {
            collect_data_type_refs(body, &mut refs);
        }
    }
    for svc in &file.services {
        for item in &svc.items {
            if let Some(route) = &item.route {
                for body in [route.request.as_ref(), route.response.as_ref()].into_iter().flatten() {
                    if !body.name.is_empty() {
                        refs.push(TypeRef { name: body.name.clone(), span: body.name_span });
                    }
                }
            }
        }
    }
    refs
}

fn collect_data_type_refs(dt: &DataType, out: &mut Vec<TypeRef>) {
    match dt {
        DataType::Any(_) => {}
        DataType::Base { name, span } => {
            if !name.is_empty() {
                out.push(TypeRef { name: name.clone(), span: *span });
            }
        }
        DataType::Struct(s) => {
            for field in &s.fields {
                if let Some(inner) = &field.data_type {
                    collect_data_type_refs(inner, out);
                } else if field.embedded {
                    if let Some(name) = field.names.first() {
                        if !name.name.is_empty() {
                            out.push(TypeRef { name: name.name.clone(), span: name.span });
                        }
                    }
                }
            }
        }
        DataType::Map { key, value, .. } => {
            collect_data_type_refs(key, out);
            collect_data_type_refs(value, out);
        }
        DataType::Array { elem, .. } | DataType::Slice { elem, .. } | DataType::Pointer { elem, .. } => {
            collect_data_type_refs(elem, out);
        }
    }
}

/// Visit every inline struct body (including nested ones) in a data type.
pub fn walk_inline_structs<'a>(dt: &'a DataType, f: &mut impl FnMut(&'a StructType)) {
    match dt {
        DataType::Struct(s) => {
            f(s);
            for field in &s.fields {
                if let Some(inner) = &field.data_type {
                    walk_inline_structs(inner, f);
                }
            }
        }
        DataType::Map { key, value, .. } => {
            walk_inline_structs(key, f);
            walk_inline_structs(value, f);
        }
        DataType::Array { elem, .. } | DataType::Slice { elem, .. } | DataType::Pointer { elem, .. } => {
            walk_inline_structs(elem, f);
        }
        DataType::Any(_) | DataType::Base { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_complete_api_file() {
        let src = r#"syntax = "v1"

import (
    "common.api"
)

info (
    title: "demo"
    author: "me"
)

type (
    Req {
        Id int `path:"id"`
        Tags []string `json:"tags,omitempty"`
    }
    Resp {
        Name string
    }
)

@server (
    prefix: /user/v1
    group: user
    middleware: Auth,Log
    timeout: 3s
)
service user-api {
    @doc "get user"
    @handler getUser
    get /users/:id (Req) returns (Resp)
}
"#;
        let file = parse(src);
        assert!(file.errors.is_empty(), "{:?}", file.errors);
        assert_eq!(file.imports.len(), 1);
        assert_eq!(file.imports[0].values[0].path, "common.api");
        assert_eq!(file.infos.len(), 1);
        assert_eq!(file.types.len(), 2);
        assert_eq!(file.type_groups.len(), 1);
        assert_eq!(file.services.len(), 1);
        let svc = &file.services[0];
        assert_eq!(svc.name, "user-api");
        assert_eq!(svc.server.as_ref().unwrap().kvs.len(), 4);
        assert_eq!(svc.server.as_ref().unwrap().kvs[0].value, "/user/v1");
        assert_eq!(svc.items.len(), 1);
        let route = svc.items[0].route.as_ref().unwrap();
        assert_eq!(route.method, "get");
        assert_eq!(route.path, "/users/:id");
        assert_eq!(route.request.as_ref().unwrap().name, "Req");
        assert_eq!(route.response.as_ref().unwrap().name, "Resp");
        let refs = collect_refs(&file);
        assert_eq!(
            refs.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["int", "string", "string", "Req", "Resp"]
        );
    }

    #[test]
    fn line_separated_anonymous_fields_and_inline_named_fields() {
        let src = "type BaseAdminApi {\n    ApiBaseHeader\n    BaseOperateUser\n}\n\ntype Other {\n    ApiBaseHeader BaseOperateUser\n}\n";
        let file = parse(src);
        assert!(file.errors.is_empty(), "{:?}", file.errors);
        let first = match &file.types[0].body {
            Some(DataType::Struct(s)) => s,
            _ => panic!("expected struct"),
        };
        assert_eq!(first.fields.len(), 2);
        assert!(first.fields[0].embedded && first.fields[0].data_type.is_none());
        assert!(first.fields[1].embedded);
        let second = match &file.types[1].body {
            Some(DataType::Struct(s)) => s,
            _ => panic!("expected struct"),
        };
        assert_eq!(second.fields.len(), 1);
        assert!(!second.fields[0].embedded);
        assert!(second.fields[0].data_type.is_some());
    }

    #[test]
    fn reports_syntax_errors() {
        let file = parse("type Broken { Name }\nservice {\n  @handler\n}\n");
        assert!(!file.errors.is_empty());
    }

    #[test]
    fn keyword_path_segments_stay_part_of_the_route() {
        let src = r#"@server (
    prefix: college/v1
    group: party
)
service college {
    @doc "delete record"
    @handler partyDelete
    post /party/delete (PartyDeleteReq) returns (PartyDeleteResp)
    @handler infoList
    get /info/get/type (Req) returns (Resp)
}
"#;
        let file = parse(src);
        assert!(file.errors.is_empty(), "{:?}", file.errors);
        assert_eq!(file.services.len(), 1);
        let items = &file.services[0].items;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].route.as_ref().unwrap().path, "/party/delete");
        assert_eq!(items[1].route.as_ref().unwrap().path, "/info/get/type");
    }

    #[test]
    fn accepts_struct_keyword_in_type_declarations() {
        let src = "type (\n    Req struct {\n        Id int64 `json:\"id\"`\n    }\n)\n";
        let file = parse(src);
        assert!(file.errors.is_empty(), "{:?}", file.errors);
        let body = file.types[0].body.as_ref().unwrap();
        match body {
            DataType::Struct(st) => assert_eq!(st.fields.len(), 1),
            other => panic!("expected struct, got {other:?}"),
        }
    }
}
