//! Recursive-descent parser: tokens to the parsed AST.
//!
//! After a syntax error the parser skips to the next top-level item, so
//! one run reports the errors of several items. Comments and blank lines
//! are kept in the AST for the formatter.

mod block_exprs;
mod exprs;
mod externs;
mod items;
mod lambdas;
mod lines;
mod macros;
mod names;
mod stmts;
mod traits;
mod types;
mod units;
mod views;

use veree_ast::{Ast, Comment, Name};
use veree_diagnostics::{Code, Diagnostic, SourceFile, Span, codes};
use veree_lexer::{Keyword, Token, TokenKind};

pub type PResult<T> = Result<T, Diagnostic>;

/// Lex and parse a source file. On failure returns every lexer error, or the
/// first parser error.
pub fn parse(src: &str) -> Result<Ast, Vec<Diagnostic>> {
    parse_at(src, 0)
}

/// [`parse`] for a file that starts at offset `base` of its program, so
/// that the spans of a program's files do not overlap.
pub fn parse_at(src: &str, base: u32) -> Result<Ast, Vec<Diagnostic>> {
    let (tokens, mut diags) = veree_lexer::lex_at(src, base);
    let mut p = Parser::new(src, base, tokens);
    // The lexer skips what it cannot read, so parsing can go on after its
    // errors. A parse error on a line that already has a lexer error is
    // usually caused by it, so it is left out.
    if let Err(errors) = p.file() {
        // Each lexer error covers its line, up to and including the first
        // position of the next line.
        let covered: Vec<(u32, u32)> = diags
            .iter()
            .map(|d| {
                let (start, end) = ((d.span.start - base) as usize, (d.span.end - base) as usize);
                let line_start = src[..start].rfind('\n').map_or(0, |i| i + 1);
                let next = src[end..].find('\n').map_or(src.len(), |i| end + i + 1);
                (line_start as u32 + base, next as u32 + base)
            })
            .collect();
        diags.extend(errors.into_iter().filter(|d| {
            !covered
                .iter()
                .any(|(a, b)| (*a..=*b).contains(&d.span.start))
        }));
    }
    diags.truncate(MAX_ERRORS);
    if diags.is_empty() {
        Ok(p.ast)
    } else {
        Err(diags)
    }
}

/// The most syntax errors reported in one run.
pub const MAX_ERRORS: usize = 20;

pub(crate) struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    ast: Ast,
    file: SourceFile,
    /// End offset of the last consumed token that is not layout.
    last_end: u32,
    /// How many `quote:` blocks the parser is in: `{x}` is read there.
    quotes: usize,
}

/// Where a block appears; decides which contract clauses may open it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockCtx {
    Fn,
    Loop,
    /// The lines of `examples:`.
    Examples,
    /// The block of `unsafe:`, which starts with `trusted ensures`.
    Unsafe,
    Other,
}

impl Parser {
    fn new(src: &str, base: u32, tokens: Vec<Token>) -> Parser {
        Parser {
            tokens,
            pos: 0,
            ast: Ast::default(),
            file: SourceFile::new("", src).with_base(base),
            last_end: 0,
            quotes: 0,
        }
    }

    pub(crate) fn peek(&self) -> &TokenKind {
        self.peek_at(0)
    }

    /// Whether `stack <= N` follows, and nothing after it.
    pub(crate) fn at_stack_bound(&self) -> bool {
        matches!(self.peek(), TokenKind::Ident(w) if w == "stack")
            && *self.peek_at(1) == TokenKind::LtEq
            && matches!(self.peek_at(2), TokenKind::Int(_))
            && matches!(
                self.peek_at(3),
                TokenKind::Newline | TokenKind::Comment { .. } | TokenKind::Eof
            )
    }

    pub(crate) fn peek_at(&self, n: usize) -> &TokenKind {
        let i = (self.pos + n).min(self.tokens.len() - 1);
        &self.tokens[i].kind
    }

    pub(crate) fn span(&self) -> Span {
        self.tokens[self.pos.min(self.tokens.len() - 1)].span
    }

    /// The previous consumed token, if any.
    pub(crate) fn prev(&self) -> Option<&TokenKind> {
        self.pos.checked_sub(1).map(|i| &self.tokens[i].kind)
    }

    pub(crate) fn bump(&mut self) -> Token {
        let t = self.tokens[self.pos.min(self.tokens.len() - 1)].clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        if !matches!(
            t.kind,
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Eof
        ) {
            self.last_end = t.span.end;
        }
        t
    }

    pub(crate) fn at(&self, kind: &TokenKind) -> bool {
        self.peek() == kind
    }

    pub(crate) fn at_kw(&self, kw: Keyword) -> bool {
        *self.peek() == TokenKind::Keyword(kw)
    }

    pub(crate) fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(crate) fn eat_kw(&mut self, kw: Keyword) -> bool {
        self.eat(&TokenKind::Keyword(kw))
    }

    pub(crate) fn error(&self, code: Code, span: Span, msg: impl Into<String>) -> Diagnostic {
        Diagnostic::new(code, span, msg)
    }

