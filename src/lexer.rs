//! Lexer for the goctl `.api` language.
//!
//! Ported from the original JetBrains plugin's `Api.flex` (including the
//! `AFTER_HTTP_METHOD` path state, which is handled by the parser here since
//! the made-up tokens carry enough information).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokKind {
    // Keywords
    Syntax,
    Info,
    Map,
    Struct,
    Interface,
    Type,
    Returns,
    Import,
    As,
    Any,
    AtServer,
    AtDoc,
    AtHandler,
    Service,
    // HTTP methods
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
    Connect,
    Options,
    Trace,
    // Symbols
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBrack,
    RBrack,
    Dot,
    Semicolon,
    Comma,
    Star,
    Assign,
    Colon,
    Slash,
    Minus,
    // Other tokens
    Ident,
    Int,
    Ellipsis,
    Duration,
    String,
    RawString,
    LineComment,
    BlockComment,
    BadChar,
}

impl TokKind {
    pub fn is_http_method(self) -> bool {
        matches!(
            self,
            Self::Get
                | Self::Head
                | Self::Post
                | Self::Put
                | Self::Patch
                | Self::Delete
                | Self::Connect
                | Self::Options
                | Self::Trace
        )
    }

    pub fn is_comment(self) -> bool {
        matches!(self, Self::LineComment | Self::BlockComment)
    }

    pub fn is_keyword(self) -> bool {
        matches!(
            self,
            Self::Syntax
                | Self::Info
                | Self::Map
                | Self::Struct
                | Self::Interface
                | Self::Type
                | Self::Returns
                | Self::Import
                | Self::As
                | Self::Any
                | Self::AtServer
                | Self::AtDoc
                | Self::AtHandler
                | Self::Service
        ) || self.is_http_method()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokKind,
    pub start: usize,
    pub end: usize,
}

impl Token {
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }
}

