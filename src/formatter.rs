//! Code formatter for the `.api` language, approximating the original
//! JetBrains plugin's `ApiBlock` formatting rules (indentation, spacing,
//! blank lines between sections, and alignment of plain struct fields).

use std::collections::{HashMap, HashSet};

use openidea_plugin::language_features::FormatOptions;

use crate::lexer::{TokKind, Token};
use crate::parser::{self, DataType, ParsedFile, Span, StructType};

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Brace,
    ParenBlock,
}

#[derive(Clone, Debug, Default)]
struct FieldCols {
    line: Option<usize>,
    indent_cols: usize,
    type_start: Option<usize>,
    type_end: Option<usize>,
    type_start_line: Option<usize>,
    type_end_line: Option<usize>,
    tag_start: Option<usize>,
    tag_end: Option<usize>,
    tag_line: Option<usize>,
}

struct AlignField {
    id: usize,
    struct_id: usize,
}

struct Formatter<'a> {
    src: &'a str,
    line_hints: HashSet<usize>,
    blank_hints: HashSet<usize>,
    top_level_starts: HashSet<usize>,
    path_spans: Vec<Span>,
    align_fields: Vec<AlignField>,
    field_start_at: HashMap<usize, usize>,
    field_type_start_at: HashMap<usize, usize>,
    field_type_end_at: HashMap<usize, usize>,
    field_tag_start_at: HashMap<usize, usize>,
    field_tag_end_at: HashMap<usize, usize>,
    cols: Vec<FieldCols>,
    lines: Vec<String>,
    cur: String,
    cur_chars: usize,
    line_has_content: bool,
    line_indent_chars: usize,
    cur_line_index: usize,
    stack: Vec<BlockKind>,
    prev: Option<Token>,
    indent_unit: String,
}

pub fn format(text: &str, options: &FormatOptions) -> Option<String> {
    let parsed = parser::parse(text);
    if parsed.has_errors() {
        // Leave files the parser cannot understand untouched.
        return None;
    }
    let mut f = Formatter::new(text, &parsed, options);
    f.run(&parsed);
    f.align_fields();
    f.finish()
}

fn contains_struct(dt: &DataType) -> bool {
    match dt {
        DataType::Struct(_) => true,
        DataType::Map { key, value, .. } => contains_struct(key) || contains_struct(value),
        DataType::Array { elem, .. } | DataType::Slice { elem, .. } | DataType::Pointer { elem, .. } => {
            contains_struct(elem)
        }
        DataType::Any(_) | DataType::Base { .. } => false,
    }
}

fn is_wordlike(kind: TokKind) -> bool {
    kind.is_keyword()
        || matches!(
            kind,
            TokKind::Ident | TokKind::String | TokKind::RawString | TokKind::Int | TokKind::Duration | TokKind::Any
        )
}

