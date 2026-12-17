//! Top-level items and type expressions.

use crate::{BlockCtx, MAX_ERRORS, PResult, Parser};
use veri_ast::*;
use veri_diagnostics::{Diagnostic, codes};
use veri_lexer::{Keyword, TokenKind};

impl Parser {
    /// Parse the whole file. After a syntax error, skip to the next line
    /// that starts in column 1 and go on, so one run reports the errors of
    /// several items (at most [`MAX_ERRORS`]).
    pub(crate) fn file(&mut self) -> Result<(), Vec<Diagnostic>> {
        let mut errors = Vec::new();
        loop {
            match self.item() {
                Ok(true) => {}
                Ok(false) => break,
                Err(d) => {
                    errors.push(d);
                    if errors.len() >= MAX_ERRORS || !self.skip_to_next_item() {
                        break;
                    }
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Move to the first token after the current one that starts a line at
    /// indentation 0. Returns false if there is none.
    fn skip_to_next_item(&mut self) -> bool {
        let mut depth: i32 = 0;
        // Indentation depth at the current position: count from the start.
        for t in &self.tokens[..self.pos] {
            match t.kind {
                TokenKind::Indent => depth += 1,
                TokenKind::Dedent => depth -= 1,
                _ => {}
            }
        }
        let mut i = self.pos;
        let mut line_start = false;
        while i < self.tokens.len() {
            match self.tokens[i].kind {
                TokenKind::Eof => break,
                TokenKind::Newline => line_start = true,
                TokenKind::Indent => depth += 1,
                TokenKind::Dedent => {
                    depth -= 1;
                    line_start = true;
                }
                _ if line_start && depth <= 0 && i > self.pos => {
                    self.pos = i;
                    return true;
                }
                _ => line_start = false,
            }
            i += 1;
        }
        false
    }

    /// Parse one top-level item. Returns false at the end of the file.
    fn item(&mut self) -> PResult<bool> {
        {
            while self.eat(&TokenKind::Newline) {}
            let blank_before = self.blank_before();
            let start = self.span();
            let kind = match self.peek().clone() {
                TokenKind::Eof => return Ok(false),
                TokenKind::Comment { .. } => {
                    let c = self.comment_token().expect("at a comment");
                    self.end_line()?;
                    ItemKind::Comment(c)
                }
                TokenKind::Keyword(Keyword::Fn) => self.fn_decl()?,
                TokenKind::Keyword(Keyword::Type) => self.type_decl()?,
                TokenKind::Keyword(k) if k.is_reserved_only() => {
                    return Err(self
                        .error(
                            codes::RESERVED,
                            start,
                            format!("`{}` is reserved for a later version of Veri", k.as_str()),
                        )
                        .with_hint("phase 1 supports only `fn` and `type` declarations"));
                }
                TokenKind::Indent => {
                    return Err(self
                        .error(
                            codes::BAD_INDENT,
                            start,
                            "unexpected indentation at top level",
                        )
                        .with_hint("top-level declarations start in column 1"));
                }
                _ => {
                    return Err(self
                        .unexpected("`fn` or `type`")
                        .with_hint("statements must be inside a function, such as `fn main():`"));
                }
            };
            let span = start.to(veri_diagnostics::Span::new(
                self.last_end as usize,
                self.last_end as usize,
            ));
            self.ast.items.push(Item {
                kind,
                span,
                blank_before,
            });
        }
        Ok(true)
    }

    fn fn_decl(&mut self) -> PResult<ItemKind> {
        self.bump();
        let name = self.value_name("a function name")?;
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();
        while !self.at(&TokenKind::RParen) {
            let pname = self.value_name("a parameter name")?;
            self.expect(&TokenKind::Colon)?;
            let ty = self.type_expr()?;
            params.push(Param { name: pname, ty });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        let ret = if self.eat(&TokenKind::Arrow) {
            Some(self.type_expr()?)
        } else {
            None
        };
        if self.at(&TokenKind::Bang) {
            return Err(self
                .error(
                    codes::RESERVED,
                    self.span(),
                    "effects (`!`) are not supported in phase 1",
                )
                .with_hint("remove the `!` clause"));
        }
        self.expect(&TokenKind::Colon)?;
        let body = self.block(BlockCtx::Fn)?;
        Ok(ItemKind::Fn(FnDecl {
            name,
            params,
            ret,
            body,
        }))
    }

    fn type_decl(&mut self) -> PResult<ItemKind> {
        self.bump();
        let name = self.type_name("a type name")?;
        if self.eat(&TokenKind::Colon) {
            return self.struct_body(name);
        }
        if self.at(&TokenKind::LBracket) {
            return Err(self
                .error(
                    codes::RESERVED,
                    self.span(),
                    "user-defined generic types are not supported in phase 1",
                )
                .with_hint("use concrete types"));
        }
        self.expect(&TokenKind::Eq)?;
        if matches!(self.peek(), TokenKind::Ident(s) if s == "distinct") {
            self.bump();
            let base = self.type_expr()?;
            self.end_line()?;
            return Ok(ItemKind::Distinct { name, base });
        }
        let mut variants = vec![self.variant()?];
        while self.eat_kw(Keyword::Or) {
            variants.push(self.variant()?);
        }
        self.end_line()?;
        Ok(ItemKind::Sum { name, variants })
    }

    fn variant(&mut self) -> PResult<Variant> {
        let name = self.type_name("a variant name")?;
        let fields = if self.eat(&TokenKind::LParen) {
            let mut fields = Vec::new();
            while !self.at(&TokenKind::RParen) {
                fields.push(self.field()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RParen)?;
            if fields.is_empty() {
                return Err(self
                    .error(
                        codes::EXPECTED,
                        name.span,
                        "a variant with `()` needs at least one field",
                    )
                    .with_hint(format!("write `{}` without parentheses", name.text)));
            }
            Some(fields)
        } else {
            None
        };
        Ok(Variant { name, fields })
    }

    fn field(&mut self) -> PResult<Field> {
        let name = self.value_name("a field name")?;
        self.expect(&TokenKind::Colon)?;
        let ty = self.type_expr()?;
        Ok(Field { name, ty })
    }

    fn struct_body(&mut self, name: Name) -> PResult<ItemKind> {
        let comment = self.end_line()?;
        let mut fields: Vec<Member<Field>> = self
            .leading_comments()?
            .into_iter()
            .map(|(comment, blank_before)| Member::Comment {
                comment,
                blank_before,
            })
            .collect();
        if !self.eat(&TokenKind::Indent) {
            return Err(self
                .unexpected("indented fields")
                .with_hint("list each field on its own line, like `x: i32`"));
        }
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            let blank_before = self.blank_before();
            if let Some(c) = self.comment_token() {
                self.end_line()?;
                fields.push(Member::Comment {
                    comment: c,
                    blank_before,
                });
                continue;
            }
            let item = self.field()?;
            let comment = self.end_line()?;
            fields.push(Member::Item {
                item,
                blank_before,
                comment,
            });
        }
        self.eat(&TokenKind::Dedent);
        if !fields.iter().any(|m| matches!(m, Member::Item { .. })) {
            return Err(self.error(
                codes::EXPECTED,
                name.span,
                "a struct needs at least one field",
            ));
        }
        Ok(ItemKind::Struct {
            name,
            comment,
            fields,
        })
    }

    pub(crate) fn type_expr(&mut self) -> PResult<TypeExprId> {
        let start = self.span();
        if self.eat(&TokenKind::LParen) {
            self.expect(&TokenKind::RParen)?;
            return Ok(self
                .ast
                .add_type(TypeExprKind::Unit, start.to(self.prev_span())));
        }
        if self.eat(&TokenKind::LBracket) {
            let inner = self.type_expr()?;
            self.expect(&TokenKind::RBracket)?;
            return Ok(self
                .ast
                .add_type(TypeExprKind::Array(inner), start.to(self.prev_span())));
        }
        let name = match self.peek() {
            TokenKind::Ident(_) => self.ident("a type")?,
            _ => return Err(self.unexpected("a type")),
        };
        let mut args = Vec::new();
        if self.eat(&TokenKind::LBracket) {
            loop {
                args.push(self.type_expr()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBracket)?;
        }
        let span = start.to(self.prev_span());
        Ok(self.ast.add_type(TypeExprKind::Named { name, args }, span))
    }

    pub(crate) fn prev_span(&self) -> veri_diagnostics::Span {
        veri_diagnostics::Span {
            start: self.last_end,
            end: self.last_end,
        }
    }
}
