//! Streaming, allocation-free tokenization for FDN v1.

use super::{ParseError, ParseErrorKind};
use crate::fdn::SourceSpan;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TokenKind {
    End,
    Number(u128),
    Word,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    LeftParen,
    RightParen,
    LeftBracket,
    RightBracket,
    LeftBrace,
    RightBrace,
    Comma,
    Equal,
    NotEqual,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
    Bang,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Token {
    pub(super) kind: TokenKind,
    pub(super) span: SourceSpan,
}

pub(super) struct Lexer<'a> {
    source: &'a str,
    position: usize,
}

impl<'a> Lexer<'a> {
    pub(super) const fn new(source: &'a str) -> Self {
        Self {
            source,
            position: 0,
        }
    }

    pub(super) fn next_token(&mut self) -> Result<Token, ParseError> {
        let bytes = self.source.as_bytes();
        while self.position < bytes.len() && is_ascii_whitespace(bytes[self.position]) {
            self.position += 1;
        }
        if self.position == bytes.len() {
            return Ok(Token {
                kind: TokenKind::End,
                span: self.span(self.position, self.position)?,
            });
        }

        let start = self.position;
        let byte = bytes[self.position];
        if byte.is_ascii_digit() {
            let mut value = 0_u128;
            let mut overflow = false;
            while self.position < bytes.len() && bytes[self.position].is_ascii_digit() {
                let digit = u128::from(bytes[self.position] - b'0');
                if let Some(next) = value.checked_mul(10).and_then(|n| n.checked_add(digit)) {
                    value = next;
                } else {
                    overflow = true;
                }
                self.position += 1;
            }
            let span = self.span(start, self.position)?;
            if overflow {
                return Err(ParseError::new(
                    ParseErrorKind::IntegerMagnitudeOutOfRange,
                    span,
                ));
            }
            return Ok(Token {
                kind: TokenKind::Number(value),
                span,
            });
        }

        if byte.is_ascii_alphabetic() {
            let known = [
                "clamp", "floor", "trunc", "round", "ceil", "min", "max", "abs", "kh", "kl", "dh",
                "dl", "ro", "cs", "cf", "mi", "ma", "d", "r", "F",
            ];
            let tail = &bytes[self.position..];
            let matched = known
                .iter()
                .filter(|word| tail.starts_with(word.as_bytes()))
                .max_by_key(|word| word.len())
                .copied();
            if let Some(word) = matched {
                self.position += word.len();
            } else {
                while self.position < bytes.len() && bytes[self.position].is_ascii_alphabetic() {
                    self.position += 1;
                }
            }
            return Ok(Token {
                kind: TokenKind::Word,
                span: self.span(start, self.position)?,
            });
        }

        self.position += 1;
        let kind = match byte {
            b'+' => TokenKind::Plus,
            b'-' => TokenKind::Minus,
            b'*' => TokenKind::Star,
            b'/' => TokenKind::Slash,
            b'%' => TokenKind::Percent,
            b'(' => TokenKind::LeftParen,
            b')' => TokenKind::RightParen,
            b'[' => TokenKind::LeftBracket,
            b']' => TokenKind::RightBracket,
            b'{' => TokenKind::LeftBrace,
            b'}' => TokenKind::RightBrace,
            b',' => TokenKind::Comma,
            b'=' => TokenKind::Equal,
            b'!' if self.take_equals() => TokenKind::NotEqual,
            b'!' => TokenKind::Bang,
            b'>' if self.take_equals() => TokenKind::GreaterOrEqual,
            b'>' => TokenKind::Greater,
            b'<' if self.take_equals() => TokenKind::LessOrEqual,
            b'<' => TokenKind::Less,
            _ => {
                let character = self.source[start..]
                    .chars()
                    .next()
                    .expect("position is inside a nonempty UTF-8 string");
                self.position = start + character.len_utf8();
                return Err(ParseError::new(
                    ParseErrorKind::UnexpectedCharacter(character),
                    self.span(start, self.position)?,
                ));
            }
        };
        Ok(Token {
            kind,
            span: self.span(start, self.position)?,
        })
    }

    fn take_equals(&mut self) -> bool {
        if self.source.as_bytes().get(self.position) == Some(&b'=') {
            self.position += 1;
            true
        } else {
            false
        }
    }

    fn span(&self, start: usize, end: usize) -> Result<SourceSpan, ParseError> {
        let start = u64::try_from(start).map_err(|_| {
            ParseError::new(
                ParseErrorKind::RepresentationLimit,
                SourceSpan::new(0, 0).expect("zero span is valid"),
            )
        })?;
        let end = u64::try_from(end).map_err(|_| {
            ParseError::new(
                ParseErrorKind::RepresentationLimit,
                SourceSpan::new(0, 0).expect("zero span is valid"),
            )
        })?;
        Ok(SourceSpan::new(start, end).expect("lexer spans are ordered"))
    }
}

const fn is_ascii_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c | 0x0b)
}
