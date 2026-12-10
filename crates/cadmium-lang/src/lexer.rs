use crate::error::{CompileError, Result, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    // keywords
    Let,
    Shared,
    Fn,
    While,
    If,
    Else,
    Return,
    True,
    False,
    Null,
    Break,
    Continue,
    // punctuation
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Dot,
    Colon,
    Pipe,
    Arrow,
    Hash,
    // operators
    Assign,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    StarStar,
    Bang,
    AndAnd,
    OrOr,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: u32,
    col: u32,
}

pub fn lex(src: &str) -> Result<Vec<Token>> {
    let mut lx = Lexer { src: src.as_bytes(), pos: 0, line: 1, col: 1 };
    let mut out = Vec::new();
    loop {
        lx.skip_trivia()?;
        let span = lx.span();
        let Some(c) = lx.peek() else {
            out.push(Token { tok: Tok::Eof, span });
            return Ok(out);
        };
        let tok = lx.next_token(c, span)?;
        out.push(Token { tok, span });
    }
}

impl<'a> Lexer<'a> {
    fn span(&self) -> Span {
        Span { line: self.line, col: self.col }
    }
    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }
    fn peek2(&self) -> Option<u8> {
        self.src.get(self.pos + 1).copied()
    }
    fn bump(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.pos += 1;
        if c == b'\n' {
            self.line += 1;
            self.col = 1;
        } else if c & 0xC0 != 0x80 {
            self.col += 1; // count characters, not utf-8 continuation bytes
        }
        Some(c)
    }
    fn err<T>(&self, msg: impl Into<String>, span: Span) -> Result<T> {
        Err(CompileError::new(msg, span))
    }

    fn skip_trivia(&mut self) -> Result<()> {
        loop {
            match (self.peek(), self.peek2()) {
                (Some(c), _) if c.is_ascii_whitespace() => {
                    self.bump();
                }
                (Some(b'/'), Some(b'/')) => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                (Some(b'/'), Some(b'*')) => {
                    let start = self.span();
                    self.bump();
                    self.bump();
                    loop {
                        match (self.peek(), self.peek2()) {
                            (Some(b'*'), Some(b'/')) => {
                                self.bump();
                                self.bump();
                                break;
                            }
                            (Some(_), _) => {
                                self.bump();
                            }
                            (None, _) => return self.err("unterminated block comment", start),
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn next_token(&mut self, c: u8, span: Span) -> Result<Tok> {
        if c.is_ascii_digit() {
            return self.number(span);
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            // b"..." byte string literal
            if c == b'b' && self.peek2() == Some(b'"') {
                self.bump();
                self.bump();
                let bytes = self.string_body(span, true)?;
                return Ok(Tok::Bytes(bytes));
            }
            let start = self.pos;
            while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == b'_') {
                self.bump();
            }
            let word = std::str::from_utf8(&self.src[start..self.pos]).unwrap();
            return Ok(match word {
                "let" => Tok::Let,
                "shared" => Tok::Shared,
                "fn" => Tok::Fn,
                "while" => Tok::While,
                "if" => Tok::If,
                "else" => Tok::Else,
                "return" => Tok::Return,
                "true" => Tok::True,
                "false" => Tok::False,
                "null" => Tok::Null,
                "break" => Tok::Break,
                "continue" => Tok::Continue,
                w => Tok::Ident(w.to_string()),
            });
        }
        if c == b'"' {
            self.bump();
            let bytes = self.string_body(span, false)?;
            return Ok(Tok::Str(String::from_utf8(bytes).map_err(|_| CompileError::new("invalid utf-8 in string", span))?));
        }
        self.bump();
        let next = self.peek();
        let two = |s: &mut Self, t: Tok| {
            s.bump();
            t
        };
        Ok(match (c, next) {
            (b'(', _) => Tok::LParen,
            (b')', _) => Tok::RParen,
            (b'{', _) => Tok::LBrace,
            (b'}', _) => Tok::RBrace,
            (b'[', _) => Tok::LBracket,
            (b']', _) => Tok::RBracket,
            (b',', _) => Tok::Comma,
            (b';', _) => Tok::Semi,
            (b'.', _) => Tok::Dot,
            (b':', _) => Tok::Colon,
            (b'#', _) => Tok::Hash,
            (b'%', _) => Tok::Percent,
            (b'|', Some(b'|')) => two(self, Tok::OrOr),
            (b'|', _) => Tok::Pipe,
            (b'&', Some(b'&')) => two(self, Tok::AndAnd),
            (b'-', Some(b'>')) => two(self, Tok::Arrow),
            (b'-', Some(b'=')) => two(self, Tok::MinusEq),
            (b'-', _) => Tok::Minus,
            (b'+', Some(b'=')) => two(self, Tok::PlusEq),
            (b'+', _) => Tok::Plus,
            (b'*', Some(b'*')) => two(self, Tok::StarStar),
            (b'*', Some(b'=')) => two(self, Tok::StarEq),
            (b'*', _) => Tok::Star,
            (b'/', Some(b'=')) => two(self, Tok::SlashEq),
            (b'/', _) => Tok::Slash,
            (b'=', Some(b'=')) => two(self, Tok::EqEq),
            (b'=', _) => Tok::Assign,
            (b'!', Some(b'=')) => two(self, Tok::NotEq),
            (b'!', _) => Tok::Bang,
            (b'<', Some(b'=')) => two(self, Tok::Le),
            (b'<', _) => Tok::Lt,
            (b'>', Some(b'=')) => two(self, Tok::Ge),
            (b'>', _) => Tok::Gt,
            _ => {
                // Re-decode the full char for the message.
                let ch = std::str::from_utf8(&self.src[self.pos - 1..])
                    .ok()
                    .and_then(|s| s.chars().next())
                    .unwrap_or('?');
                return self.err(format!("unexpected character {ch:?}"), span);
            }
        })
    }

    fn number(&mut self, span: Span) -> Result<Tok> {
        let start = self.pos;
        let digits = |s: &mut Self| {
            while matches!(s.peek(), Some(c) if c.is_ascii_digit() || c == b'_') {
                s.bump();
            }
        };
        digits(self);
        let mut is_float = false;
        if self.peek() == Some(b'.') && matches!(self.peek2(), Some(c) if c.is_ascii_digit()) {
            is_float = true;
            self.bump();
            digits(self);
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            let save = (self.pos, self.line, self.col);
            self.bump();
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.bump();
            }
            if matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                is_float = true;
                digits(self);
            } else {
                (self.pos, self.line, self.col) = save; // not an exponent; leave `e` for the identifier
            }
        }
        let text: String = std::str::from_utf8(&self.src[start..self.pos]).unwrap().chars().filter(|c| *c != '_').collect();
        if is_float {
            text.parse::<f64>().map(Tok::Float).or_else(|_| self.err("invalid float literal", span))
        } else {
            text.parse::<i64>().map(Tok::Int).or_else(|_| self.err("integer literal out of range", span))
        }
    }

    /// Reads until the closing quote. `raw_bytes` allows any `\xNN`.
    fn string_body(&mut self, span: Span, raw_bytes: bool) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let Some(c) = self.bump() else {
                return self.err("unterminated string literal", span);
            };
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc_span = self.span();
                    let Some(e) = self.bump() else {
                        return self.err("unterminated string literal", span);
                    };
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'0' => out.push(0),
                        b'\\' => out.push(b'\\'),
                        b'"' => out.push(b'"'),
                        b'x' => {
                            let mut v = 0u8;
                            for _ in 0..2 {
                                let d = self.bump().and_then(|d| (d as char).to_digit(16));
                                match d {
                                    Some(d) => v = v * 16 + d as u8,
                                    None => return self.err("invalid \\x escape", esc_span),
                                }
                            }
                            if !raw_bytes && v > 0x7F {
                                return self.err("\\x escape above 0x7f is only allowed in byte strings", esc_span);
                            }
                            out.push(v);
                        }
                        other => return self.err(format!("unknown escape \\{}", other as char), esc_span),
                    }
                }
                other => out.push(other),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        lex(s).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn keywords_idents_and_numbers() {
        assert_eq!(
            toks("let shared x1 = 42 3.5 1e3 2_000;"),
            vec![Tok::Let, Tok::Shared, Tok::Ident("x1".into()), Tok::Assign, Tok::Int(42), Tok::Float(3.5), Tok::Float(1000.0), Tok::Int(2000), Tok::Semi, Tok::Eof]
        );
    }

    #[test]
    fn dot_after_int_is_not_a_float() {
        assert_eq!(toks("1.foo"), vec![Tok::Int(1), Tok::Dot, Tok::Ident("foo".into()), Tok::Eof]);
        assert_eq!(toks("2else"), vec![Tok::Int(2), Tok::Else, Tok::Eof]);
    }

    #[test]
    fn operators_use_maximal_munch() {
        assert_eq!(
            toks("** * == = != ! <= < >= > && || | -> - += -= *= /= /"),
            vec![
                Tok::StarStar, Tok::Star, Tok::EqEq, Tok::Assign, Tok::NotEq, Tok::Bang, Tok::Le, Tok::Lt, Tok::Ge, Tok::Gt,
                Tok::AndAnd, Tok::OrOr, Tok::Pipe, Tok::Arrow, Tok::Minus, Tok::PlusEq, Tok::MinusEq, Tok::StarEq, Tok::SlashEq,
                Tok::Slash, Tok::Eof
            ]
        );
    }

    #[test]
    fn strings_and_byte_strings() {
        assert_eq!(toks(r#""a\n\"b""#), vec![Tok::Str("a\n\"b".into()), Tok::Eof]);
        assert_eq!(toks(r#"b"hi\x00\xff""#), vec![Tok::Bytes(vec![b'h', b'i', 0, 255]), Tok::Eof]);
        assert_eq!(toks("b"), vec![Tok::Ident("b".into()), Tok::Eof]);
        assert!(lex(r#""\xff""#).is_err());
        assert!(lex(r#""abc"#).is_err());
        assert!(lex(r#""\q""#).is_err());
    }

    #[test]
    fn comments_are_skipped_and_lines_tracked() {
        let t = lex("// c\n/* x\ny */ foo").unwrap();
        assert_eq!(t[0].tok, Tok::Ident("foo".into()));
        assert_eq!(t[0].span, Span { line: 3, col: 6 });
        assert!(lex("/* open").is_err());
    }

    #[test]
    fn errors_carry_spans() {
        let e = lex("let x = @;").unwrap_err();
        assert_eq!(e.span, Span { line: 1, col: 9 });
        assert!(lex("99999999999999999999").is_err());
    }

    #[test]
    fn attribute_tokens() {
        assert_eq!(
            toks("#[a(b)]"),
            vec![Tok::Hash, Tok::LBracket, Tok::Ident("a".into()), Tok::LParen, Tok::Ident("b".into()), Tok::RParen, Tok::RBracket, Tok::Eof]
        );
    }
}
