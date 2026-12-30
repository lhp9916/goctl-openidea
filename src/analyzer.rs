//! Cross-file analysis of `.api` documents: syntax/semantic diagnostics,
//! go-to-definition, completion, semantic tokens and the document indexer
//! (Find Usages / Rename).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use openidea_plugin::diagnostics::Document as DiagDocument;
use openidea_plugin::providers::{CompletionItem, CompletionKind, Document as ProviderDocument};
use openidea_plugin::semantic_tokens::{Document, SemanticToken, TokenKind, TokenModifier};
use openidea_plugin::{Diagnostic, Location, Position, Range, Severity, host, text};

use crate::parser::{
    self, DataType, Field, KvBlock, ParsedFile, Span, StructType, TypeDecl, TypeRef, collect_refs,
    walk_inline_structs,
};

const PRIMITIVES: &[&str] = &[
    "string",
    "bool",
    "byte",
    "rune",
    "error",
    "int",
    "int8",
    "int16",
    "int32",
    "int64",
    "uint",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "float32",
    "float64",
    "complex64",
    "complex128",
    "uintptr",
    "any",
];

pub fn is_primitive(name: &str) -> bool {
    PRIMITIVES.contains(&name)
}

/// Last path segment, for user-facing messages.
pub fn file_name_for_message(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[derive(Default)]
struct CachedDoc {
    hash: u64,
    parsed: Rc<ParsedFile>,
}

/// Per-instance parse cache keyed by absolute path and content hash.
#[derive(Default)]
pub struct ParseCache {
    docs: HashMap<String, CachedDoc>,
}

impl ParseCache {
    pub fn parse(&mut self, path: &str, text: &str) -> Rc<ParsedFile> {
        let hash = fnv1a(text.as_bytes());
        if let Some(cached) = self.docs.get(path) {
            if cached.hash == hash {
                return cached.parsed.clone();
            }
        }
        let parsed = Rc::new(parser::parse(text));
        self.docs.insert(path.to_string(), CachedDoc { hash, parsed: parsed.clone() });
        parsed
    }
}

struct Entry {
    path: String,
    text: String,
    parsed: Rc<ParsedFile>,
}

struct Workspace {
    entries: Vec<Entry>,
    cycles: Vec<String>,
}

struct DfsState {
    entries: Vec<Entry>,
    visited: HashSet<String>,
    stack: Vec<(String, String)>,
    cycles: Vec<String>,
}

fn path_key(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if cfg!(windows) {
        trimmed.replace('/', "\\").to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

fn parent_dir(path: &str) -> String {
    match path.rfind(['/', '\\']) {
        Some(idx) if idx > 0 => path[..idx].to_string(),
        Some(_) => path[..1].to_string(),
        None => ".".to_string(),
    }
}

fn is_absolute_import(path: &str) -> bool {
    if path.starts_with('/') || path.starts_with('\\') {
        return true;
    }
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'/' || bytes[2] == b'\\')
}

fn normalize_path(path: &str) -> String {
    let bytes = path.as_bytes();
    let (prefix, rest) = if bytes.len() >= 2 && bytes[1] == b':' {
        (&path[..2], &path[2..])
    } else if path.starts_with('/') {
        ("/", &path[1..])
    } else if path.starts_with('\\') {
        ("\\", &path[1..])
    } else {
        ("", path)
    };
    let sep = if path.contains('\\') && !path.contains('/') { '\\' } else { '/' };
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split(['/', '\\']) {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let mut out = String::from(prefix);
    if prefix == "/" || prefix == "\\" {
        out.push_str(&parts.join(&sep.to_string()));
    } else if prefix.len() == 2 {
        // Drive letter: C: + separator + parts.
        if !parts.is_empty() {
            out.push(sep);
            out.push_str(&parts.join(&sep.to_string()));
        }
    } else {
        out.push_str(&parts.join(&sep.to_string()));
    }
    out
}

fn resolve_import(from_path: &str, import_path: &str) -> String {
    if is_absolute_import(import_path) {
        normalize_path(import_path)
    } else {
        let base = parent_dir(from_path);
        let joined = format!("{base}/{import_path}");
        normalize_path(&joined)
    }
}

#[cfg(target_arch = "wasm32")]
type ProjectHandle = openidea_plugin::Project;

#[cfg(not(target_arch = "wasm32"))]
type ProjectHandle = openidea_plugin::Project;

fn read_project_file(project: &ProjectHandle, path: &str) -> Option<String> {
    project.read_file(path).ok()
}

fn dfs(
    path: String,
    text: String,
    parsed: Rc<ParsedFile>,
    project: Option<&ProjectHandle>,
    cache: &mut ParseCache,
    state: &mut DfsState,
) {
    let key = path_key(&path);
    state.visited.insert(key.clone());
    state.entries.push(Entry { path: path.clone(), text, parsed: parsed.clone() });
    state.stack.push((key, file_name(&path)));

    let imports: Vec<String> = parsed
        .imports
        .iter()
        .flat_map(|block| block.values.iter())
        .filter(|value| !value.path.is_empty())
        .map(|value| resolve_import(&path, &value.path))
        .collect();

    for target in imports {
        let tkey = path_key(&target);
        if target.is_empty() {
            continue;
        }
        if let Some(idx) = state.stack.iter().position(|(k, _)| *k == tkey) {
            let mut chain: Vec<String> = state.stack[idx..].iter().map(|(_, name)| name.clone()).collect();
            chain.push(file_name(&target));
            let message = chain.join(" → ");
            if !state.cycles.contains(&message) {
                state.cycles.push(message);
            }
            continue;
        }
        if state.visited.contains(&tkey) {
            continue;
        }
        let Some(project) = project else { continue };
        let Some(content) = read_project_file(project, &target) else { continue };
        let parsed = cache.parse(&target, &content);
        dfs(target, content, parsed, Some(project), cache, state);
    }

    state.stack.pop();
}

fn load_workspace(doc: &ProviderDocument, cache: &mut ParseCache) -> Workspace {
    let parsed = cache.parse(&doc.path, &doc.text);
    let project = host::project_of(&doc.path);
    let mut state = DfsState {
        entries: Vec::new(),
        visited: HashSet::new(),
        stack: Vec::new(),
        cycles: Vec::new(),
    };
    dfs(
        doc.path.clone(),
        doc.text.clone(),
        parsed,
        project.as_ref(),
        cache,
        &mut state,
    );
    Workspace { entries: state.entries, cycles: state.cycles }
}

pub fn to_range(text: &str, span: Span) -> Range {
    let start = text::position(text, span.start.min(text.len()));
    let end = text::position(text, span.end.min(text.len()));
    if start <= end { Range::new(start, end) } else { Range::new(end, start) }
}

fn kv_value(block: Option<&KvBlock>, key: &str) -> String {
    block
        .and_then(|block| block.kvs.iter().find(|kv| kv.key == key))
        .map(|kv| kv.value.trim().to_string())
        .unwrap_or_default()
}

fn extract_json_tag(raw: &str) -> Option<String> {
    let start = raw.find("json:\"")? + "json:\"".len();
    let rest = &raw[start..];
    let end = rest.find('"')?;
    let value = &rest[..end];
    let value = value.split(',').next().unwrap_or(value);
    Some(value.to_string())
}

fn handler_key(group: &str, name: &str) -> String {
    if group.is_empty() { name.to_string() } else { format!("{group}:{name}") }
}

fn route_key(prefix: &str, route: &parser::Route) -> String {
    format!("{}:{}{}", route.method.to_ascii_lowercase(), prefix, route.path)
}

fn check_struct_fields(struct_type: &StructType, text: &str, out: &mut Vec<Diagnostic>) {
    let mut seen_names: HashMap<&str, Span> = HashMap::new();
    let mut seen_json: HashMap<String, Span> = HashMap::new();
    for field in &struct_type.fields {
        for name in &field.names {
            if name.name.is_empty() {
                continue;
            }
            if seen_names.contains_key(name.name.as_str()) {
                out.push(
                    Diagnostic::new(
                        to_range(text, name.span),
                        Severity::Error,
                        format!("Duplicate field name: '{}'", name.name),
                    )
                    .code("duplicate-field"),
                );
            } else {
                seen_names.insert(name.name.as_str(), name.span);
            }
        }
        if let Some(tag) = &field.tag {
            if let Some(json_tag) = extract_json_tag(&tag.raw) {
                if json_tag != "-" {
                    if seen_json.contains_key(&json_tag) {
                        out.push(
                            Diagnostic::new(
                                to_range(text, tag.span),
                                Severity::Error,
                                format!("Duplicate json tag: '{json_tag}'"),
                            )
                            .code("duplicate-json-tag"),
                        );
                    } else {
                        seen_json.insert(json_tag, tag.span);
                    }
                }
            }
        }
    }
}

/// Semantic + syntax diagnostics for the unsaved document text.
pub fn diagnostics(doc: &DiagDocument, cache: &mut ParseCache) -> Vec<Diagnostic> {
    let ws = load_workspace(doc, cache);
    let Some(current) = ws.entries.first() else { return Vec::new() };
    let text = &current.text;
    let parsed = &current.parsed;
    let mut out = Vec::new();

    // Syntax errors from the parser.
    for error in &parsed.errors {
        out.push(
            Diagnostic::new(to_range(text, error.span), Severity::Error, error.message.clone())
                .code("syntax"),
        );
    }

    // Import cycles reachable from this document.
    if !ws.cycles.is_empty() {
        let anchor = parsed
            .imports
            .iter()
            .flat_map(|block| block.values.iter())
            .next()
            .map(|value| value.path_span)
            .unwrap_or(Span::new(0, 0));
        for cycle in &ws.cycles {
            out.push(
                Diagnostic::new(
                    to_range(text, anchor),
                    Severity::Error,
                    format!("Circular import detected: {cycle}"),
                )
                .code("import-cycle"),
            );
        }
    }

    // Duplicate type declarations across current file + imports.
    let mut type_counts: HashMap<&str, usize> = HashMap::new();
    for entry in &ws.entries {
        for decl in &entry.parsed.types {
            if !decl.name.is_empty() {
                *type_counts.entry(decl.name.as_str()).or_default() += 1;
            }
        }
    }
    for decl in &parsed.types {
        if type_counts.get(decl.name.as_str()).copied().unwrap_or(0) > 1 {
            out.push(
                Diagnostic::new(
                    to_range(text, decl.name_span),
                    Severity::Error,
                    format!("Duplicate type declaration: '{}'", decl.name),
                )
                .code("duplicate-type"),
            );
        }
    }

    // Service names must be consistent across all files.
    let mut service_names: Vec<String> = Vec::new();
    for entry in &ws.entries {
        for svc in &entry.parsed.services {
            if !svc.name.is_empty() && !service_names.contains(&svc.name) {
                service_names.push(svc.name.clone());
            }
        }
    }
    if service_names.len() > 1 {
        let canonical = &service_names[0];
        for svc in &parsed.services {
            if !svc.name.is_empty() && svc.name != *canonical {
                out.push(
                    Diagnostic::new(
                        to_range(text, svc.name_span),
                        Severity::Error,
                        format!(
                            "Service name '{}' conflicts with '{}'. All service blocks must share the same name.",
                            svc.name, canonical
                        ),
                    )
                    .code("service-name"),
                );
            }
        }
    }

    // Duplicate handlers across all files (key = group + ":" + handler).
    let mut handler_counts: HashMap<String, usize> = HashMap::new();
    for entry in &ws.entries {
        for svc in &entry.parsed.services {
            let group = kv_value(svc.server.as_ref(), "group");
            for item in &svc.items {
                if let Some(handler) = &item.handler {
                    if !handler.name.is_empty() {
                        *handler_counts.entry(handler_key(&group, &handler.name)).or_default() += 1;
                    }
                }
            }
        }
    }
    for svc in &parsed.services {
        let group = kv_value(svc.server.as_ref(), "group");
        for item in &svc.items {
            if let Some(handler) = &item.handler {
                if handler.name.is_empty() {
                    continue;
                }
                let key = handler_key(&group, &handler.name);
                if handler_counts.get(&key).copied().unwrap_or(0) > 1 {
                    out.push(
                        Diagnostic::new(
                            to_range(text, handler.span),
                            Severity::Error,
                            format!("Duplicate handler: '{key}'"),
                        )
                        .code("duplicate-handler"),
                    );
                }
            }
        }
    }

    // Duplicate routes across all files (key = method + ":" + prefix + path).
    let mut route_counts: HashMap<String, usize> = HashMap::new();
    for entry in &ws.entries {
        for svc in &entry.parsed.services {
            let prefix = kv_value(svc.server.as_ref(), "prefix");
            for item in &svc.items {
                if let Some(route) = &item.route {
                    *route_counts.entry(route_key(&prefix, route)).or_default() += 1;
                }
            }
        }
    }
    for svc in &parsed.services {
        let prefix = kv_value(svc.server.as_ref(), "prefix");
        for item in &svc.items {
            if let Some(route) = &item.route {
                let key = route_key(&prefix, route);
                if route_counts.get(&key).copied().unwrap_or(0) > 1 {
                    out.push(
                        Diagnostic::new(
                            to_range(text, route.span),
                            Severity::Error,
                            format!("Duplicate route: '{key}'"),
                        )
                        .code("duplicate-route"),
                    );
                }
            }
        }
    }

    // Duplicate field names and json tags in the current file's structs.
    for decl in &parsed.types {
        if let Some(body) = &decl.body {
            walk_inline_structs(body, &mut |struct_type| {
                check_struct_fields(struct_type, text, &mut out);
            });
        }
    }

    // Unresolved type references. Leaf `.api` fragments (no imports and no
    // service blocks) commonly use types declared in sibling files that the
    // root file imports, so only report these when the file is self-contained
    // or defines routes.
    let report_unresolved = !parsed.imports.is_empty() || !parsed.services.is_empty();
    let mut known_types: HashSet<&str> = HashSet::new();
    if report_unresolved {
        for entry in &ws.entries {
            for decl in &entry.parsed.types {
                if !decl.name.is_empty() {
                    known_types.insert(decl.name.as_str());
                }
            }
        }
        for type_ref in collect_refs(parsed) {
            if type_ref.name.is_empty() || is_primitive(&type_ref.name) {
                continue;
            }
            if !known_types.contains(type_ref.name.as_str()) {
                out.push(
                    Diagnostic::new(
                        to_range(text, type_ref.span),
                        Severity::Error,
                        format!("Unresolved type: '{}'", type_ref.name),
                    )
                    .code("unresolved-type"),
                );
            }
        }
    }

    // Deduplicate identical diagnostics (same range + message).
    let mut seen: HashSet<(Position, Position, String)> = HashSet::new();
    out.retain(|d| seen.insert((d.range.start, d.range.end, d.message.clone())));
    out
}

/// Go to Declaration for type references (current file or transitive imports).
pub fn definition(doc: &ProviderDocument, at: Position, cache: &mut ParseCache) -> Vec<Location> {
    let Some(offset) = text::offset(&doc.text, at) else { return Vec::new() };
    let target: Option<TypeRef> = {
        let parsed = cache.parse(&doc.path, &doc.text);
        collect_refs(&parsed)
            .into_iter()
            .find(|r| r.span.start <= offset && offset <= r.span.end && !r.name.is_empty() && !is_primitive(&r.name))
    };
    let Some(target) = target else { return Vec::new() };

    let ws = load_workspace(doc, cache);
    for entry in &ws.entries {
        for decl in &entry.parsed.types {
            if decl.name == target.name {
                return vec![Location {
                    path: entry.path.clone(),
                    range: to_range(&entry.text, decl.name_span),
                }];
            }
        }
    }
    Vec::new()
}

const KEYWORDS: &[&str] = &[
    "syntax",
    "import",
    "as",
    "info",
    "type",
    "service",
    "@server",
    "@handler",
    "@doc",
    "returns",
    "map",
    "interface{}",
    "get",
    "head",
    "post",
    "put",
    "patch",
    "delete",
    "connect",
    "options",
    "trace",
];

const PRIMITIVE_SUGGESTIONS: &[&str] = &[
    "string", "bool", "int", "int64", "int32", "uint", "uint64", "float64", "float32", "byte", "any",
];

/// Keyword + type-name completion.
pub fn completion(doc: &ProviderDocument, _at: Position, cache: &mut ParseCache) -> Vec<CompletionItem> {
    let parsed = cache.parse(&doc.path, &doc.text);
    let mut items = Vec::new();
    for keyword in KEYWORDS {
        let mut item = CompletionItem::new(keyword, CompletionKind::Keyword);
        item.detail = Some("api keyword".to_string());
        item.sort_text = Some(format!("1_{keyword}"));
        items.push(item);
    }
    for primitive in PRIMITIVE_SUGGESTIONS {
        let mut item = CompletionItem::new(primitive, CompletionKind::Keyword);
        item.detail = Some("built-in type".to_string());
        item.sort_text = Some(format!("2_{primitive}"));
        items.push(item);
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for decl in &parsed.types {
        if decl.name.is_empty() || !seen.insert(decl.name.as_str()) {
            continue;
        }
        let mut item = CompletionItem::new(&decl.name, CompletionKind::Struct);
        item.detail = Some("type declaration".to_string());
        item.sort_text = Some(format!("0_{}", decl.name));
        items.push(item);
    }
    items
}

/// Semantic tokens: type declarations, primitive references and user type references.
pub fn semantic_tokens(doc: &Document, cache: &mut ParseCache) -> Vec<SemanticToken> {
    let parsed = cache.parse(&doc.path, &doc.text);
    let text = &doc.text;
    let mut out = Vec::new();
    for decl in &parsed.types {
        if !decl.name.is_empty() {
            out.push(
                SemanticToken::new(to_range(text, decl.name_span), TokenKind::Struct)
                    .modifier(TokenModifier::Declaration),
            );
        }
    }
    for type_ref in collect_refs(&parsed) {
        if type_ref.name.is_empty() {
            continue;
        }
        let token = if is_primitive(&type_ref.name) {
            SemanticToken::new(to_range(text, type_ref.span), TokenKind::Type)
                .modifier(TokenModifier::DefaultLibrary)
        } else {
            SemanticToken::new(to_range(text, type_ref.span), TokenKind::Type)
        };
        out.push(token);
    }
    out
}

/// Keys used by the background document indexer for Find Usages / Rename.
pub fn index_type_key(name: &str) -> String {
    format!("api-type#{name}")
}

/// Produce indexing edges for one document.
pub fn index_edges(doc_text: &str) -> (Vec<(String, Span)>, Vec<(String, Span)>) {
    let parsed = parser::parse(doc_text);
    let mut definitions = Vec::new();
    for decl in &parsed.types {
        if !decl.name.is_empty() {
            definitions.push((index_type_key(&decl.name), decl.name_span));
        }
    }
    let mut references = Vec::new();
    for type_ref in collect_refs(&parsed) {
        if type_ref.name.is_empty() || is_primitive(&type_ref.name) {
            continue;
        }
        references.push((index_type_key(&type_ref.name), type_ref.span));
    }
    (definitions, references)
}

/// Exposed for tests: whether `data_type` mentions a user-defined type.
#[allow(dead_code)]
pub fn field_type_refs(field: &Field) -> Vec<TypeRef> {
    let mut refs = Vec::new();
    if let Some(dt) = &field.data_type {
        fn walk(dt: &DataType, out: &mut Vec<TypeRef>) {
            match dt {
                DataType::Base { name, span } => {
                    if !name.is_empty() {
                        out.push(TypeRef { name: name.clone(), span: *span });
                    }
                }
                DataType::Struct(s) => {
                    for f in &s.fields {
                        if let Some(inner) = &f.data_type {
                            walk(inner, out);
                        } else if f.embedded {
                            if let Some(n) = f.names.first() {
                                if !n.name.is_empty() {
                                    out.push(TypeRef { name: n.name.clone(), span: n.span });
                                }
                            }
                        }
                    }
                }
                DataType::Map { key, value, .. } => {
                    walk(key, out);
                    walk(value, out);
                }
                DataType::Array { elem, .. } | DataType::Slice { elem, .. } | DataType::Pointer { elem, .. } => {
                    walk(elem, out)
                }
                DataType::Any(_) => {}
            }
        }
        walk(dt, &mut refs);
    }
    refs
}

/// Exposed for tests: find the first type declaration in a parsed file.
#[allow(dead_code)]
pub fn find_decl<'a>(file: &'a ParsedFile, name: &str) -> Option<&'a TypeDecl> {
    file.types.iter().find(|decl| decl.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    fn doc(path: &str, text: &str) -> ProviderDocument {
        ProviderDocument { path: path.into(), language: "api".into(), version: 1, text: text.into() }
    }

    #[test]
    fn flags_duplicate_type_fields_and_unresolved_types() {
        let host = MockHost::install().with_capabilities(&["project.read"]);
        host.set_project_root(Some("/project"));
        host.add_file("/project/common.api", "type Shared {\n    Name string\n}\n");
        let text = r#"import "../project/common.api"

type Shared {
    Name string
    Name int
    Tag string `json:"tag"`
    Other string `json:"tag"`
    Missing UnknownType
}

type Shared {
}
"#;
        let mut cache = ParseCache::default();
        let d = doc("/project/main.api", text);
        let diags = diagnostics(&d, &mut cache);
        let messages: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
        assert!(messages.iter().any(|m| m.contains("Duplicate type declaration: 'Shared'")), "{messages:?}");
        assert!(messages.iter().any(|m| m.contains("Duplicate field name: 'Name'")), "{messages:?}");
        assert!(messages.iter().any(|m| m.contains("Duplicate json tag: 'tag'")), "{messages:?}");
        assert!(messages.iter().any(|m| m.contains("Unresolved type: 'UnknownType'")), "{messages:?}");
    }

    #[test]
    fn detects_import_cycles_and_duplicate_routes() {
        let host = MockHost::install().with_capabilities(&["project.read"]);
        host.set_project_root(Some("/p"));
        host.add_file("/p/b.api", "import \"a.api\"\n");
        let text = r#"import "b.api"
@server (
    prefix: /user
    group: user
)
service api {
    @handler one
    get /list (Req) returns (Resp)
}
service api {
    @handler one
    get /list (Req) returns (Resp)
}
@server (
    prefix: /user
    group: user
)
service api {
    @handler one
    get /list (Req) returns (Resp)
}
type ( Req {} Resp {} )
"#;
        let mut cache = ParseCache::default();
        let d = doc("/p/a.api", text);
        let diags = diagnostics(&d, &mut cache);
        let messages: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
        assert!(messages.iter().any(|m| m.contains("Circular import detected")), "{messages:?}");
        assert!(messages.iter().any(|m| m.contains("Duplicate route: 'get:/user/list'")), "{messages:?}");
        assert!(messages.iter().any(|m| m.contains("Duplicate handler: 'user:one'")), "{messages:?}");
    }

    #[test]
    fn leaf_type_fragments_do_not_report_sibling_types_as_unresolved() {
        let _host = MockHost::install().with_capabilities(&["project.read"]);
        let mut cache = ParseCache::default();
        let fragment = doc("/p/party.api", "type Party {\n    Extra DictOption\n}\n");
        let diags = diagnostics(&fragment, &mut cache);
        assert!(diags.is_empty(), "{diags:?}");

        let root = doc(
            "/p/college.api",
            "type Req {\n    Extra Missing\n}\n@server (group: x)\nservice api {\n    @handler h\n    get /x (Req)\n}\n",
        );
        let diags = diagnostics(&root, &mut cache);
        assert!(diags.iter().any(|d| d.message.contains("Unresolved type: 'Missing'")), "{diags:?}");
    }

    #[test]
    fn definition_jumps_across_imports() {
        let host = MockHost::install().with_capabilities(&["project.read"]);
        host.set_project_root(Some("/project"));
        host.add_file("/project/types.api", "type Common {\n    Id int\n}\n");
        let text = "import \"types.api\"\n\ntype Req {\n    C Common\n}\n";
        let d = doc("/project/main.api", text);
        let line = 3;
        let col = text.lines().nth(line).unwrap().find("Common").unwrap() as u32;
        let mut cache = ParseCache::default();
        let locs = definition(&d, Position::new(line as u32, col), &mut cache);
        assert_eq!(locs.len(), 1);
        assert_eq!(locs[0].path, "/project/types.api");
        assert_eq!(locs[0].range.start.line, 0);
    }

    #[test]
    fn semantic_tokens_and_index_edges() {
        let text = "type Req {\n    Name string\n    Other Sub\n}\ntype Sub {}\n";
        let mut cache = ParseCache::default();
        let tokens = semantic_tokens(&Document { path: "/p/a.api".into(), language: "api".into(), version: 1, text: text.into() }, &mut cache);
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Struct));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Type && t.modifiers.contains(&TokenModifier::DefaultLibrary)));
        let (defs, refs) = index_edges(text);
        assert_eq!(defs.len(), 2);
        assert!(refs.iter().any(|(k, _)| k == "api-type#Sub"));
    }
}