impl<'a> Formatter<'a> {
    fn new(src: &'a str, parsed: &ParsedFile, options: &FormatOptions) -> Self {
        let tab_size = if options.tab_size == 0 { 4 } else { options.tab_size } as usize;
        let indent_unit = if options.insert_spaces { " ".repeat(tab_size) } else { "\t".to_string() };

        let mut line_hints = HashSet::new();
        let mut blank_hints = HashSet::new();
        let mut path_spans = Vec::new();
        let mut align_fields = Vec::new();
        let mut field_start_at = HashMap::new();
        let mut field_type_start_at = HashMap::new();
        let mut field_type_end_at = HashMap::new();
        let mut field_tag_start_at = HashMap::new();
        let mut field_tag_end_at = HashMap::new();
        let mut next_field_id = 0usize;

        // Top-level statements get a blank line between them.
        let mut top_level_starts = HashSet::new();
        for (idx, stmt) in parsed.top_level.iter().enumerate() {
            top_level_starts.insert(stmt.start);
            if idx > 0 {
                blank_hints.insert(stmt.start);
            }
        }

        for block in &parsed.imports {
            for value in &block.values {
                line_hints.insert(value.span.start);
            }
        }
        for info in &parsed.infos {
            for kv in &info.kvs {
                line_hints.insert(kv.key_span.start);
            }
        }
        // Type declarations inside a `type (...)` group start on their own lines.
        for decl in &parsed.types {
            let in_group = parsed
                .type_group_parens
                .iter()
                .any(|span| span.start <= decl.span.start && decl.span.end <= span.end);
            if in_group {
                line_hints.insert(decl.name_span.start);
            }
        }

        {
            let mut register_struct = |st: &StructType| {
                let struct_id = st.span.start;
                for field in &st.fields {
                    line_hints.insert(field.span.start);
                    let plain = !field.embedded
                        && field.data_type.as_ref().is_some_and(|dt| !contains_struct(dt));
                    if !plain {
                        continue;
                    }
                    let id = next_field_id;
                    next_field_id += 1;
                    align_fields.push(AlignField { id, struct_id });
                    let start = field.names.first().map(|n| n.span.start).unwrap_or(field.span.start);
                    field_start_at.insert(start, id);
                    if let Some(dt) = &field.data_type {
                        let span = dt.span();
                        field_type_start_at.insert(span.start, id);
                        field_type_end_at.insert(span.end, id);
                    }
                    if let Some(tag) = &field.tag {
                        field_tag_start_at.insert(tag.span.start, id);
                        field_tag_end_at.insert(tag.span.end, id);
                    }
                }
            };
            for decl in &parsed.types {
                if let Some(body) = &decl.body {
                    parser::walk_inline_structs(body, &mut register_struct);
                }
            }
        }

        for svc in &parsed.services {
            line_hints.insert(svc.spec_span.start);
            if let Some(server) = &svc.server {
                for kv in &server.kvs {
                    line_hints.insert(kv.key_span.start);
                }
            }
            for (idx, item) in svc.items.iter().enumerate() {
                if idx > 0 {
                    blank_hints.insert(item.span.start);
                } else {
                    line_hints.insert(item.span.start);
                }
                if let Some(doc) = item.doc {
                    line_hints.insert(doc.start);
                }
                if let Some(handler_clause) = item.handler_clause {
                    line_hints.insert(handler_clause.start);
                }
                if let Some(route) = &item.route {
                    line_hints.insert(route.span.start);
                    path_spans.push(route.path_span);
                }
            }
        }

        let cols = vec![FieldCols::default(); next_field_id];

        Self {
            src,
            line_hints,
            blank_hints,
            top_level_starts,
            path_spans,
            align_fields,
            field_start_at,
            field_type_start_at,
            field_type_end_at,
            field_tag_start_at,
            field_tag_end_at,
            cols,
            lines: Vec::new(),
            cur: String::new(),
            cur_chars: 0,
            line_has_content: false,
            line_indent_chars: 0,
            cur_line_index: 0,
            stack: Vec::new(),
            prev: None,
            indent_unit,
        }
    }

    fn run(&mut self, parsed: &ParsedFile) {
        for tok in &parsed.tokens {
            self.emit(*tok);
        }
    }

    fn indent_string(&self, depth: usize) -> String {
        self.indent_unit.repeat(depth)
    }

    fn finish_line(&mut self) {
        let line = self.cur.trim_end().to_string();
        self.lines.push(line);
        self.cur.clear();
        self.cur_chars = 0;
        self.line_has_content = false;
        self.line_indent_chars = 0;
    }

    fn start_line(&mut self, depth: usize) {
        self.cur_line_index = self.lines.len();
        let indent = self.indent_string(depth);
        self.cur_chars = indent.chars().count();
        self.line_indent_chars = self.cur_chars;
        self.cur = indent;
        self.line_has_content = false;
    }