/// Tokenize the whole source. Whitespace is skipped; comments are emitted.
pub fn lex(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];

        // Whitespace
        if b == b' ' || b == b'\t' || b == b'\r' || b == b'\n' || b == 0x0c {
            i += 1;
            continue;
        }

        // Comments
        if b == b'/' && i + 1 < len {
            if bytes[i + 1] == b'/' {
                let start = i;
                i += 2;
                while i < len && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                out.push(Token { kind: TokKind::LineComment, start, end: i });
                continue;
            }
            if bytes[i + 1] == b'*' {
                let start = i;
                i += 2;
                let mut closed = false;
                while i + 1 < len {
                    if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        i += 2;
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !closed {
                    // Consume the rest as an unterminated block comment.
                    i = len;
                }
                out.push(Token { kind: TokKind::BlockComment, start, end: i });
                continue;
            }
        }

        // Strings
        if b == b'"' {
            let start = i;
            i += 1;
            let mut closed = false;
            while i < len {
                let c = bytes[i];
                if c == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if c == b'"' {
                    i += 1;
                    closed = true;
                    break;
                }
                if c == b'\n' || c == b'\r' {
                    break;
                }
                i += 1;
            }
            if closed {
                out.push(Token { kind: TokKind::String, start, end: i });
            } else {
                out.push(Token { kind: TokKind::BadChar, start, end: start + 1 });
                i = start + 1;
            }
            continue;
        }
        if b == b'`' {
            let start = i;
            i += 1;
            while i < len && bytes[i] != b'`' {
                i += 1;
            }
            if i < len {
                i += 1;
                out.push(Token { kind: TokKind::RawString, start, end: i });
            } else {
                out.push(Token { kind: TokKind::BadChar, start, end: start + 1 });
                i = start + 1;
            }
            continue;
        }

        // `interface{}` composite token (must be checked before identifiers).
        if src[i..].starts_with("interface{}") {
            out.push(Token { kind: TokKind::Any, start: i, end: i + 11 });
            i += 11;
            continue;
        }
        // @-keywords
        if b == b'@' {
            let rest = &src[i..];
            if rest.starts_with("@server") {
                out.push(Token { kind: TokKind::AtServer, start: i, end: i + 7 });
                i += 7;
                continue;
            }
            if rest.starts_with("@handler") {
                out.push(Token { kind: TokKind::AtHandler, start: i, end: i + 8 });
                i += 8;
                continue;
            }
            if rest.starts_with("@doc") {
                out.push(Token { kind: TokKind::AtDoc, start: i, end: i + 4 });
                i += 4;
                continue;
            }
            out.push(Token { kind: TokKind::BadChar, start: i, end: i + 1 });
            i += 1;
            continue;
        }

        // Numbers and durations
        if b.is_ascii_digit() {
            let start = i;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let rest = &src[i..];
            let duration_suffix = ["ns", "us", "µs", "ms", "s", "m", "h"]
                .iter()
                .find(|suffix| rest.starts_with(*suffix));
            if let Some(suffix) = duration_suffix {
                i += suffix.len();
                out.push(Token { kind: TokKind::Duration, start, end: i });
            } else {
                out.push(Token { kind: TokKind::Int, start, end: i });
            }
            continue;
        }

        // Identifiers / keywords
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let text = &src[start..i];
            let kind = match text {
                "syntax" => TokKind::Syntax,
                "info" => TokKind::Info,
                "map" => TokKind::Map,
                "struct" => TokKind::Struct,
                "interface" => TokKind::Interface,
                "type" => TokKind::Type,
                "returns" => TokKind::Returns,
                "import" => TokKind::Import,
                "as" => TokKind::As,
                "service" => TokKind::Service,
                "get" => TokKind::Get,
                "head" => TokKind::Head,
                "post" => TokKind::Post,
                "put" => TokKind::Put,
                "patch" => TokKind::Patch,
                "delete" => TokKind::Delete,
                "connect" => TokKind::Connect,
                "options" => TokKind::Options,
                "trace" => TokKind::Trace,
                _ => TokKind::Ident,
            };
            out.push(Token { kind, start, end: i });
            continue;
        }

        // Ellipsis
        if src[i..].starts_with("...") {
            out.push(Token { kind: TokKind::Ellipsis, start: i, end: i + 3 });
            i += 3;
            continue;
        }

        let kind = match b {
            b'(' => Some(TokKind::LParen),
            b')' => Some(TokKind::RParen),
            b'{' => Some(TokKind::LBrace),
            b'}' => Some(TokKind::RBrace),
            b'[' => Some(TokKind::LBrack),
            b']' => Some(TokKind::RBrack),
            b'.' => Some(TokKind::Dot),
            b';' => Some(TokKind::Semicolon),
            b',' => Some(TokKind::Comma),
            b'*' => Some(TokKind::Star),
            b'=' => Some(TokKind::Assign),
            b':' => Some(TokKind::Colon),
            b'/' => Some(TokKind::Slash),
            b'-' => Some(TokKind::Minus),
            _ => None,
        };
        if let Some(kind) = kind {
            out.push(Token { kind, start: i, end: i + 1 });
            i += 1;
            continue;
        }

        // Unknown non-ASCII or symbol: one full character.
        let ch = src[i..].chars().next().map_or(1, char::len_utf8);
        out.push(Token { kind: TokKind::BadChar, start: i, end: i + ch });
        i += ch;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_keywords_paths_and_comments() {
        let src = r#"syntax = "v1"
// header
@server (
    prefix: /user/v1
    timeout: 3s
)
service user-api {
    @handler getUser
    get /users/:id (GetReq) returns (GetResp) // route
}
"#;
        let tokens = lex(src);
        let kinds: Vec<TokKind> = tokens.iter().map(|t| t.kind).collect();
        assert!(kinds.contains(&TokKind::Syntax));
        assert!(kinds.contains(&TokKind::AtServer));
        assert!(kinds.contains(&TokKind::Duration));
        assert!(kinds.contains(&TokKind::Service));
        assert!(kinds.contains(&TokKind::Get));
        assert!(kinds.contains(&TokKind::LineComment));
        assert!(tokens.iter().any(|t| t.text(src) == "user"));
        assert!(tokens.iter().any(|t| t.kind == TokKind::Minus));
        assert!(tokens.iter().any(|t| t.text(src) == "interface") == false);
    }

    #[test]
    fn lexes_interface_any_and_bad_chars() {
        let tokens = lex("interface{} interface $");
        assert_eq!(tokens[0].kind, TokKind::Any);
        assert_eq!(tokens[1].kind, TokKind::Interface);
        assert_eq!(tokens[2].kind, TokKind::BadChar);
    }
}