    /// "expected X, found Y" at the current token.
    pub(crate) fn unexpected(&self, expected: &str) -> Diagnostic {
        let found = self.peek().describe();
        let d = self.error(
            codes::EXPECTED,
            self.span(),
            format!("expected {expected}, found {found}"),
        );
        match self.peek() {
            TokenKind::Newline if expected == "an expression" => {
                d.with_hint("to continue an expression on the next line, wrap it in parentheses")
            }
            TokenKind::Indent => d.with_hint("this line is indented more than the line before it"),
            TokenKind::Underscore if expected == "an expression" => d.with_hint(
                "`_` is only a pattern of `match`; a loop variable needs a name, also where nothing reads it",
            ),
            TokenKind::Int(_) | TokenKind::Float(..) | TokenKind::Str(_)
                if expected.starts_with("a pattern") =>
            {
                d.with_hint("`match` takes apart sum types, `Option` and `Result`; compare numbers, text and `bool` with `if` and `elif`")
            }
            _ => d,
        }
    }

    pub(crate) fn expect(&mut self, kind: &TokenKind) -> PResult<Span> {
        if self.at(kind) {
            Ok(self.bump().span)
        } else {
            Err(self.unexpected(&format!("`{}`", kind.punct_text())))
        }
    }

    /// Any identifier, checked for keyword misuse.
    pub(crate) fn ident(&mut self, what: &str) -> PResult<Name> {
        match self.peek().clone() {
            TokenKind::Ident(text) => {
                let span = self.bump().span;
                Ok(Name { text, span })
            }
            TokenKind::Keyword(k) => Err(self
                .error(
                    codes::RESERVED,
                    self.span(),
                    format!("`{}` is a keyword and cannot be used as a name", k.as_str()),
                )
                .with_hint("choose a different name")),
            _ => Err(self.unexpected(what)),
        }
    }

    /// A value or function name: must be snake_case.
    pub(crate) fn value_name(&mut self, what: &str) -> PResult<Name> {
        let name = self.ident(what)?;
        if !is_snake_case(&name.text) {
            return Err(self
                .error(
                    codes::BAD_CASING,
                    name.span,
                    format!("`{}` must be written in snake_case", name.text),
                )
                .with_hint(format!("rename it to `{}`", to_snake_case(&name.text))));
        }
        Ok(name)
    }

    /// A type or variant name: must be PascalCase.
    pub(crate) fn type_name(&mut self, what: &str) -> PResult<Name> {
        let name = self.ident(what)?;
        if !is_pascal_case(&name.text) {
            return Err(self
                .error(
                    codes::BAD_CASING,
                    name.span,
                    format!(
                        "type and variant names must be PascalCase, like `{}`",
                        to_pascal_case(&name.text)
                    ),
                )
                .with_hint(format!(
                    "rename `{}` to `{}`",
                    name.text,
                    to_pascal_case(&name.text)
                )));
        }
        Ok(name)
    }

    /// True when the next token ends the current line.
    pub(crate) fn at_line_end(&self) -> bool {
        matches!(
            self.peek(),
            TokenKind::Newline | TokenKind::Comment { .. } | TokenKind::Dedent | TokenKind::Eof
        )
    }

    /// Consume an optional trailing comment, then the end of the line.
    pub(crate) fn end_line(&mut self) -> PResult<Option<Comment>> {
        let comment = self.comment_token();
        match self.peek() {
            TokenKind::Newline => {
                self.bump();
                Ok(comment)
            }
            TokenKind::Eof | TokenKind::Dedent => Ok(comment),
            _ => Err(self.unexpected("end of line")),
        }
    }

    pub(crate) fn comment_token(&mut self) -> Option<Comment> {
        if let TokenKind::Comment { text, doc } = self.peek().clone() {
            let span = self.bump().span;
            Some(Comment { text, doc, span })
        } else {
            None
        }
    }

    /// Comment lines between a block header and the block's first indented
    /// line. The lexer only opens a block at the first line of code.
    pub(crate) fn leading_comments(&mut self) -> PResult<Vec<(Comment, bool)>> {
        let mut out = Vec::new();
        while matches!(self.peek(), TokenKind::Comment { .. }) {
            let blank = self.blank_before();
            let c = self.comment_token().expect("at a comment");
            self.end_line()?;
            out.push((c, blank));
        }
        Ok(out)
    }

    /// True if a blank line separates the next token from the last one read.
    pub(crate) fn blank_before(&self) -> bool {
        if self.last_end == 0 {
            return false;
        }
        let next = self.file.line_of(self.span().start);
        let prev = self.file.line_of(self.last_end);
        next > prev + 1
    }
}

pub fn is_snake_case(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

pub fn is_pascal_case(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_uppercase())
        && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// A name from its first letter on: a suggested name starts with a letter,
/// so `_k` becomes `k`. Without one, `x` names a value.
fn from_letter<'a>(s: &'a str, none: &'a str) -> &'a str {
    let rest = s.trim_start_matches(|c: char| !c.is_ascii_alphabetic());
    if rest.is_empty() { none } else { rest }
}

fn to_snake_case(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in from_letter(s, "x").chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn to_pascal_case(s: &str) -> String {
    from_letter(s, "X")
        .split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut cs = p.chars();
            match cs.next() {
                Some(c) => c.to_ascii_uppercase().to_string() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