    fn newline_count_between(&self, a_end: usize, b_start: usize) -> usize {
        if a_end > b_start || b_start > self.src.len() {
            return 0;
        }
        let gap = &self.src[a_end..b_start];
        let mut count = 0usize;
        let mut chars = gap.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\r' {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                count += 1;
            } else if c == '\n' {
                count += 1;
            }
        }
        count
    }

    fn in_same_path(&self, a: Token, b: Token) -> bool {
        self.path_spans
            .iter()
            .any(|span| span.start <= a.start && b.end <= span.end)
    }

    fn break_before(&mut self, tok: Token, closing_brace: bool, closing_paren: bool) -> usize {
        let Some(prev) = self.prev else { return 0 };
        if prev.kind == TokKind::LineComment {
            return 1;
        }
        let original = self.newline_count_between(prev.end, tok.start);

        // A top-level statement never shares a line with a preceding comment.
        if self.stack.is_empty()
            && matches!(prev.kind, TokKind::LineComment | TokKind::BlockComment)
            && self.top_level_starts.contains(&tok.start)
        {
            return 1;
        }

        // Hard blank-line hint (top-level statements, service items).
        if self.blank_hints.contains(&tok.start) {
            if matches!(prev.kind, TokKind::LineComment | TokKind::BlockComment) && original < 2 {
                return 1;
            }
            return 2;
        }
        // Hard single-line hint (fields, type declarations, kvs, clauses).
        if self.line_hints.contains(&tok.start) {
            return 1;
        }

        // Forced line breaks inside blocks.
        if closing_brace && prev.kind != TokKind::LBrace {
            return 1;
        }
        if closing_paren && prev.kind != TokKind::LParen {
            return 1;
        }
        if prev.kind == TokKind::LBrace && tok.kind != TokKind::RBrace && !tok.kind.is_comment() {
            return 1;
        }
        let prev_was_block_paren =
            prev.kind == TokKind::LParen && matches!(self.stack.last(), Some(BlockKind::ParenBlock));
        if prev_was_block_paren && tok.kind != TokKind::RParen && !tok.kind.is_comment() {
            return 1;
        }

        if original > 0 {
            if original >= 2 {
                if self.stack.is_empty() { 2 } else { 1 }
            } else {
                1
            }
        } else {
            0
        }
    }

    fn needs_space(&self, prev: Token, tok: Token) -> bool {
        if !self.line_has_content {
            return false;
        }
        if tok.kind.is_comment() {
            return true;
        }
        if prev.kind == TokKind::BlockComment {
            return true;
        }
        if self.in_same_path(prev, tok) {
            return false;
        }
        let tok_in_path = self.path_spans.iter().any(|s| s.start <= tok.start && tok.end <= s.end);
        let prev_in_path = self.path_spans.iter().any(|s| s.start <= prev.start && prev.end <= s.end);
        if tok_in_path && !prev_in_path {
            return true;
        }
        if prev_in_path && !tok_in_path {
            return !matches!(tok.kind, TokKind::Semicolon | TokKind::RParen);
        }

        let no_space_before = matches!(
            tok.kind,
            TokKind::Comma
                | TokKind::Semicolon
                | TokKind::RParen
                | TokKind::RBrack
                | TokKind::RBrace
                | TokKind::Colon
                | TokKind::Dot
                | TokKind::Minus
                | TokKind::Slash
        );
        if no_space_before {
            return false;
        }
        if matches!(
            prev.kind,
            TokKind::LParen | TokKind::LBrack | TokKind::Star | TokKind::Dot | TokKind::Minus | TokKind::Slash
        ) {
            return false;
        }
        if prev.kind == TokKind::RBrack {
            return false;
        }
        match tok.kind {
            TokKind::LParen => return !matches!(prev.kind, TokKind::LParen | TokKind::LBrack),
            TokKind::LBrack => {
                return !matches!(prev.kind, TokKind::Map | TokKind::RBrack | TokKind::LBrack);
            }
            TokKind::LBrace => {
                return !matches!(prev.kind, TokKind::RBrack | TokKind::LBrace | TokKind::LParen);
            }
            TokKind::Star => {
                return !matches!(prev.kind, TokKind::LBrack | TokKind::RBrack | TokKind::LParen | TokKind::Star);
            }
            TokKind::Assign => return true,
            _ => {}
        }
        if matches!(prev.kind, TokKind::Assign | TokKind::Comma | TokKind::Colon | TokKind::RBrace) {
            return true;
        }
        if is_wordlike(prev.kind) && is_wordlike(tok.kind) {
            return true;
        }
        true
    }

    fn emit(&mut self, tok: Token) {
        let closing_brace = tok.kind == TokKind::RBrace && matches!(self.stack.last(), Some(BlockKind::Brace));
        let closing_paren =
            tok.kind == TokKind::RParen && matches!(self.stack.last(), Some(BlockKind::ParenBlock));
        if closing_brace || closing_paren {
            self.stack.pop();
        }

        let line_breaks = self.break_before(tok, closing_brace, closing_paren);
        if line_breaks > 0 && (!self.lines.is_empty() || !self.cur.is_empty() || self.line_has_content) {
            self.finish_line();
            if line_breaks >= 2 && self.lines.last().is_some_and(|l| !l.is_empty()) {
                self.lines.push(String::new());
            }
            self.start_line(self.stack.len());
        } else if self.cur.is_empty() && !self.line_has_content {
            if self.lines.is_empty() {
                self.cur_line_index = 0;
                self.line_indent_chars = 0;
            } else {
                self.start_line(self.stack.len());
            }
        }

        let need_space = self.prev.is_some_and(|prev| line_breaks == 0 && self.needs_space(prev, tok));
        if need_space {
            self.cur.push(' ');
            self.cur_chars += 1;
        }

        if let Some(&id) = self.field_start_at.get(&tok.start) {
            if let Some(cols) = self.cols.get_mut(id) {
                cols.line = Some(self.cur_line_index);
                cols.indent_cols = self.line_indent_chars;
            }
        }
        if let Some(&id) = self.field_type_start_at.get(&tok.start) {
            if let Some(cols) = self.cols.get_mut(id) {
                cols.type_start = Some(self.cur_chars);
                cols.type_start_line = Some(self.cur_line_index);
            }
        }
        if let Some(&id) = self.field_tag_start_at.get(&tok.start) {
            if let Some(cols) = self.cols.get_mut(id) {
                cols.tag_start = Some(self.cur_chars);
                cols.tag_line = Some(self.cur_line_index);
            }
        }

        let text = tok.text(self.src);
        self.cur.push_str(text);
        self.cur_chars += text.chars().count();
        self.line_has_content = true;

        if let Some(&id) = self.field_type_end_at.get(&tok.end) {
            if let Some(cols) = self.cols.get_mut(id) {
                cols.type_end = Some(self.cur_chars);
                cols.type_end_line = Some(self.cur_line_index);
            }
        }
        if let Some(&id) = self.field_tag_end_at.get(&tok.end) {
            if let Some(cols) = self.cols.get_mut(id) {
                cols.tag_end = Some(self.cur_chars);
            }
        }

        if tok.kind == TokKind::LBrace {
            self.stack.push(BlockKind::Brace);
        } else if tok.kind == TokKind::LParen {
            let is_block = self.prev.is_some_and(|p| {
                matches!(
                    p.kind,
                    TokKind::Type | TokKind::Info | TokKind::AtServer | TokKind::Import | TokKind::AtDoc
                )
            });
            if is_block {
                self.stack.push(BlockKind::ParenBlock);
            }
        }
        self.prev = Some(tok);
    }

    fn align_fields(&mut self) {
        if self.align_fields.is_empty() {
            return;
        }
        let mut entries: Vec<(usize, usize, usize)> = Vec::new();
        for field in &self.align_fields {
            let cols = &self.cols[field.id];
            let (Some(line), Some(ps), Some(pe)) = (cols.line, cols.type_start, cols.type_end) else { continue };
            if cols.type_start_line != Some(line) || cols.type_end_line != Some(line) {
                continue;
            }
            if let Some(_tag_start) = cols.tag_start {
                if cols.tag_line != Some(line) || cols.tag_end.is_none() {
                    continue;
                }
            }
            if line >= self.lines.len() {
                continue;
            }
            let _ = (ps, pe);
            entries.push((line, field.struct_id, field.id));
        }
        entries.sort_by_key(|e| e.0);

        let mut i = 0usize;
        while i < entries.len() {
            let mut j = i + 1;
            while j < entries.len() {
                let prev = entries[j - 1];
                let next = entries[j];
                if next.1 == prev.1 && next.0 == prev.0 + 1 {
                    j += 1;
                } else {
                    break;
                }
            }
            if j - i >= 2 {
                self.align_group(&entries[i..j]);
            }
            i = j;
        }
    }

    fn align_group(&mut self, group: &[(usize, usize, usize)]) {
        let mut name_width = 0usize;
        let mut type_width = 0usize;
        let mut has_tags = false;
        for &(line, _struct_id, id) in group {
            let cols = &self.cols[id];
            let (Some(ts), Some(te)) = (cols.type_start, cols.type_end) else { continue };
            name_width = name_width.max(ts.saturating_sub(cols.indent_cols));
            type_width = type_width.max(te.saturating_sub(ts));
            if cols.tag_start.is_some() {
                has_tags = true;
            }
            let _ = line;
        }
        for &(line, _struct_id, id) in group {
            let cols = self.cols[id].clone();
            let (Some(ts), Some(te)) = (cols.type_start, cols.type_end) else { continue };
            let chars: Vec<char> = self.lines[line].chars().collect();
            if te > chars.len() || ts > te || cols.indent_cols > ts {
                continue;
            }
            let indent: String = chars[..cols.indent_cols].iter().collect();
            let name_part: String = chars[cols.indent_cols..ts].iter().collect::<String>().trim_end().to_string();
            let type_part: String = chars[ts..te].iter().collect::<String>().trim().to_string();
            let tag_part = match (cols.tag_start, cols.tag_end) {
                (Some(a), Some(b)) if b <= chars.len() && a <= b => chars[a..b].iter().collect::<String>(),
                _ => String::new(),
            };
            let after = cols.tag_end.filter(|_| !tag_part.is_empty()).unwrap_or(te);
            let suffix: String = if after < chars.len() {
                chars[after..].iter().collect::<String>().trim().to_string()
            } else {
                String::new()
            };

            let mut rebuilt = String::new();
            rebuilt.push_str(&indent);
            rebuilt.push_str(&name_part);
            let name_len = name_part.chars().count();
            rebuilt.push_str(&" ".repeat(name_width.saturating_sub(name_len)));
            rebuilt.push_str(&type_part);
            if !tag_part.is_empty() {
                let type_len = type_part.chars().count();
                let pad = type_width.saturating_sub(type_len) + 1;
                rebuilt.push_str(&" ".repeat(pad));
                rebuilt.push_str(&tag_part);
            }
            if !suffix.is_empty() {
                rebuilt.push(' ');
                rebuilt.push_str(&suffix);
            }
            self.lines[line] = rebuilt;
        }
        let _ = has_tags;
    }

    fn finish(mut self) -> Option<String> {
        if !self.cur.is_empty() || self.line_has_content || self.lines.is_empty() {
            self.finish_line();
        }
        while self.lines.last().is_some_and(|l| l.is_empty()) {
            self.lines.pop();
        }
        if self.lines.is_empty() {
            return Some(String::new());
        }
        let mut out = self.lines.join("\n");
        out.push('\n');
        if out == self.src {
            None
        } else {
            Some(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(src: &str) -> String {
        format(src, &FormatOptions { tab_size: 4, insert_spaces: true }).unwrap_or_else(|| src.to_string())
    }

    #[test]
    fn keeps_line_separated_anonymous_fields() {
        let src = "type BaseAdminApi {\n    ApiBaseHeader\n    BaseOperateUser\n}\n";
        assert_eq!(fmt(src), src);
    }

    #[test]
    fn aligns_plain_fields_and_comments() {
        let src = "type Example {\n    Name string `json:\"name\"` // name\n    Age int `json:\"age\"` // age\n}\n";
        let expected = "type Example {\n    Name string `json:\"name\"` // name\n    Age  int    `json:\"age\"` // age\n}\n";
        assert_eq!(fmt(src), expected);
    }

    #[test]
    fn formats_comments_like_goctl() {
        let src = "/*aa*/type /*bb*/T /*cc*/{// type\nName string `json:\"name\"`// name\n}\n";
        let expected = "/*aa*/\ntype /*bb*/ T /*cc*/ { // type\n    Name string `json:\"name\"` // name\n}\n";
        assert_eq!(fmt(src), expected);
    }

    #[test]
    fn expands_one_line_structs_and_services() {
        let src = "type Foo{Name string}\n@server(group: demo)\nservice demo{@handler hi get /hi (Req) returns (Resp)}\n";
        let out = fmt(src);
        assert!(out.contains("type Foo {\n    Name string\n}\n"), "{out}");
        assert!(out.contains("@server (\n"), "{out}");
        assert!(out.contains("    group: demo\n)\n"), "{out}");
        assert!(out.contains("service demo {\n"), "{out}");
        assert!(out.contains("    @handler hi\n"), "{out}");
        assert!(out.contains("    get /hi (Req) returns (Resp)\n"), "{out}");
    }

    #[test]
    fn leaves_broken_files_untouched() {
        assert!(format("type Broken { Name", &FormatOptions { tab_size: 4, insert_spaces: true }).is_none());
    }
}
