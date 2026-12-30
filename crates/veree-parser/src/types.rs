//! Type declarations and type expressions.

use crate::{PResult, Parser};
use veree_ast::*;
use veree_diagnostics::{Span, codes};
use veree_lexer::{Keyword, TokenKind};

impl Parser {
    pub(crate) fn type_decl(&mut self) -> PResult<ItemKind> {
        self.bump();
        let name = self.type_name("a type name")?;
        let (params, states) = self.state_param_list()?;
        if self.eat(&TokenKind::Colon) {
            return self.struct_body(name, params, states);
        }
        if let Some(s) = states.iter().flatten().next() {
            return Err(self
                .error(codes::EXPECTED, s.span, "only struct types have states")
                .with_hint("declare the fields after `:`, like `type Conn[S: Closed or Open]:`"));
        }
        self.expect(&TokenKind::Eq)?;
        if matches!(self.peek(), TokenKind::Ident(s) if s == "distinct") {
            if !params.is_empty() {
                return Err(self
                    .error(
                        codes::EXPECTED,
                        name.span,
                        "a distinct type cannot have type parameters",
                    )
                    .with_hint("a distinct type wraps one concrete type"));
            }
            self.bump();
            let base = self.type_expr()?;
            self.end_line()?;
            return Ok(ItemKind::Distinct {
                name,
                base,
                pred: None,
            });
        }
        if self.line_has_where() {
            if !params.is_empty() {
                return Err(self
                    .error(
                        codes::EXPECTED,
                        name.span,
                        "a refinement type cannot have type parameters yet",
                    )
                    .with_hint(
                        "refine one concrete type, like `type Percent = i64 where self <= 100`",
                    ));
            }
            let base = self.type_expr()?;
            self.bump(); // `where`
            let pred = self.expr()?;
            self.end_line()?;
            return Ok(ItemKind::Distinct {
                name,
                base,
                pred: Some(pred),
            });
        }
        let mut variants = vec![self.variant()?];
        while self.eat_kw(Keyword::Or) {
            variants.push(self.variant()?);
        }
        self.end_line()?;
        Ok(ItemKind::Sum {
            name,
            params,
            variants,
        })
    }

    /// Whether the rest of the line has `where` outside brackets: then
    /// `type Name = ...` declares a refinement type, not a sum type.
    fn line_has_where(&self) -> bool {
        let mut depth = 0usize;
        for n in 0.. {
            match self.peek_at(n) {
                TokenKind::Newline | TokenKind::Eof => return false,
                TokenKind::LBracket | TokenKind::LParen => depth += 1,
                TokenKind::RBracket | TokenKind::RParen => depth = depth.saturating_sub(1),
                TokenKind::Ident(s) if s == "where" && depth == 0 => return true,
                _ => {}
            }
        }
        false
    }

    pub(crate) fn variant(&mut self) -> PResult<Variant> {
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

    pub(crate) fn field(&mut self) -> PResult<Field> {
        let name = self.value_name("a field name")?;
        self.expect(&TokenKind::Colon)?;
        let ty = self.type_expr()?;
        Ok(Field { name, ty })
    }

    /// `[A, S: Closed or Open]`: type parameters, each with the states it
    /// ranges over if it is a state parameter.
    fn state_param_list(&mut self) -> PResult<(Vec<Name>, Vec<Vec<Name>>)> {
        let (mut params, mut states) = (Vec::new(), Vec::new());
        if self.eat(&TokenKind::LBracket) {
            loop {
                params.push(self.type_name("a type parameter")?);
                let mut these = Vec::new();
                if self.eat(&TokenKind::Colon) {
                    loop {
                        these.push(self.type_name("a state name")?);
                        if !self.eat_kw(Keyword::Or) {
                            break;
                        }
                    }
                }
                states.push(these);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBracket)?;
        }
        Ok((params, states))
    }

    pub(crate) fn struct_body(
        &mut self,
        name: Name,
        params: Vec<Name>,
        states: Vec<Vec<Name>>,
    ) -> PResult<ItemKind> {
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
            params,
            states,
            comment,
            fields,
        })
    }

    pub(crate) fn type_expr(&mut self) -> PResult<TypeExprId> {
        let start = self.span();
        if self.eat(&TokenKind::Amp) {
            let mutable = self.eat_mut();
            let inner = self.type_expr()?;
            let span = start.to(self.prev_span());
            return Ok(self
                .ast
                .add_type(TypeExprKind::Ref { mutable, inner }, span));
        }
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
        if self.eat(&TokenKind::Keyword(Keyword::Fn)) {
            return self.fn_type(start);
        }
        let mut name = match self.peek() {
            TokenKind::Ident(_) => self.ident("a type")?,
            _ => return Err(self.unexpected("a type")),
        };
        // `geo.Point`: a type from a module.
        if crate::is_snake_case(&name.text) && self.eat(&TokenKind::Dot) {
            let ty = self.type_name("a type name")?;
            name = Name {
                text: format!("{}.{}", name.text, ty.text),
                span: name.span.to(ty.span),
            };
        }
        if crate::units::is_number_type(&name.text) && self.at(&TokenKind::LBracket) {
            return self.measure_type(name, start);
        }
        let mut args = Vec::new();
        if self.eat(&TokenKind::LBracket) {
            loop {
                // A lock's level: `Lock[2]`.
                if let TokenKind::Int(n) = *self.peek() {
                    let at = self.span();
                    self.bump();
                    args.push(self.ast.add_type(TypeExprKind::Number(n), at));
                } else {
                    args.push(self.type_expr()?);
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBracket)?;
        }
        let span = start.to(self.prev_span());
        Ok(self.ast.add_type(TypeExprKind::Named { name, args }, span))
    }

    /// `fn(A, B) -> R` after `fn`: the type of function values.
    fn fn_type(&mut self, start: Span) -> PResult<TypeExprId> {
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();
        while !self.at(&TokenKind::RParen) {
            params.push(self.type_expr()?);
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
        let span = start.to(self.prev_span());
        Ok(self.ast.add_type(TypeExprKind::Fn { params, ret }, span))
    }

    /// `mut` after `&`.
    pub(crate) fn eat_mut(&mut self) -> bool {
        if matches!(self.peek(), TokenKind::Ident(w) if w == "mut") {
            self.bump();
            true
        } else {
            false
        }
    }
}
