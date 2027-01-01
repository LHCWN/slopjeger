// Adapts Pathologist's splice, literal and comment scanning.
// Copyright (c) 2024 trace contributors. See LICENSE-Pathologist and THIRD_PARTY.md.
use std::{borrow::Cow, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Identifier,
    Number,
    Literal,
    HeaderName,
    Punct,
    Invalid,
}

#[derive(Debug)]
pub(super) struct Token {
    pub kind: Kind,
    pub span: Range<usize>,
}

impl Token {
    pub fn spelling<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let raw = &text[self.span.clone()];
        let Some(start) = raw.find('\\') else {
            return Cow::Borrowed(raw);
        };
        let mut logical = raw[..start].to_owned();
        let mut rest = &raw[start..];
        while !rest.is_empty() {
            let end = splice_end(rest, 0);
            if end > 0 {
                rest = &rest[end..];
            } else {
                let ch = rest.chars().next().expect("nonempty token spelling");
                logical.push(ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
        Cow::Owned(logical)
    }

    pub fn is_directive_marker(&self, text: &str) -> bool {
        self.kind == Kind::Punct && matches!(self.spelling(text).as_ref(), "#" | "%:")
    }
}

pub(super) struct Line {
    pub span: Range<usize>,
    pub spliced: bool,
    pub invalid: bool,
    pub tokens: Vec<Token>,
}

pub(super) struct Lexer<'a> {
    text: &'a str,
    pos: usize,
    end: usize,
    spliced: bool,
    first_splice: Option<usize>,
}

impl<'a> Lexer<'a> {
    pub fn new(text: &'a str) -> Self {
        let pos = if text.starts_with('\u{feff}') { 3 } else { 0 };
        Self {
            text,
            pos,
            end: pos,
            spliced: false,
            first_splice: None,
        }
    }

    pub fn next_line(&mut self, mut tokens: Vec<Token>) -> Option<Line> {
        if self.pos == self.text.len() {
            return None;
        }
        tokens.clear();
        self.spliced = false;
        let start = self.pos;
        let mut invalid = false;
        self.skip_splices();
        while let Some(ch) = self.peek(0) {
            if ch == '\n' {
                self.take();
                break;
            }
            if ch.is_ascii_whitespace() {
                self.take();
                continue;
            }
            if ch == '/' && self.peek(1) == Some('/') {
                while self.peek(0).is_some_and(|current| current != '\n') {
                    self.take();
                }
                continue;
            }
            if ch == '/' && self.peek(1) == Some('*') {
                self.take();
                self.take();
                loop {
                    match (self.take(), self.peek(0)) {
                        (Some('*'), Some('/')) => {
                            self.take();
                            break;
                        }
                        (None, _) => {
                            invalid = true;
                            break;
                        }
                        _ => {}
                    }
                }
                continue;
            }
            let token_start = self.pos;
            self.first_splice = None;
            let kind = if matches!(ch, '<' | '"')
                && matches!(tokens.as_slice(), [hash, keyword]
                    if hash.is_directive_marker(self.text)
                        && keyword.spelling(self.text) == "include")
            {
                self.header_name(if ch == '<' { '>' } else { '"' })
            } else {
                self.token(ch)
            };
            let span = token_start..self.end;
            let token = Token { kind, span };
            // Directive names can be read logically without rewriting source tokens.
            let split = self.first_splice.is_some_and(|at| at < token.span.end);
            invalid |= kind == Kind::Invalid
                || split
                    && !(tokens.is_empty() && token.is_directive_marker(self.text)
                        || matches!(tokens.as_slice(), [hash]
                            if kind == Kind::Identifier && hash.is_directive_marker(self.text)));
            tokens.push(token);
        }
        Some(Line {
            span: start..self.pos,
            spliced: self.spliced,
            invalid,
            tokens,
        })
    }

    fn header_name(&mut self, closer: char) -> Kind {
        self.take();
        while self.peek(0).is_some_and(|ch| ch != '\n' && ch != '\r') {
            if self.take() == Some(closer) {
                return Kind::HeaderName;
            }
        }
        Kind::Invalid
    }

