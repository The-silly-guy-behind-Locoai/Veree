//! Number and string literals, including `{...}` interpolation.

use super::Lexer;
use crate::token::{StrPart, TokenKind};
use veree_diagnostics::{Span, codes, trim_end};

impl Lexer<'_> {
    pub(super) fn number(&mut self) {
        let start = self.pos;
        while self.peek(0).is_ascii_digit() {
            self.pos += 1;
        }
        let mut is_float = false;
        if self.peek(0) == b'.' && self.peek(1).is_ascii_digit() {
            is_float = true;
            self.pos += 1;
            while self.peek(0).is_ascii_digit() {
                self.pos += 1;
            }
        }
        if matches!(self.peek(0), b'e' | b'E') {
            let save = self.pos;
            self.pos += 1;
            if matches!(self.peek(0), b'+' | b'-') {
                self.pos += 1;
            }
            if self.peek(0).is_ascii_digit() {
                is_float = true;
                while self.peek(0).is_ascii_digit() {
                    self.pos += 1;
                }
            } else {
                self.pos = save;
            }
        }
        let text = &self.src[start..self.pos];
        if self.peek(0).is_ascii_alphabetic() || self.peek(0) == b'_' {
            let bad_start = self.pos;
            while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == b'_' {
                self.pos += 1;
            }
            self.error_hint(
                codes::BAD_NUMBER,
                start,
                self.pos,
                &format!(
                    "unexpected `{}` after number",
                    &self.src[bad_start..self.pos]
                ),
                "numbers have no suffixes or underscores; the type comes from context",
            );
            return;
        }
        let int_part = text.split(['.', 'e', 'E']).next().unwrap_or("");
        if int_part.len() > 1 && int_part.starts_with('0') {
            self.error_hint(
                codes::BAD_NUMBER,
                start,
                self.pos,
                "number with a leading zero",
                "remove the leading zeros",
            );
            return;
        }
        if is_float {
            let value: f64 = text.parse().unwrap_or(f64::NAN);
            if !value.is_finite() {
                self.error(
                    codes::BAD_NUMBER,
                    start,
                    self.pos,
                    "float literal is too large",
                );
                return;
            }
            self.push(TokenKind::Float(value, text.to_string()), start, self.pos);
        } else {
            match text.parse::<u64>() {
                Ok(v) => self.push(TokenKind::Int(v), start, self.pos),
                Err(_) => self.error(
                    codes::BAD_NUMBER,
                    start,
                    self.pos,
                    "integer literal is too large",
                ),
            }
        }
    }

    pub(super) fn string(&mut self) {
        let start = self.pos;
        self.pos += 1;
        let mut parts = Vec::new();
        let mut text = String::new();
        loop {
            let c = self.peek(0);
            if self.pos >= self.end || c == b'\n' || c == b'\r' {
                self.error_hint(
                    codes::UNTERMINATED_STRING,
                    start,
                    self.pos,
                    "string is not closed",
                    "add a closing `\"` on the same line",
                );
                return;
            }
            match c {
                b'"' => {
                    self.pos += 1;
                    break;
                }
                b'\\' => {
                    let esc = self.peek(1);
                    // At the end of the text nothing follows the backslash.
                    let next = self.src[self.pos + 1..self.end].chars().next();
                    let size = next.map_or(0, char::len_utf8);
                    let ch = match esc {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'\\' => '\\',
                        b'"' => '"',
                        b'{' => '{',
                        b'}' => '}',
                        _ => {
                            self.error_hint(
                                codes::BAD_ESCAPE,
                                self.pos,
                                self.pos + 1 + size,
                                "unknown escape sequence",
                                "valid escapes are \\n \\t \\r \\\\ \\\" \\{ \\}",
                            );
                            '?'
                        }
                    };
                    text.push(ch);
                    self.pos += 1 + size;
                }
                b'{' => {
                    if !text.is_empty() {
                        parts.push(StrPart::Text(std::mem::take(&mut text)));
                    }
                    if let Some(code) = self.interpolation() {
                        parts.push(code);
                    }
                }
                b'}' => {
                    self.error_hint(
                        codes::BAD_INTERPOLATION,
                        self.pos,
                        self.pos + 1,
                        "unmatched `}` in string",
                        "write `\\}` for a literal brace",
                    );
                    self.pos += 1;
                }
                _ => {
                    self.no_zero();
                    let ch = self.src[self.pos..].chars().next().unwrap_or('?');
                    text.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        if !text.is_empty() || parts.is_empty() {
            parts.push(StrPart::Text(text));
        }
        self.push(TokenKind::Str(parts), start, self.pos);
    }

    /// Lex `{expr}` inside a string. `self.pos` is at the `{`.
    /// The end of the code inside `{...}` starting at `i`: the index of
    /// the closing `}`, or of the first byte that cannot be there (`{`, a
    /// line break, or the end). String literals inside are skipped whole,
    /// so `"{Str.join(xs, ", ")}"` works.
    fn code_end(&self, mut i: usize) -> usize {
        while i < self.end {
            match self.bytes[i] {
                b'}' | b'{' | b'\n' => return i,
                b'"' => match self.string_end(i + 1) {
                    Some(next) => i = next,
                    None => return self.end,
                },
                _ => i += 1,
            }
        }
        i
    }

    /// The index just past the closing quote of a string literal whose
    /// text starts at `i`, or `None` if it is not closed on this line.
    fn string_end(&self, mut i: usize) -> Option<usize> {
        while i < self.end {
            match self.bytes[i] {
                b'"' => return Some(i + 1),
                b'\\' => i += 2,
                b'\n' => return None,
                b'{' => {
                    let close = self.code_end(i + 1);
                    if close >= self.end || self.bytes[close] != b'}' {
                        return None;
                    }
                    i = close + 1;
                }
                _ => i += 1,
            }
        }
        None
    }

    fn interpolation(&mut self) -> Option<StrPart> {
        let open = self.pos;
        let inner_start = open + 1;
        let i = self.code_end(inner_start);
        if i >= self.end || self.bytes[i] != b'}' {
            self.error_hint(
                codes::BAD_INTERPOLATION,
                open,
                i.min(self.end),
                "`{` in a string must be closed by `}` on the same line",
                "write `\\{` for a literal brace",
            );
            // Go on as if the `{` were text, so the string itself still
            // ends at its closing quote.
            self.pos = open + 1;
            return None;
        }
        self.pos = i + 1;
        if trim_end(&self.src[inner_start..i]).is_empty() {
            self.error(
                codes::BAD_INTERPOLATION,
                open,
                i + 1,
                "empty `{}` in string",
            );
            return None;
        }
        let (mut tokens, diags) = Lexer::new(self.src, inner_start, i, true).run();
        self.diags.extend(diags);
        tokens.retain(|t| t.kind != TokenKind::Eof);
        Some(StrPart::Code(tokens, Span::new(inner_start, i)))
    }
}
