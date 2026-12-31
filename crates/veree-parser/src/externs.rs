//! `extern "name":` blocks: a C library's header, opaque types and
//! functions.

use crate::{PResult, Parser};
use veree_ast::*;
use veree_diagnostics::codes;
use veree_lexer::{Keyword, StrPart, TokenKind};

impl Parser {
    pub(crate) fn at_extern_block(&self) -> bool {
        matches!(self.peek(), TokenKind::Ident(w) if w == "extern")
            && matches!(self.peek_at(1), TokenKind::Str(_))
    }

    /// `extern "name":` and its indented lines.
    pub(crate) fn extern_block(&mut self) -> PResult<ItemKind> {
        self.bump();
        let library = self.plain_string("the library's name")?;
        self.expect(&TokenKind::Colon)?;
        let comment = self.end_line()?;
        let mut members: Vec<Member<ExternItem>> = self
            .leading_comments()?
            .into_iter()
            .map(|(comment, blank_before)| Member::Comment {
                comment,
                blank_before,
            })
            .collect();
        if !self.eat(&TokenKind::Indent) {
            return Err(self
                .unexpected("indented declarations")
                .with_hint("put each `type` and `fn` of the library on its own indented lines"));
        }
        let mut header = None;
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            while self.eat(&TokenKind::Newline) {}
            if self.at(&TokenKind::Dedent) {
                break;
            }
            let blank_before = self.blank_before();
            if let Some(c) = self.comment_token() {
                self.end_line()?;
                members.push(Member::Comment {
                    comment: c,
                    blank_before,
                });
                continue;
            }
            if matches!(self.peek(), TokenKind::Ident(w) if w == "header") {
                let span = self.bump().span;
                let declared = members.iter().any(|m| matches!(m, Member::Item { .. }));
                if header.is_some() || declared {
                    return Err(self
                        .error(
                            codes::EXPECTED,
                            span,
                            "`header` comes once, first in its block",
                        )
                        .with_hint("write it on the line after `extern`"));
                }
                header = Some(self.plain_string("the header's name")?);
                self.end_line()?;
                continue;
            }
            let (item, comment) = self.extern_item()?;
            members.push(Member::Item {
                item,
                blank_before,
                comment,
            });
        }
        self.eat(&TokenKind::Dedent);
        if !members.iter().any(|m| matches!(m, Member::Item { .. })) {
            return Err(self.error(
                codes::EXPECTED,
                library.span,
                "an `extern` block needs at least one declaration",
            ));
        }
        Ok(ItemKind::Extern {
            library,
            header,
            comment,
            members,
        })
    }

    fn plain_string(&mut self, what: &str) -> PResult<Name> {
        let span = self.span();
        let TokenKind::Str(parts) = self.peek().clone() else {
            return Err(self.unexpected(&format!("{what} in quotes")));
        };
        let text = match parts.as_slice() {
            [] => String::new(),
            [StrPart::Text(t)] => t.clone(),
            _ => {
                return Err(self
                    .error(codes::EXPECTED, span, format!("{what} is plain text"))
                    .with_hint("leave `{...}` out of it"));
            }
        };
        self.bump();
        Ok(Name { text, span })
    }

    fn extern_item(&mut self) -> PResult<(ExternItem, Option<Comment>)> {
        let public = self.eat_kw(Keyword::Pub);
        if self.eat_kw(Keyword::Type) {
            let name = self.type_name("a type name")?;
            let comment = self.end_line()?;
            return Ok((ExternItem::Type { public, name }, comment));
        }
        let pure = matches!(self.peek(), TokenKind::Ident(w) if w == "pure")
            && *self.peek_at(1) == TokenKind::Keyword(Keyword::Fn);
        if pure {
            self.bump();
        }
        if !self.eat_kw(Keyword::Fn) {
            return Err(self
                .unexpected("`type` or `fn`")
                .with_hint("an `extern` block holds opaque types and functions"));
        }
        // The library chose the name, so capitals after the first letter
        // stay (`glClear`).
        let name = self.ident("a function name")?;
        if !name.text.starts_with(|c: char| c.is_ascii_lowercase()) {
            return Err(self
                .error(
                    codes::BAD_CASING,
                    name.span,
                    format!("`{}` must start with a small letter", name.text),
                )
                .with_hint("a C function whose name starts otherwise cannot be declared"));
        }
        let params = self.params(false)?;
        let ret = if self.eat(&TokenKind::Arrow) {
            Some(self.type_expr()?)
        } else {
            None
        };
        if self.at(&TokenKind::Bang) {
            return Err(self
                .error(
                    codes::EXPECTED,
                    self.span(),
                    "an extern function writes no effects",
                )
                .with_hint("it has the effect `ffi`, unless it is written `pure fn`"));
        }
        let start = self.span();
        let (comment, stmts) = if self.eat(&TokenKind::Colon) {
            let comment = self.end_line()?;
            (comment, self.extern_lines()?)
        } else {
            (self.end_line()?, Vec::new())
        };
        // Like other blocks, it ends where its last token does.
        let mut span = start;
        span.end = self.last_end.max(start.start);
        if !stmts.is_empty() {
            self.eat(&TokenKind::Dedent);
        }
        let body = self.ast.add_block(Block {
            stmts,
            span,
            header_comment: None,
        });
        let decl = FnDecl {
            public,
            name,
            type_params: Vec::new(),
            bounds: Vec::new(),
            params,
            ret,
            effects: Vec::new(),
            body,
        };
        Ok((ExternItem::Fn { public, pure, decl }, comment))
    }

    /// The indented `requires` and `trusted` lines of an extern function.
    fn extern_lines(&mut self) -> PResult<Vec<Stmt>> {
        let hint = "only `requires` and `trusted result ...` lines follow an extern function";
        let mut comments = self.leading_comments()?;
        if !self.eat(&TokenKind::Indent) {
            return Err(self.unexpected("indented lines").with_hint(hint));
        }
        let mut stmts: Vec<Stmt> = Vec::new();
        let mut trusted = false;
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            while self.eat(&TokenKind::Newline) {}
            if self.at(&TokenKind::Dedent) {
                break;
            }
            let start = self.span();
            let blank_before = self.blank_before();
            for (c, blank) in comments.drain(..) {
                stmts.push(Stmt {
                    kind: StmtKind::Comment(c),
                    span: start,
                    blank_before: blank,
                    comment: None,
                });
            }
            if let Some(c) = self.comment_token() {
                self.end_line()?;
                stmts.push(Stmt {
                    kind: StmtKind::Comment(c),
                    span: start,
                    blank_before,
                    comment: None,
                });
                continue;
            }
            let kind = if self.eat_kw(Keyword::Requires) {
                if trusted {
                    return Err(self
                        .error(
                            codes::EXPECTED,
                            start,
                            "`requires` must come before `trusted`",
                        )
                        .with_hint(hint));
                }
                ContractKind::Requires
            } else if matches!(self.peek(), TokenKind::Ident(w) if w == "trusted") {
                self.bump();
                trusted = true;
                if self.at(&TokenKind::Keyword(Keyword::Ensures)) {
                    return Err(self
                        .error(codes::EXPECTED, start, "here the line is just `trusted`")
                        .with_hint("write `trusted result >= 0.0`"));
                }
                ContractKind::Trusted
            } else {
                return Err(self.unexpected("`requires` or `trusted`").with_hint(hint));
            };
            let e = self.expr()?;
            let span = start.to(self.prev_span());
            let comment = self.end_line()?;
            stmts.push(Stmt {
                kind: StmtKind::Contract(kind, e),
                span,
                blank_before,
                comment,
            });
        }
        Ok(stmts)
    }
}