    fn token(&mut self, ch: char) -> Kind {
        if let Some((prefix, quote, raw)) = self.literal_prefix(ch) {
            for _ in 0..prefix {
                self.take();
            }
            let valid = if raw {
                self.raw_string()
            } else {
                self.quoted(quote)
            };
            if valid {
                if self.peek(0).is_some_and(ident_start) {
                    self.identifier();
                }
                return Kind::Literal;
            }
            return Kind::Invalid;
        }
        if ident_start(ch) {
            self.identifier();
            return Kind::Identifier;
        }
        if ch.is_ascii_digit() || ch == '.' && self.peek(1).is_some_and(|c| c.is_ascii_digit()) {
            let mut previous = self.take().unwrap();
            while let Some(ch) = self.peek(0) {
                if ch == '.'
                    || ident_continue(ch)
                    || (ch == '\'' && self.peek(1).is_some_and(ident_continue))
                    || (matches!(previous, 'e' | 'E' | 'p' | 'P') && matches!(ch, '+' | '-'))
                {
                    previous = self.take().unwrap();
                } else {
                    break;
                }
            }
            return Kind::Number;
        }
        self.take();
        match ch {
            ':' | '#' if self.peek(0) == Some(ch) => {
                self.take();
                Kind::Punct
            }
            '%' if self.peek(0) == Some(':') => {
                self.take();
                Kind::Punct
            }
            '?' if self.peek(0) == Some('?')
                && self.peek(1).is_some_and(|c| "=/\'()!<>-".contains(c)) =>
            {
                Kind::Invalid
            }
            '{' | '}' | '[' | ']' | '(' | ')' | ';' | ':' | ',' | '.' | '?' | '~' | '!' | '+'
            | '-' | '*' | '/' | '%' | '^' | '&' | '|' | '=' | '<' | '>' | '#' => Kind::Punct,
            _ => Kind::Invalid,
        }
    }

    fn identifier(&mut self) {
        while self.peek(0).is_some_and(ident_continue) {
            self.take();
        }
    }

    fn literal_prefix(&self, ch: char) -> Option<(usize, char, bool)> {
        if matches!(ch, '\'' | '"') {
            return Some((0, ch, false));
        }
        let encoding = match (ch, self.peek(1)) {
            ('u', Some('8')) => 2,
            ('u' | 'U' | 'L', _) => 1,
            ('R', _) => 0,
            _ => return None,
        };
        match self.peek(encoding)? {
            'R' if self.peek(encoding + 1) == Some('"') => Some((encoding + 1, '"', true)),
            quote @ ('\'' | '"') if encoding != 0 => Some((encoding, quote, false)),
            _ => None,
        }
    }

    fn quoted(&mut self, quote: char) -> bool {
        self.take();
        while let Some(ch) = self.peek(0) {
            match ch {
                '\n' | '\r' => return false,
                '\\' => {
                    self.take();
                    if self.peek(0).is_some_and(|c| c != '\n' && c != '\r') {
                        self.take();
                    }
                }
                ch if ch == quote => {
                    self.take();
                    return true;
                }
                _ => {
                    self.take();
                }
            }
        }
        false
    }

    fn raw_string(&mut self) -> bool {
        let rest = &self.text[self.pos + 1..];
        let Some(delim_end) = rest.bytes().take(17).position(|b| b == b'(') else {
            self.take();
            return false;
        };
        if !rest.as_bytes()[..delim_end]
            .iter()
            .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b')' | b'\\'))
        {
            self.take();
            return false;
        }
        let closer = format!("){}\"", &rest[..delim_end]);
        if let Some(body_len) = rest[delim_end + 1..].find(&closer) {
            self.pos += 1 + delim_end + 1 + body_len + closer.len();
            self.end = self.pos;
            self.skip_splices();
            true
        } else {
            self.pos = self.text.len();
            self.end = self.pos;
            false
        }
    }

    fn peek(&self, offset: usize) -> Option<char> {
        let mut pos = self.pos;
        for _ in 0..offset {
            pos += self.text[pos..].chars().next()?.len_utf8();
            pos = splice_end(self.text, pos);
        }
        self.text[pos..].chars().next()
    }

    fn take(&mut self) -> Option<char> {
        let ch = self.peek(0)?;
        self.end = self.pos + ch.len_utf8();
        self.pos = self.end;
        // Leave trailing splices for the next logical line after a physical LF.
        if ch != '\n' {
            self.skip_splices();
        }
        Some(ch)
    }

    fn skip_splices(&mut self) {
        let next = splice_end(self.text, self.pos);
        if next != self.pos {
            self.spliced = true;
            self.first_splice.get_or_insert(self.pos);
        }
        self.pos = next;
    }
}

pub(super) fn ident_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

pub(super) fn ident_continue(ch: char) -> bool {
    ident_start(ch) || ch.is_alphanumeric()
}

pub(super) fn splice_end(text: &str, mut pos: usize) -> usize {
    let bytes = text.as_bytes();
    while bytes.get(pos) == Some(&b'\\') {
        let mut end = pos + 1;
        while matches!(bytes.get(end), Some(b' ' | b'\t' | b'\x0b' | b'\x0c')) {
            end += 1;
        }
        if bytes.get(end) == Some(&b'\r') {
            end += 1;
        }
        if bytes.get(end) != Some(&b'\n') {
            break;
        }
        pos = end + 1;
    }
    pos
}
