use js_common::{AtomTable, Span};

use crate::token::{Token, TokenKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexError {
    pub message: String,
    pub span: Span,
}

pub struct Lexer<'src, 'atom> {
    src: &'src str,
    bytes: &'src [u8],
    pos: usize,
    atoms: &'atom mut AtomTable,
    template_braces: Vec<usize>,
    can_start_regex: bool,
    next_legacy_octal: bool,
    next_use_strict_literal: bool,
    next_escaped_ident: bool,
}

impl<'src, 'atom> Lexer<'src, 'atom> {
    pub fn new(src: &'src str, atoms: &'atom mut AtomTable) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            atoms,
            template_braces: Vec::new(),
            can_start_regex: true,
            next_legacy_octal: false,
            next_use_strict_literal: false,
            next_escaped_ident: false,
        }
    }

    pub fn tokenize(mut self) -> Result<Vec<Token>, LexError> {
        let mut tokens = Vec::new();
        loop {
            let tok = self.next_token()?;
            let is_eof = tok.kind == TokenKind::Eof;
            tokens.push(tok);
            if is_eof {
                break;
            }
        }
        Ok(tokens)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn advance_byte(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_whitespace_and_comments(&mut self) -> Result<bool, LexError> {
        let mut saw_newline = false;
        while self.pos < self.src.len() {
            let b = self.bytes[self.pos];
            match b {
                b' ' | b'\t' | 0x0B | 0x0C => {
                    self.pos += 1;
                }
                b'\n' => {
                    saw_newline = true;
                    self.pos += 1;
                }
                b'\r' => {
                    saw_newline = true;
                    if self.peek_at(1) == Some(b'\n') {
                        self.pos += 2;
                    } else {
                        self.pos += 1;
                    }
                }
                b'/' if self.peek_at(1) == Some(b'/') => {
                    self.pos += 2;
                    while self.pos < self.src.len() {
                        let ch = self.src[self.pos..].chars().next().unwrap();
                        if is_line_terminator(ch) {
                            break;
                        }
                        self.pos += ch.len_utf8();
                    }
                }
                b'/' if self.peek_at(1) == Some(b'*') => {
                    let start = self.pos as u32;
                    self.pos += 2;
                    let mut closed = false;
                    while self.pos < self.src.len() {
                        let ch = self.src[self.pos..].chars().next().unwrap();
                        if is_line_terminator(ch) {
                            saw_newline = true;
                        }
                        if ch == '*' && self.peek_at(1) == Some(b'/') {
                            self.pos += 2;
                            closed = true;
                            break;
                        }
                        self.pos += ch.len_utf8();
                    }
                    if !closed {
                        return Err(LexError {
                            message: "unterminated block comment".into(),
                            span: Span::new(start, self.pos as u32),
                        });
                    }
                }
                _ => {
                    let ch = self.src[self.pos..].chars().next().unwrap();
                    if is_line_terminator(ch) {
                        saw_newline = true;
                        self.pos += ch.len_utf8();
                    } else if is_ecmascript_whitespace(ch) {
                        self.pos += ch.len_utf8();
                    } else {
                        break;
                    }
                }
            }
        }
        Ok(saw_newline)
    }

    pub fn next_token(&mut self) -> Result<Token, LexError> {
        let had_newline = self.skip_whitespace_and_comments()?;
        let start = self.pos as u32;
        self.next_legacy_octal = false;
        self.next_use_strict_literal = false;
        self.next_escaped_ident = false;

        let Some(b) = self.peek() else {
            return Ok(Token::new(
                TokenKind::Eof,
                Span::new(start, start),
                had_newline,
            ));
        };

        let kind = match b {
            b'(' => {
                self.pos += 1;
                TokenKind::LParen
            }
            b')' => {
                self.pos += 1;
                TokenKind::RParen
            }
            b'{' => {
                self.pos += 1;
                if let Some(depth) = self.template_braces.last_mut() {
                    *depth += 1;
                }
                TokenKind::LBrace
            }
            b'}' => {
                self.pos += 1;
                if let Some(depth) = self.template_braces.last_mut() {
                    if *depth == 0 {
                        self.template_braces.pop();
                        self.lex_template(false, start)?
                    } else {
                        *depth -= 1;
                        TokenKind::RBrace
                    }
                } else {
                    TokenKind::RBrace
                }
            }
            b'[' => {
                self.pos += 1;
                TokenKind::LBracket
            }
            b']' => {
                self.pos += 1;
                TokenKind::RBracket
            }
            b',' => {
                self.pos += 1;
                TokenKind::Comma
            }
            b';' => {
                self.pos += 1;
                TokenKind::Semicolon
            }
            b':' => {
                self.pos += 1;
                TokenKind::Colon
            }
            b'.' => {
                if matches!(self.peek_at(1), Some(b'0'..=b'9')) {
                    self.lex_number(start)?
                } else {
                    self.pos += 1;
                    if self.peek() == Some(b'.') && self.peek_at(1) == Some(b'.') {
                        self.pos += 2;
                        TokenKind::DotDotDot
                    } else {
                        TokenKind::Dot
                    }
                }
            }
            b'~' => {
                self.pos += 1;
                TokenKind::Tilde
            }
            b'?' => {
                self.pos += 1;
                if self.peek() == Some(b'?') {
                    self.pos += 1;
                    if self.peek() == Some(b'=') {
                        self.pos += 1;
                        TokenKind::NullishAssign
                    } else {
                        TokenKind::Nullish
                    }
                } else if self.peek() == Some(b'.') && !matches!(self.peek_at(1), Some(b'0'..=b'9'))
                {
                    self.pos += 1;
                    TokenKind::QuestionDot
                } else {
                    TokenKind::Question
                }
            }
            b'+' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'+') => {
                        self.pos += 1;
                        TokenKind::PlusPlus
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::PlusAssign
                    }
                    _ => TokenKind::Plus,
                }
            }
            b'-' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'-') => {
                        self.pos += 1;
                        TokenKind::MinusMinus
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::MinusAssign
                    }
                    _ => TokenKind::Minus,
                }
            }
            b'*' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'*') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::StarStarAssign
                        } else {
                            TokenKind::StarStar
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::StarAssign
                    }
                    _ => TokenKind::Star,
                }
            }
            b'/' => {
                if self.can_start_regex {
                    self.lex_regex(start)?
                } else {
                    self.pos += 1;
                    if self.peek() == Some(b'=') {
                        self.pos += 1;
                        TokenKind::SlashAssign
                    } else {
                        TokenKind::Slash
                    }
                }
            }
            b'%' => {
                self.pos += 1;
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    TokenKind::PercentAssign
                } else {
                    TokenKind::Percent
                }
            }
            b'^' => {
                self.pos += 1;
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    TokenKind::BitXorAssign
                } else {
                    TokenKind::BitXor
                }
            }
            b'&' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'&') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::AndAssign
                        } else {
                            TokenKind::And
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::BitAndAssign
                    }
                    _ => TokenKind::BitAnd,
                }
            }
            b'|' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'|') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::OrAssign
                        } else {
                            TokenKind::Or
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::BitOrAssign
                    }
                    _ => TokenKind::BitOr,
                }
            }
            b'=' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'>') => {
                        self.pos += 1;
                        TokenKind::Arrow
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::StrictEq
                        } else {
                            TokenKind::Eq
                        }
                    }
                    _ => TokenKind::Assign,
                }
            }
            b'!' => {
                self.pos += 1;
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    if self.peek() == Some(b'=') {
                        self.pos += 1;
                        TokenKind::StrictNotEq
                    } else {
                        TokenKind::NotEq
                    }
                } else {
                    TokenKind::Bang
                }
            }
            b'<' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'<') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::ShlAssign
                        } else {
                            TokenKind::Shl
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::Le
                    }
                    _ => TokenKind::Lt,
                }
            }
            b'>' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'>') => {
                        self.pos += 1;
                        if self.peek() == Some(b'>') {
                            self.pos += 1;
                            if self.peek() == Some(b'=') {
                                self.pos += 1;
                                TokenKind::UShrAssign
                            } else {
                                TokenKind::UShr
                            }
                        } else if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::ShrAssign
                        } else {
                            TokenKind::Shr
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::Ge
                    }
                    _ => TokenKind::Gt,
                }
            }
            b'#' => {
                self.pos += 1;
                let name_start = self.pos;
                if !is_ident_start_char(self.src[self.pos..].chars().next())
                    && self.peek() != Some(b'\\')
                {
                    return Err(LexError {
                        message: "expected identifier after '#'".into(),
                        span: Span::new(start, self.pos as u32),
                    });
                }
                let name = match self.scan_identifier_name() {
                    Ok(name) => name,
                    Err(err) => {
                        if self.pos == name_start {
                            return Err(LexError {
                                message: "expected identifier after '#'".into(),
                                span: Span::new(start, self.pos as u32),
                            });
                        }
                        return Err(err);
                    }
                };
                let mut mangled = String::with_capacity(name.len() + 2);
                mangled.push('\0');
                mangled.push('#');
                mangled.push_str(&name);
                TokenKind::PrivateIdent(self.atoms.intern(&mangled))
            }
            b'\'' | b'"' => self.lex_string(b, start)?,
            b'`' => {
                self.pos += 1;
                self.lex_template(true, start)?
            }
            b'0'..=b'9' => self.lex_number(start)?,
            b'\\' if self.peek_at(1) == Some(b'u') => self.lex_ident_or_keyword()?,
            _ if is_ident_start_char(self.src[self.pos..].chars().next()) => {
                self.lex_ident_or_keyword()?
            }
            _ => {
                let ch = self.src[self.pos..].chars().next().unwrap();
                self.pos += ch.len_utf8();
                return Err(LexError {
                    message: format!("unexpected character {:?}", ch),
                    span: Span::new(start, self.pos as u32),
                });
            }
        };

        self.can_start_regex = matches!(
            kind,
            TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::LBrace
                | TokenKind::Comma
                | TokenKind::Semicolon
                | TokenKind::Colon
                | TokenKind::Question
                | TokenKind::Arrow
                | TokenKind::Assign
                | TokenKind::PlusAssign
                | TokenKind::MinusAssign
                | TokenKind::StarAssign
                | TokenKind::StarStarAssign
                | TokenKind::SlashAssign
                | TokenKind::PercentAssign
                | TokenKind::BitAndAssign
                | TokenKind::BitOrAssign
                | TokenKind::BitXorAssign
                | TokenKind::ShlAssign
                | TokenKind::ShrAssign
                | TokenKind::UShrAssign
                | TokenKind::AndAssign
                | TokenKind::OrAssign
                | TokenKind::NullishAssign
                | TokenKind::Plus
                | TokenKind::Minus
                | TokenKind::Star
                | TokenKind::StarStar
                | TokenKind::Slash
                | TokenKind::Percent
                | TokenKind::Bang
                | TokenKind::Tilde
                | TokenKind::BitAnd
                | TokenKind::BitOr
                | TokenKind::BitXor
                | TokenKind::Shl
                | TokenKind::Shr
                | TokenKind::UShr
                | TokenKind::Eq
                | TokenKind::NotEq
                | TokenKind::StrictEq
                | TokenKind::StrictNotEq
                | TokenKind::Lt
                | TokenKind::Le
                | TokenKind::Gt
                | TokenKind::Ge
                | TokenKind::And
                | TokenKind::Or
                | TokenKind::Nullish
                | TokenKind::Return
                | TokenKind::Throw
                | TokenKind::Case
                | TokenKind::In
                | TokenKind::InstanceOf
                | TokenKind::TypeOf
                | TokenKind::Void
                | TokenKind::Delete
                | TokenKind::New
                | TokenKind::Await
                | TokenKind::Yield
                | TokenKind::TemplateHead { .. }
                | TokenKind::TemplateMiddle { .. }
        );

        let mut token = Token::with_flags(
            kind,
            Span::new(start, self.pos as u32),
            had_newline,
            self.next_legacy_octal,
            self.next_use_strict_literal,
        );
        token.escaped_ident = self.next_escaped_ident;
        Ok(token)
    }

    fn lex_regex(&mut self, start: u32) -> Result<TokenKind, LexError> {
        self.pos += 1; // opening '/'
        let pat_start = self.pos;
        let mut in_class = false;
        let mut closed = false;
        while let Some(b) = self.peek() {
            if b >= 0x80 {
                let ch = self.src[self.pos..].chars().next().unwrap();
                if is_line_terminator(ch) {
                    break;
                }
                self.pos += ch.len_utf8();
                continue;
            }
            if b == b'\n' || b == b'\r' {
                break;
            }
            if b == b'\\' {
                self.pos += 1;
                if self.peek().is_some() {
                    let ch = self.src[self.pos..].chars().next().unwrap();
                    self.pos += ch.len_utf8();
                }
                continue;
            }
            if b == b'[' {
                in_class = true;
                self.pos += 1;
                continue;
            }
            if b == b']' && in_class {
                in_class = false;
                self.pos += 1;
                continue;
            }
            if b == b'/' && !in_class {
                closed = true;
                break;
            }
            let ch = self.src[self.pos..].chars().next().unwrap();
            self.pos += ch.len_utf8();
        }
        if !closed {
            return Err(LexError {
                message: "unterminated regular expression literal".into(),
                span: Span::new(start, self.pos as u32),
            });
        }
        let pattern_str = &self.src[pat_start..self.pos];
        self.pos += 1; // closing '/'
        let flags_start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphabetic() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let flags_str = &self.src[flags_start..self.pos];
        let pattern = self.atoms.intern(pattern_str);
        let flags = self.atoms.intern(flags_str);
        Ok(TokenKind::RegExp { pattern, flags })
    }

    fn lex_string(&mut self, quote: u8, start: u32) -> Result<TokenKind, LexError> {
        self.pos += 1;
        let mut buf = String::new();
        let mut had_escape = false;
        let mut legacy_octal = false;
        while let Some(b) = self.peek() {
            if b == quote {
                self.pos += 1;
                if legacy_octal {
                    self.next_legacy_octal = true;
                }
                if !had_escape && buf == "use strict" {
                    self.next_use_strict_literal = true;
                }
                let atom = self.atoms.intern(&buf);
                return Ok(TokenKind::String(atom));
            }
            if b == b'\n' || b == b'\r' {
                return Err(LexError {
                    message: "unterminated string literal".into(),
                    span: Span::new(start, self.pos as u32),
                });
            }
            if b == b'\\' {
                had_escape = true;
                self.pos += 1;
                let esc = self.advance_byte().ok_or_else(|| LexError {
                    message: "unterminated escape sequence".into(),
                    span: Span::new(start, self.pos as u32),
                })?;
                match esc {
                    b'n' => buf.push('\n'),
                    b'r' => buf.push('\r'),
                    b't' => buf.push('\t'),
                    b'\\' => buf.push('\\'),
                    b'\'' => buf.push('\''),
                    b'"' => buf.push('"'),
                    b'0' => {
                        if matches!(self.peek(), Some(b'0'..=b'9')) {
                            legacy_octal = true;
                        }
                        buf.push('\0');
                    }
                    b'x' => {
                        let ch = self.lex_hex_escape(2, start)?;
                        buf.push(ch);
                    }
                    b'u' => {
                        if self.peek() == Some(b'{') {
                            self.pos += 1;
                            let code_start = self.pos;
                            while let Some(h) = self.peek() {
                                if h == b'}' {
                                    break;
                                }
                                self.pos += 1;
                            }
                            if self.peek() != Some(b'}') {
                                return Err(LexError {
                                    message: "unterminated unicode escape".into(),
                                    span: Span::new(start, self.pos as u32),
                                });
                            }
                            let hex = &self.src[code_start..self.pos];
                            self.pos += 1;
                            let code = u32::from_str_radix(hex, 16).map_err(|_| LexError {
                                message: "invalid unicode escape".into(),
                                span: Span::new(start, self.pos as u32),
                            })?;
                            let ch = char::from_u32(code).ok_or_else(|| LexError {
                                message: "unicode code point out of range".into(),
                                span: Span::new(start, self.pos as u32),
                            })?;
                            buf.push(ch);
                        } else {
                            let ch = self.lex_hex_escape(4, start)?;
                            buf.push(ch);
                        }
                    }
                    other => {
                        if other.is_ascii_digit() {
                            legacy_octal = true;
                        }
                        buf.push(other as char);
                    }
                }
            } else {
                let ch = self.src[self.pos..].chars().next().unwrap();
                self.pos += ch.len_utf8();
                buf.push(ch);
            }
        }
        Err(LexError {
            message: "unterminated string literal".into(),
            span: Span::new(start, self.pos as u32),
        })
    }

    fn lex_hex_escape(&mut self, digits: usize, start: u32) -> Result<char, LexError> {
        let end = self.pos + digits;
        if end > self.bytes.len() {
            return Err(LexError {
                message: "incomplete hex escape".into(),
                span: Span::new(start, self.bytes.len() as u32),
            });
        }
        let hex = &self.src[self.pos..end];
        self.pos = end;
        let code = u32::from_str_radix(hex, 16).map_err(|_| LexError {
            message: "invalid hex escape".into(),
            span: Span::new(start, self.pos as u32),
        })?;
        char::from_u32(code).ok_or_else(|| LexError {
            message: "invalid code point in escape".into(),
            span: Span::new(start, self.pos as u32),
        })
    }

    fn lex_number(&mut self, start: u32) -> Result<TokenKind, LexError> {
        let mut legacy_octal = false;
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            // Leading-dot decimal literal: `.5`, `.5e2`.
            is_float = true;
            self.pos += 1;
            while matches!(self.peek(), Some(b'0'..=b'9' | b'_')) {
                self.pos += 1;
            }
        } else {
            if self.peek() == Some(b'0') {
                if matches!(self.peek_at(1), Some(b'x' | b'X')) {
                    return self.lex_radix(16, "0x", start);
                }
                if matches!(self.peek_at(1), Some(b'b' | b'B')) {
                    return self.lex_radix(2, "0b", start);
                }
                if matches!(self.peek_at(1), Some(b'o' | b'O')) {
                    return self.lex_radix(8, "0o", start);
                }
                if matches!(self.peek_at(1), Some(b'0'..=b'9')) {
                    legacy_octal = true;
                }
            }

            while matches!(self.peek(), Some(b'0'..=b'9' | b'_')) {
                self.pos += 1;
            }
            if self.peek() == Some(b'.') {
                // `1.` and `1.5` are both decimal literals; a second dot is
                // left for property access (`1..toString()`).
                is_float = true;
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9' | b'_')) {
                    self.pos += 1;
                }
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9' | b'_')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(LexError {
                    message: "expected exponent digits".into(),
                    span: Span::new(start, self.pos as u32),
                });
            }
        }

        if legacy_octal {
            self.next_legacy_octal = true;
        }
        let raw = self.src[start as usize..self.pos].replace('_', "");
        if self.peek() == Some(b'n') {
            self.pos += 1;
            if is_float {
                return Err(LexError {
                    message: "Invalid BigInt literal".into(),
                    span: Span::new(start, self.pos as u32),
                });
            }
            let atom = self.atoms.intern(&raw);
            return Ok(TokenKind::BigInt(atom));
        }
        if !is_float {
            if let Ok(i) = raw.parse::<i32>() {
                return Ok(TokenKind::Int(i));
            }
        }
        let mut normalized = raw;
        if normalized.starts_with('.') {
            normalized.insert(0, '0');
        }
        if let Some(dot) = normalized.find('.') {
            if dot + 1 == normalized.len()
                || matches!(normalized.as_bytes().get(dot + 1), Some(b'e' | b'E'))
            {
                normalized.insert(dot + 1, '0');
            }
        }
        let n = normalized.parse::<f64>().map_err(|_| LexError {
            message: format!("invalid number literal {normalized:?}"),
            span: Span::new(start, self.pos as u32),
        })?;
        Ok(TokenKind::Number(n))
    }

    fn lex_radix(&mut self, radix: u32, prefix: &str, start: u32) -> Result<TokenKind, LexError> {
        self.pos += 2;
        let digits_start = self.pos;
        while let Some(b) = self.peek() {
            let ok = match radix {
                16 => b.is_ascii_hexdigit() || b == b'_',
                8 => matches!(b, b'0'..=b'7' | b'_'),
                2 => matches!(b, b'0' | b'1' | b'_'),
                _ => false,
            };
            if ok {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == digits_start {
            return Err(LexError {
                message: format!("expected digits after {prefix}"),
                span: Span::new(start, self.pos as u32),
            });
        }
        let raw = self.src[digits_start..self.pos].replace('_', "");
        if self.peek() == Some(b'n') {
            self.pos += 1;
            let full = format!("{prefix}{raw}");
            let atom = self.atoms.intern(&full);
            return Ok(TokenKind::BigInt(atom));
        }
        let val = u64::from_str_radix(&raw, radix).map_err(|_| LexError {
            message: "invalid radix literal".into(),
            span: Span::new(start, self.pos as u32),
        })?;
        if let Ok(i) = i32::try_from(val) {
            Ok(TokenKind::Int(i))
        } else {
            Ok(TokenKind::Number(val as f64))
        }
    }

    fn scan_identifier_name(&mut self) -> Result<String, LexError> {
        let start = self.pos;
        let mut out = String::new();
        let mut first = true;
        loop {
            let Some(ch) = self.src[self.pos..].chars().next() else {
                break;
            };
            if ch == '\\' {
                let esc_start = self.pos as u32;
                self.pos += 1;
                if self.peek() != Some(b'u') {
                    return Err(LexError {
                        message: "invalid unicode escape in identifier".into(),
                        span: Span::new(esc_start, self.pos as u32),
                    });
                }
                self.pos += 1;
                let code = self.lex_unicode_escape_code(esc_start)?;
                let Some(decoded) = char::from_u32(code) else {
                    return Err(LexError {
                        message: "invalid unicode escape in identifier".into(),
                        span: Span::new(esc_start, self.pos as u32),
                    });
                };
                let valid = if first {
                    is_ident_start_char(Some(decoded))
                } else {
                    is_ident_continue(decoded)
                };
                if !valid {
                    return Err(LexError {
                        message: "invalid identifier character in unicode escape".into(),
                        span: Span::new(esc_start, self.pos as u32),
                    });
                }
                out.push(decoded);
                first = false;
            } else if (first && is_ident_start_char(Some(ch))) || (!first && is_ident_continue(ch))
            {
                out.push(ch);
                self.pos += ch.len_utf8();
                first = false;
            } else {
                break;
            }
        }
        if first && self.pos == start {
            return Err(LexError {
                message: "expected identifier".into(),
                span: Span::new(start as u32, self.pos as u32),
            });
        }
        Ok(out)
    }

    fn lex_ident_or_keyword(&mut self) -> Result<TokenKind, LexError> {
        let start = self.pos;
        let mut text: Option<String> = None;
        let mut first = true;
        loop {
            let Some(ch) = self.src[self.pos..].chars().next() else {
                break;
            };
            if ch == '\\' {
                let esc_start = self.pos as u32;
                self.pos += 1;
                if self.peek() != Some(b'u') {
                    return Err(LexError {
                        message: "invalid unicode escape in identifier".into(),
                        span: Span::new(esc_start, self.pos as u32),
                    });
                }
                self.pos += 1;
                let code = self.lex_unicode_escape_code(esc_start)?;
                let Some(decoded) = char::from_u32(code) else {
                    return Err(LexError {
                        message: "invalid unicode escape in identifier".into(),
                        span: Span::new(esc_start, self.pos as u32),
                    });
                };
                let valid = if first {
                    is_ident_start_char(Some(decoded))
                } else {
                    is_ident_continue(decoded)
                };
                if !valid {
                    return Err(LexError {
                        message: "invalid identifier character in unicode escape".into(),
                        span: Span::new(esc_start, self.pos as u32),
                    });
                }
                let buf =
                    text.get_or_insert_with(|| self.src[start..esc_start as usize].to_string());
                buf.push(decoded);
                first = false;
            } else if (first && is_ident_start_char(Some(ch))) || (!first && is_ident_continue(ch))
            {
                if let Some(buf) = text.as_mut() {
                    buf.push(ch);
                }
                self.pos += ch.len_utf8();
                first = false;
            } else {
                break;
            }
        }
        if let Some(text) = text {
            self.next_escaped_ident = true;
            return Ok(TokenKind::Ident(self.atoms.intern(&text)));
        }
        let slice = &self.src[start..self.pos];
        Ok(match slice {
            "let" => TokenKind::Let,
            "const" => TokenKind::Const,
            "var" => TokenKind::Var,
            "function" => TokenKind::Function,
            "return" => TokenKind::Return,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "while" => TokenKind::While,
            "do" => TokenKind::Do,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "instanceof" => TokenKind::InstanceOf,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "switch" => TokenKind::Switch,
            "case" => TokenKind::Case,
            "default" => TokenKind::Default,
            "throw" => TokenKind::Throw,
            "try" => TokenKind::Try,
            "catch" => TokenKind::Catch,
            "finally" => TokenKind::Finally,
            "new" => TokenKind::New,
            "delete" => TokenKind::Delete,
            "void" => TokenKind::Void,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            "null" => TokenKind::Null,
            "undefined" => TokenKind::Undefined,
            "typeof" => TokenKind::TypeOf,
            "this" => TokenKind::This,
            "class" => TokenKind::Class,
            "extends" => TokenKind::Extends,
            "super" => TokenKind::Super,
            "await" => TokenKind::Await,
            "yield" => TokenKind::Yield,
            "import" => TokenKind::Import,
            "export" => TokenKind::Export,
            _ => TokenKind::Ident(self.atoms.intern(slice)),
        })
    }

    fn lex_unicode_escape_code(&mut self, start: u32) -> Result<u32, LexError> {
        if self.peek() == Some(b'{') {
            self.pos += 1;
            let digits_start = self.pos;
            let mut value = 0u32;
            let mut overflow = false;
            while let Some(b) = self.peek() {
                if b == b'}' {
                    break;
                }
                if !b.is_ascii_hexdigit() {
                    return Err(LexError {
                        message: "invalid unicode escape".into(),
                        span: Span::new(start, self.pos as u32),
                    });
                }
                let digit = (b as char).to_digit(16).unwrap();
                self.pos += 1;
                match value.checked_mul(16).and_then(|v| v.checked_add(digit)) {
                    Some(v) => value = v,
                    None => overflow = true,
                }
            }
            if self.peek() != Some(b'}') || self.pos == digits_start {
                return Err(LexError {
                    message: "unterminated unicode escape".into(),
                    span: Span::new(start, self.pos as u32),
                });
            }
            self.pos += 1;
            if overflow || value > 0x10_FFFF {
                return Err(LexError {
                    message: "unicode code point out of range".into(),
                    span: Span::new(start, self.pos as u32),
                });
            }
            Ok(value)
        } else {
            let mut value = 0u32;
            for _ in 0..4 {
                let Some(b) = self.peek() else {
                    return Err(LexError {
                        message: "incomplete unicode escape".into(),
                        span: Span::new(start, self.pos as u32),
                    });
                };
                if !b.is_ascii_hexdigit() {
                    return Err(LexError {
                        message: "invalid unicode escape".into(),
                        span: Span::new(start, self.pos as u32),
                    });
                }
                let digit = (b as char).to_digit(16).unwrap();
                self.pos += 1;
                value = (value << 4) | digit;
            }
            Ok(value)
        }
    }

    fn lex_template(&mut self, is_head: bool, start: u32) -> Result<TokenKind, LexError> {
        let raw_start = self.pos;
        let mut buf = String::new();
        let mut legacy_octal = false;
        while let Some(b) = self.peek() {
            if b == b'`' {
                let raw_end = self.pos;
                self.pos += 1;
                if legacy_octal {
                    self.next_legacy_octal = true;
                }
                let raw_norm = self.src[raw_start..raw_end]
                    .replace("\r\n", "\n")
                    .replace('\r', "\n");
                let cooked = self.atoms.intern(&buf);
                let raw = self.atoms.intern(&raw_norm);
                return Ok(if is_head {
                    TokenKind::TemplateNoSub { cooked, raw }
                } else {
                    TokenKind::TemplateTail { cooked, raw }
                });
            }
            if b == b'$' && self.peek_at(1) == Some(b'{') {
                let raw_end = self.pos;
                self.pos += 2;
                if legacy_octal {
                    self.next_legacy_octal = true;
                }
                self.template_braces.push(0);
                let raw_norm = self.src[raw_start..raw_end]
                    .replace("\r\n", "\n")
                    .replace('\r', "\n");
                let cooked = self.atoms.intern(&buf);
                let raw = self.atoms.intern(&raw_norm);
                return Ok(if is_head {
                    TokenKind::TemplateHead { cooked, raw }
                } else {
                    TokenKind::TemplateMiddle { cooked, raw }
                });
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = self.advance_byte().ok_or_else(|| LexError {
                    message: "unterminated template escape".into(),
                    span: Span::new(start, self.pos as u32),
                })?;
                match esc {
                    b'n' => buf.push('\n'),
                    b'r' => buf.push('\r'),
                    b't' => buf.push('\t'),
                    b'\\' => buf.push('\\'),
                    b'`' => buf.push('`'),
                    b'$' => buf.push('$'),
                    b'0' => {
                        if matches!(self.peek(), Some(b'0'..=b'9')) {
                            legacy_octal = true;
                        }
                        buf.push('\0');
                    }
                    b'x' => {
                        let ch = self.lex_hex_escape(2, start)?;
                        buf.push(ch);
                    }
                    b'u' => {
                        if self.peek() == Some(b'{') {
                            self.pos += 1;
                            let code_start = self.pos;
                            while let Some(h) = self.peek() {
                                if h == b'}' {
                                    break;
                                }
                                self.pos += 1;
                            }
                            if self.peek() != Some(b'}') {
                                return Err(LexError {
                                    message: "unterminated unicode escape".into(),
                                    span: Span::new(start, self.pos as u32),
                                });
                            }
                            let hex = &self.src[code_start..self.pos];
                            self.pos += 1;
                            let code = u32::from_str_radix(hex, 16).map_err(|_| LexError {
                                message: "invalid unicode escape".into(),
                                span: Span::new(start, self.pos as u32),
                            })?;
                            let ch = char::from_u32(code).ok_or_else(|| LexError {
                                message: "unicode code point out of range".into(),
                                span: Span::new(start, self.pos as u32),
                            })?;
                            buf.push(ch);
                        } else {
                            let ch = self.lex_hex_escape(4, start)?;
                            buf.push(ch);
                        }
                    }
                    other => {
                        if other.is_ascii_digit() {
                            legacy_octal = true;
                        }
                        buf.push(other as char);
                    }
                }
            } else {
                let ch = self.src[self.pos..].chars().next().unwrap();
                self.pos += ch.len_utf8();
                buf.push(ch);
            }
        }
        Err(LexError {
            message: "unterminated template literal".into(),
            span: Span::new(start, self.pos as u32),
        })
    }
}

#[inline]
fn is_ecmascript_whitespace(ch: char) -> bool {
    matches!(
        ch,
        '\u{0009}' | '\u{000B}' | '\u{000C}' | '\u{0020}' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

#[inline]
fn is_line_terminator(ch: char) -> bool {
    matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

#[inline]
fn is_ident_start_char(ch: Option<char>) -> bool {
    match ch {
        Some(c) => c == '_' || c == '$' || c.is_alphabetic(),
        None => false,
    }
}

#[inline]
fn is_ident_continue(c: char) -> bool {
    c == '_'
        || c == '$'
        || c == '\u{200C}'
        || c == '\u{200D}'
        || c.is_alphanumeric()
        || is_combining_mark(c)
}

#[inline]
fn is_combining_mark(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE20..=0xFE2F
    )
}

#[cfg(test)]
mod tests {
    use super::{LexError, Lexer};
    use crate::token::{Token, TokenKind};
    use js_common::{AtomTable, Span};

    fn tokenize(src: &str) -> (Vec<Token>, AtomTable) {
        let mut atoms = AtomTable::new();
        let tokens = Lexer::new(src, &mut atoms).tokenize().unwrap_or_else(|e| {
            panic!("tokenize failed for {src:?}: {} at {:?}", e.message, e.span)
        });
        (tokens, atoms)
    }

    fn tokenize_err(src: &str) -> LexError {
        let mut atoms = AtomTable::new();
        Lexer::new(src, &mut atoms)
            .tokenize()
            .expect_err("expected lex error")
    }

    fn assert_lex_err(src: &str, message: &str) {
        let err = tokenize_err(src);
        assert_eq!(err.message, message, "unexpected error for {src:?}");
    }

    #[test]
    fn tracks_newlines_for_asi_and_spans() {
        let (tokens, atoms) = tokenize("let x = 1;\nlet y = 2;");
        let kinds: Vec<TokenKind> = tokens.iter().map(|t| t.kind).collect();
        assert_eq!(kinds.len(), 11);
        assert_eq!(kinds[0], TokenKind::Let);
        assert_eq!(kinds[1], TokenKind::Ident(atoms.lookup("x").unwrap()));
        assert_eq!(kinds[2], TokenKind::Assign);
        assert_eq!(kinds[3], TokenKind::Int(1));
        assert_eq!(kinds[4], TokenKind::Semicolon);
        assert_eq!(kinds[5], TokenKind::Let);
        assert_eq!(kinds[6], TokenKind::Ident(atoms.lookup("y").unwrap()));
        assert_eq!(kinds[7], TokenKind::Assign);
        assert_eq!(kinds[8], TokenKind::Int(2));
        assert_eq!(kinds[9], TokenKind::Semicolon);
        assert_eq!(kinds[10], TokenKind::Eof);

        assert!(!tokens[0].had_newline_before);
        assert!(tokens[5].had_newline_before);
        assert_eq!(tokens[1].span, Span::new(4, 5));
        assert_eq!(tokens[5].span, Span::new(11, 14));
        assert_eq!(tokens[10].span, Span::new(21, 21));

        let (tokens, atoms) = tokenize("a /*\n*/ b // c\n d");
        let idents: Vec<&str> = tokens
            .iter()
            .filter_map(|t| match t.kind {
                TokenKind::Ident(a) => Some(atoms.get(a)),
                _ => None,
            })
            .collect();
        assert_eq!(idents, vec!["a", "b", "d"]);
        let b_token = tokens
            .iter()
            .find(|t| matches!(t.kind, TokenKind::Ident(a) if atoms.get(a) == "b"))
            .expect("missing b token");
        let d_token = tokens
            .iter()
            .find(|t| matches!(t.kind, TokenKind::Ident(a) if atoms.get(a) == "d"))
            .expect("missing d token");
        assert!(!tokens[0].had_newline_before);
        assert!(b_token.had_newline_before);
        assert!(d_token.had_newline_before);

        let (tokens, _) = tokenize("a /* inline */ b");
        let b_token = tokens
            .iter()
            .find(|t| matches!(t.kind, TokenKind::Ident(_)) && t.span.start == 15)
            .expect("missing b token");
        assert!(!b_token.had_newline_before);
    }

    #[test]
    fn lexes_numeric_literals_and_rejects_malformed_ones() {
        let (tokens, atoms) = tokenize("0x10 0b1010 0o17 1_000 1.5e2 10n 0xFFn");
        assert_eq!(tokens[0].kind, TokenKind::Int(16));
        assert_eq!(tokens[1].kind, TokenKind::Int(10));
        assert_eq!(tokens[2].kind, TokenKind::Int(15));
        assert_eq!(tokens[3].kind, TokenKind::Int(1000));
        assert_eq!(tokens[4].kind, TokenKind::Number(150.0));
        match tokens[5].kind {
            TokenKind::BigInt(atom) => assert_eq!(atoms.get(atom), "10"),
            other => panic!("expected BigInt, got {other:?}"),
        }
        match tokens[6].kind {
            TokenKind::BigInt(atom) => assert_eq!(atoms.get(atom), "0xFF"),
            other => panic!("expected BigInt, got {other:?}"),
        }
        assert_eq!(tokens[7].kind, TokenKind::Eof);

        let (tokens, _) = tokenize("3000000000");
        assert_eq!(tokens[0].kind, TokenKind::Number(3_000_000_000.0));

        assert_lex_err("1e", "expected exponent digits");
        assert_lex_err("1.5n", "Invalid BigInt literal");
        assert_lex_err("0x", "expected digits after 0x");
        assert_lex_err("0b2", "expected digits after 0b");
    }

    #[test]
    fn lexes_string_escapes_and_reports_unterminated_literals() {
        let (tokens, atoms) = tokenize(r#""a\n\x41\u0042\u{1F600}""#);
        match tokens[0].kind {
            TokenKind::String(atom) => assert_eq!(atoms.get(atom), "a\nAB😀"),
            other => panic!("expected string, got {other:?}"),
        }
        assert_eq!(tokens[1].kind, TokenKind::Eof);

        let (tokens, atoms) = tokenize(r"'it\'s'");
        match tokens[0].kind {
            TokenKind::String(atom) => assert_eq!(atoms.get(atom), "it's"),
            other => panic!("expected string, got {other:?}"),
        }

        assert_lex_err("\"abc", "unterminated string literal");
        assert_lex_err("\"abc\nd\"", "unterminated string literal");
        assert_lex_err("/* x", "unterminated block comment");
        assert_lex_err("/abc", "unterminated regular expression literal");
        assert_lex_err("`abc", "unterminated template literal");
    }

    #[test]
    fn lexes_template_cooked_raw_and_nested_interpolation() {
        let (tokens, atoms) = tokenize("`a${1}b${x}c`");
        assert_eq!(tokens.len(), 6);
        match tokens[0].kind {
            TokenKind::TemplateHead { cooked, raw } => {
                assert_eq!(atoms.get(cooked), "a");
                assert_eq!(atoms.get(raw), "a");
            }
            other => panic!("expected template head, got {other:?}"),
        }
        assert_eq!(tokens[1].kind, TokenKind::Int(1));
        match tokens[2].kind {
            TokenKind::TemplateMiddle { cooked, raw } => {
                assert_eq!(atoms.get(cooked), "b");
                assert_eq!(atoms.get(raw), "b");
            }
            other => panic!("expected template middle, got {other:?}"),
        }
        assert_eq!(tokens[3].kind, TokenKind::Ident(atoms.lookup("x").unwrap()));
        match tokens[4].kind {
            TokenKind::TemplateTail { cooked, raw } => {
                assert_eq!(atoms.get(cooked), "c");
                assert_eq!(atoms.get(raw), "c");
            }
            other => panic!("expected template tail, got {other:?}"),
        }
        assert_eq!(tokens[5].kind, TokenKind::Eof);

        let (tokens, atoms) = tokenize("`x${{a: 1}.a}y`");
        let kinds: Vec<TokenKind> = tokens.iter().map(|t| t.kind).collect();
        assert!(matches!(kinds[0], TokenKind::TemplateHead { .. }));
        assert_eq!(kinds[1], TokenKind::LBrace);
        assert_eq!(kinds[2], TokenKind::Ident(atoms.lookup("a").unwrap()));
        assert_eq!(kinds[3], TokenKind::Colon);
        assert_eq!(kinds[4], TokenKind::Int(1));
        assert_eq!(kinds[5], TokenKind::RBrace);
        assert_eq!(kinds[6], TokenKind::Dot);
        assert_eq!(kinds[7], TokenKind::Ident(atoms.lookup("a").unwrap()));
        assert!(matches!(kinds[8], TokenKind::TemplateTail { .. }));
        assert_eq!(kinds[9], TokenKind::Eof);
        match tokens[8].kind {
            TokenKind::TemplateTail { cooked, raw } => {
                assert_eq!(atoms.get(cooked), "y");
                assert_eq!(atoms.get(raw), "y");
            }
            other => panic!("expected template tail, got {other:?}"),
        }

        let (tokens, atoms) = tokenize("`a\r\nb`");
        match tokens[0].kind {
            TokenKind::TemplateNoSub { cooked, raw } => {
                assert_eq!(atoms.get(cooked), "a\r\nb");
                assert_eq!(atoms.get(raw), "a\nb");
            }
            other => panic!("expected template without substitution, got {other:?}"),
        }

        let (tokens, atoms) = tokenize(r"`a\nb`");
        match tokens[0].kind {
            TokenKind::TemplateNoSub { cooked, raw } => {
                assert_eq!(atoms.get(cooked), "a\nb");
                assert_eq!(atoms.get(raw), "a\\nb");
            }
            other => panic!("expected template without substitution, got {other:?}"),
        }
    }

    #[test]
    fn distinguishes_regex_literals_from_division() {
        let (tokens, atoms) = tokenize("let r = /ab+/gi;");
        assert_eq!(tokens[0].kind, TokenKind::Let);
        assert_eq!(tokens[1].kind, TokenKind::Ident(atoms.lookup("r").unwrap()));
        assert_eq!(tokens[2].kind, TokenKind::Assign);
        match tokens[3].kind {
            TokenKind::RegExp { pattern, flags } => {
                assert_eq!(atoms.get(pattern), "ab+");
                assert_eq!(atoms.get(flags), "gi");
            }
            other => panic!("expected regex, got {other:?}"),
        }
        assert_eq!(tokens[4].kind, TokenKind::Semicolon);
        assert_eq!(tokens[5].kind, TokenKind::Eof);

        let (tokens, atoms) = tokenize("a / b / c");
        let kinds: Vec<TokenKind> = tokens.iter().map(|t| t.kind).collect();
        assert_eq!(kinds.len(), 6);
        assert_eq!(kinds[0], TokenKind::Ident(atoms.lookup("a").unwrap()));
        assert_eq!(kinds[1], TokenKind::Slash);
        assert_eq!(kinds[2], TokenKind::Ident(atoms.lookup("b").unwrap()));
        assert_eq!(kinds[3], TokenKind::Slash);
        assert_eq!(kinds[4], TokenKind::Ident(atoms.lookup("c").unwrap()));
        assert_eq!(kinds[5], TokenKind::Eof);

        let (tokens, atoms) = tokenize("return /x/;");
        assert_eq!(tokens[0].kind, TokenKind::Return);
        match tokens[1].kind {
            TokenKind::RegExp { pattern, flags } => {
                assert_eq!(atoms.get(pattern), "x");
                assert_eq!(atoms.get(flags), "");
            }
            other => panic!("expected regex, got {other:?}"),
        }

        let (tokens, atoms) = tokenize(r"/[/]/");
        match tokens[0].kind {
            TokenKind::RegExp { pattern, flags } => {
                assert_eq!(atoms.get(pattern), "[/]");
                assert_eq!(atoms.get(flags), "");
            }
            other => panic!("expected regex, got {other:?}"),
        }

        let (tokens, _) = tokenize("a /= b");
        assert_eq!(tokens[1].kind, TokenKind::SlashAssign);
    }

    #[test]
    fn mangles_private_names_and_recognizes_keywords() {
        let (tokens, atoms) = tokenize("#x");
        match tokens[0].kind {
            TokenKind::PrivateIdent(atom) => assert_eq!(atoms.get(atom), "\0#x"),
            other => panic!("expected private identifier, got {other:?}"),
        }
        assert_eq!(tokens[1].kind, TokenKind::Eof);
        assert_lex_err("# 1", "expected identifier after '#'");

        let (tokens, atoms) =
            tokenize("let letx if while yield await class extends super undefined");
        let kinds: Vec<TokenKind> = tokens.iter().map(|t| t.kind).collect();
        assert_eq!(kinds.len(), 11);
        assert_eq!(kinds[0], TokenKind::Let);
        assert_eq!(kinds[1], TokenKind::Ident(atoms.lookup("letx").unwrap()));
        assert_eq!(kinds[2], TokenKind::If);
        assert_eq!(kinds[3], TokenKind::While);
        assert_eq!(kinds[4], TokenKind::Yield);
        assert_eq!(kinds[5], TokenKind::Await);
        assert_eq!(kinds[6], TokenKind::Class);
        assert_eq!(kinds[7], TokenKind::Extends);
        assert_eq!(kinds[8], TokenKind::Super);
        assert_eq!(kinds[9], TokenKind::Undefined);
        assert_eq!(kinds[10], TokenKind::Eof);
    }

    #[test]
    fn lexes_leading_dot_decimals_and_trailing_dot_numbers() {
        let (tokens, _) = tokenize(".5 .5624 .01 .5e2 .5E-2 1. 1.e2");
        assert_eq!(tokens[0].kind, TokenKind::Number(0.5));
        assert_eq!(tokens[1].kind, TokenKind::Number(0.5624));
        assert_eq!(tokens[2].kind, TokenKind::Number(0.01));
        assert_eq!(tokens[3].kind, TokenKind::Number(50.0));
        assert_eq!(tokens[4].kind, TokenKind::Number(0.005));
        assert_eq!(tokens[5].kind, TokenKind::Number(1.0));
        assert_eq!(tokens[6].kind, TokenKind::Number(100.0));
        assert_eq!(tokens[7].kind, TokenKind::Eof);

        let (tokens, atoms) = tokenize("1..toString()");
        assert_eq!(tokens[0].kind, TokenKind::Number(1.0));
        assert_eq!(tokens[1].kind, TokenKind::Dot);
        assert_eq!(
            tokens[2].kind,
            TokenKind::Ident(atoms.lookup("toString").unwrap())
        );
        assert_eq!(tokens[3].kind, TokenKind::LParen);
        assert_eq!(tokens[4].kind, TokenKind::RParen);
        assert_eq!(tokens[5].kind, TokenKind::Eof);

        // A dot followed by an identifier is still member access, not a number.
        let (tokens, atoms) = tokenize(".foo a.5");
        assert_eq!(tokens[0].kind, TokenKind::Dot);
        assert_eq!(
            tokens[1].kind,
            TokenKind::Ident(atoms.lookup("foo").unwrap())
        );
        assert_eq!(tokens[2].kind, TokenKind::Ident(atoms.lookup("a").unwrap()));
        assert_eq!(tokens[3].kind, TokenKind::Number(0.5));

        // Optional chaining keeps `?.` when not followed by a digit.
        let (tokens, _) = tokenize("a?.b a?.5");
        assert_eq!(tokens[1].kind, TokenKind::QuestionDot);
        assert_eq!(tokens[4].kind, TokenKind::Question);
        assert_eq!(tokens[5].kind, TokenKind::Number(0.5));
    }

    #[test]
    fn lexes_unicode_escapes_in_identifiers_and_private_names() {
        let (tokens, atoms) =
            tokenize(r"\u0275prov \u{1D49C} a\u0062 \u0069f \u{000041} plain #\u0078 #\u{1D49C}");
        let expected = [
            ("ɵprov", true),
            ("\u{1D49C}", true),
            ("ab", true),
            ("if", true),
            ("A", true),
            ("plain", false),
        ];
        for (idx, (name, escaped)) in expected.iter().enumerate() {
            match tokens[idx].kind {
                TokenKind::Ident(atom) => {
                    assert_eq!(atoms.get(atom), *name);
                    assert_eq!(tokens[idx].escaped_ident, *escaped);
                }
                other => panic!("expected identifier, got {other:?}"),
            }
        }
        match tokens[6].kind {
            TokenKind::PrivateIdent(atom) => assert_eq!(atoms.get(atom), "\0#x"),
            other => panic!("expected private identifier, got {other:?}"),
        }
        match tokens[7].kind {
            TokenKind::PrivateIdent(atom) => assert_eq!(atoms.get(atom), "\0#\u{1D49C}"),
            other => panic!("expected private identifier, got {other:?}"),
        }
        assert_eq!(tokens[8].kind, TokenKind::Eof);

        // Combining marks are valid IdentifierPart characters.
        let (tokens, atoms) = tokenize("a\u{0301}");
        match tokens[0].kind {
            TokenKind::Ident(atom) => assert_eq!(atoms.get(atom), "a\u{0301}"),
            other => panic!("expected identifier, got {other:?}"),
        }

        assert_lex_err(
            r"\u0030abc",
            "invalid identifier character in unicode escape",
        );
        assert_lex_err(r"\uD800", "invalid unicode escape in identifier");
        assert_lex_err(
            r"a\u0020b",
            "invalid identifier character in unicode escape",
        );
        assert_lex_err(r"\u{110000}", "unicode code point out of range");
        assert_lex_err(r"\u{}", "unterminated unicode escape");
        assert_lex_err(r"\u{41", "unterminated unicode escape");
        assert_lex_err(r"\u12", "incomplete unicode escape");
        assert_lex_err(r"\u12xz", "invalid unicode escape");
    }
}
