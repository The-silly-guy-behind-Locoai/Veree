use crate::token::{Keyword, Token, TokenKind};
use veree_diagnostics::{Diagnostic, Span, codes, trim_end};

mod literals;

pub struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    end: usize,
    /// True when lexing the inside of a `{...}` interpolation: no layout.
    inner: bool,
    /// Nesting depth of `(` and `[`. Line breaks are ignored when above zero.
    depth: usize,
    indents: Vec<usize>,
    at_line_start: bool,
    tokens: Vec<Token>,
    diags: Vec<Diagnostic>,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str, start: usize, end: usize, inner: bool) -> Lexer<'a> {
        Lexer {
            src,
            bytes: src.as_bytes(),
            pos: start,
            end,
            inner,
            depth: 0,
            indents: vec![0],
            at_line_start: !inner,
            tokens: Vec::new(),
            diags: Vec::new(),
        }
    }

    pub fn run(mut self) -> (Vec<Token>, Vec<Diagnostic>) {
        loop {
            if self.at_line_start && self.depth == 0 {
                self.line_start();
            }
            if self.pos >= self.end {
                break;
            }
            self.next_token();
        }
        if !self.inner {
            if !matches!(
                self.tokens.last().map(|t| &t.kind),
                None | Some(TokenKind::Newline)
            ) {
                self.push(TokenKind::Newline, self.end, self.end);
            }
            while self.indents.len() > 1 {
                self.indents.pop();
                self.push(TokenKind::Dedent, self.end, self.end);
            }
        }
        self.push(TokenKind::Eof, self.end, self.end);
        (self.tokens, self.diags)
    }

    fn peek(&self, ahead: usize) -> u8 {
        let i = self.pos + ahead;
        if i < self.end { self.bytes[i] } else { 0 }
    }

    fn push(&mut self, kind: TokenKind, start: usize, end: usize) {
        self.tokens.push(Token {
            kind,
            span: Span::new(start, end),
        });
    }

    fn error(&mut self, code: veree_diagnostics::Code, start: usize, end: usize, msg: &str) {
        self.diags
            .push(Diagnostic::new(code, Span::new(start, end), msg));
    }

    fn error_hint(
        &mut self,
        code: veree_diagnostics::Code,
        start: usize,
        end: usize,
        msg: &str,
        hint: &str,
    ) {
        self.diags
            .push(Diagnostic::new(code, Span::new(start, end), msg).with_hint(hint));
    }

    /// Handle indentation at the start of a line. Skips blank lines.
    fn line_start(&mut self) {
        loop {
            let line_begin = self.pos;
            let mut width = 0;
            while self.pos < self.end {
                match self.peek(0) {
                    b' ' => width += 1,
                    b'\t' => {
                        self.error_hint(
                            codes::TAB,
                            self.pos,
                            self.pos + 1,
                            "tab character in indentation",
                            "indent with 4 spaces per level; tabs are not allowed",
                        );
                        width += 4;
                    }
                    _ => break,
                }
                self.pos += 1;
            }
            match self.peek(0) {
                0 if self.pos >= self.end => return,
                b'\n' => {
                    self.pos += 1;
                    continue;
                }
                b'\r' if self.peek(1) == b'\n' => {
                    self.pos += 2;
                    continue;
                }
                b'#' => {
                    // A comment line closes blocks it is dedented out of, so it
                    // stays with the code at its own level. It never opens one.
                    self.dedent_to(width, line_begin, true);
                    self.at_line_start = false;
                    return;
                }
                _ => {
                    let top = *self.indents.last().unwrap_or(&0);
                    if width > top {
                        if width != top + 4 {
                            self.error_hint(
                                codes::BAD_INDENT,
                                line_begin,
                                self.pos,
                                &format!("indented by {} spaces; expected {}", width - top, 4),
                                "each block is indented by exactly 4 spaces more than its header",
                            );
                        }
                        self.indents.push(width);
                        self.push(TokenKind::Indent, line_begin, self.pos);
                    } else {
                        self.dedent_to(width, line_begin, false);
                    }
                    self.at_line_start = false;
                    return;
                }
            }
        }
    }

    fn dedent_to(&mut self, width: usize, line_begin: usize, lenient: bool) {
        while *self.indents.last().unwrap_or(&0) > width {
            self.indents.pop();
            self.push(TokenKind::Dedent, line_begin, line_begin);
        }
        let top = *self.indents.last().unwrap_or(&0);
        if top != width && !lenient {
            self.error_hint(
                codes::BAD_INDENT,
                line_begin,
                self.pos,
                "this line's indentation does not match any enclosing block",
                "indent with multiples of 4 spaces, matching an outer block",
            );
        }
    }

    fn next_token(&mut self) {
        let start = self.pos;
        let c = self.peek(0);
        match c {
            b' ' => self.pos += 1,
            b'\t' => {
                self.error_hint(
                    codes::TAB,
                    start,
                    start + 1,
                    "tab character",
                    "use spaces, not tabs",
                );
                self.pos += 1;
            }
            b'\r' if self.peek(1) == b'\n' => {
                self.pos += 1;
            }
            b'\n' => {
                self.pos += 1;
                if self.depth == 0 && !self.inner {
                    self.push(TokenKind::Newline, start, start + 1);
                    self.at_line_start = true;
                }
            }
            b'#' => self.comment(),
            b'0'..=b'9' => self.number(),
            b'"' => self.string(),
            c if c.is_ascii_alphabetic() || c == b'_' => self.word(),
            _ => self.punct(),
        }
    }

    /// A zero character in a string or a comment is an error, as it is
    /// anywhere else: C, a program's arguments and Z3 end a text there.
    fn no_zero(&mut self) {
        if self.peek(0) == 0 {
            let message = "unexpected character `\\u{0}`";
            self.error(codes::BAD_CHAR, self.pos, self.pos + 1, message);
        }
    }

    fn comment(&mut self) {
        let start = self.pos;
        let doc = self.peek(1) == b'#';
        while self.pos < self.end && self.peek(0) != b'\n' && self.peek(0) != b'\r' {
            self.no_zero();
            self.pos += 1;
        }
        if self.depth > 0 || self.inner {
            self.error_hint(
                codes::MISPLACED_COMMENT,
                start,
                self.pos,
                "comment inside brackets",
                "put the comment on its own line before the statement",
            );
            return;
        }
        let skip = if doc { 2 } else { 1 };
        let text = trim_end(&self.src[start + skip..self.pos]).to_string();
        let text = text.strip_prefix(' ').unwrap_or(&text).to_string();
        self.push(TokenKind::Comment { text, doc }, start, self.pos);
    }

    fn word(&mut self) {
        let start = self.pos;
        while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == b'_' {
            self.pos += 1;
        }
        let text = &self.src[start..self.pos];
        if self.peek(0) == b'"' && matches!(text, "f" | "r" | "b" | "rb" | "br" | "fr" | "rf") {
            let msg = format!("Veree has no string prefixes like `{text}\"...\"`");
            self.error_hint(
                codes::BAD_CHAR,
                start,
                self.pos,
                &msg,
                "every string can interpolate: write \"{x}\"",
            );
            return;
        }
        let kind = if text == "_" {
            TokenKind::Underscore
        } else if let Some(k) = Keyword::from_word(text) {
            TokenKind::Keyword(k)
        } else {
            TokenKind::Ident(text.to_string())
        };
        self.push(kind, start, self.pos);
    }

    /// A character that starts no token, with a hint when it is a habit
    /// from another language.
    fn bad_char(&mut self, start: usize) {
        let two = [self.peek(0), self.peek(1)];
        let (len, msg, hint) = match &two {
            b"&&" => (2, "Veree writes `&&` as `and`", "write `a and b`"),
            b"||" => (2, "Veree writes `||` as `or`", "write `a or b`"),
            [b'|' | b'~', _] => (
                1,
                "Veree has no bitwise operators",
                "use the methods `a.bit_and(b)`, `a.bit_or(b)`, `a.bit_xor(b)` or `a.shift_left(n)`",
            ),
            [b';', _] => (
                1,
                "Veree has no semicolons",
                "end each statement with a new line",
            ),
            _ => {
                let ch = self.src[start..].chars().next().unwrap_or('?');
                self.pos += ch.len_utf8();
                let msg = format!("unexpected character `{}`", ch.escape_default());
                self.error(codes::BAD_CHAR, start, self.pos, &msg);
                return;
            }
        };
        self.pos += len;
        self.error_hint(codes::BAD_CHAR, start, self.pos, msg, hint);
    }

    fn punct(&mut self) {
        use TokenKind::*;
        let start = self.pos;
        let two = [self.peek(0), self.peek(1)];
        let (kind, len) = match &two {
            b"->" => (Arrow, 2),
            b".." => (DotDot, 2),
            b"==" => (EqEq, 2),
            b"!=" => (NotEq, 2),
            b"<=" => (LtEq, 2),
            b">=" => (GtEq, 2),
            b"+=" => (PlusEq, 2),
            b"-=" => (MinusEq, 2),
            b"*=" => (StarEq, 2),
            b"/=" => (SlashEq, 2),
            b"%=" => (PercentEq, 2),
            b"++" => (PlusPlus, 2),
            b"--" => (MinusMinus, 2),
            b"&&" => {
                self.bad_char(start);
                return;
            }
            _ => match two[0] {
                b'&' => (Amp, 1),
                b'(' => (LParen, 1),
                b')' => (RParen, 1),
                b'[' => (LBracket, 1),
                b']' => (RBracket, 1),
                b'{' => (LBrace, 1),
                b'}' => (RBrace, 1),
                b',' => (Comma, 1),
                b':' => (Colon, 1),
                b'.' => (Dot, 1),
                b'=' => (Eq, 1),
                b'+' => (Plus, 1),
                b'-' => (Minus, 1),
                b'*' => (Star, 1),
                b'/' => (Slash, 1),
                b'%' => (Percent, 1),
                b'^' => (Caret, 1),
                b'@' => (At, 1),
                b'<' => (Lt, 1),
                b'>' => (Gt, 1),
                b'!' => (Bang, 1),
                b'?' => (Question, 1),
                _ => {
                    self.bad_char(start);
                    return;
                }
            },
        };
        self.pos += len;
        match kind {
            LParen | LBracket => self.depth += 1,
            RParen | RBracket => self.depth = self.depth.saturating_sub(1),
            _ => {}
        }
        self.push(kind, start, self.pos);
    }
}
