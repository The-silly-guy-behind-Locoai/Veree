//! Names, calls, quantifiers and string literals in expressions.

use crate::{PResult, Parser};
use veree_ast::*;
use veree_diagnostics::{Span, codes};
use veree_lexer::{Keyword, StrPart, TokenKind};

impl Parser {
    pub(crate) fn name_expr(&mut self, name: String, start: Span) -> PResult<ExprId> {
        if (name == "forall" || name == "exists")
            && matches!(self.peek_at(1), TokenKind::Ident(_))
            && *self.peek_at(2) == TokenKind::Keyword(Keyword::In)
        {
            return self.quantified(name == "forall", start);
        }
        let mut ident = self.ident("a name")?;
        if name == "true" || name == "false" {
            return Ok(self.add(ExprKind::Bool(name == "true"), start));
        }
        if self.at_macro_call() {
            return self.macro_call(ident, start);
        }
        if crate::is_snake_case(&name) && self.at_module_macro_call() {
            self.bump();
            let second = self.ident("a macro name")?;
            let name = Name {
                text: format!("{name}.{}", second.text),
                span: ident.span.to(second.span),
            };
            return self.macro_call(name, start);
        }
        // `geo.Point` or `geo.Circle`: a type or variant from a module.
        // (`geo.area(x)` stays a method call; the checker resolves it.)
        let mut name = name;
        if crate::is_snake_case(&name)
            && self.at(&TokenKind::Dot)
            && matches!(self.peek_at(1), TokenKind::Ident(s) if s.starts_with(|c: char| c.is_ascii_uppercase()))
        {
            self.bump();
            let second = self.ident("a name")?;
            name = format!("{name}.{}", second.text);
            ident = Name {
                text: name.clone(),
                span: ident.span.to(second.span),
            };
        }
        if crate::units::is_number_type(&name) && self.at(&TokenKind::LBracket) {
            return self.measure_expr(ident, start);
        }
        if !self.eat(&TokenKind::LParen) {
            return Ok(self.add(ExprKind::Name(name), start));
        }
        let mut args: Vec<Arg> = Vec::new();
        while !self.at(&TokenKind::RParen) {
            let arg_name = if matches!(self.peek(), TokenKind::Ident(_))
                && *self.peek_at(1) == TokenKind::Colon
            {
                let n = self.value_name("a field name")?;
                self.bump();
                Some(n)
            } else {
                None
            };
            let value = self.expr()?;
            if let Some(first) = args.first()
                && first.name.is_some() != arg_name.is_some()
            {
                let span = self.ast.expr(value).span;
                return Err(self
                    .error(
                        codes::MIXED_ARGS,
                        span,
                        "mixed named and positional arguments",
                    )
                    .with_hint("name every field, like `Point(x: 1, y: 2)`, or none of them"));
            }
            args.push(Arg {
                name: arg_name,
                value,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(self.add(
            ExprKind::Call {
                callee: ident,
                args,
            },
            start,
        ))
    }

    pub(crate) fn quantified(&mut self, forall: bool, start: Span) -> PResult<ExprId> {
        self.bump();
        let var = self.value_name("a variable name")?;
        self.bump();
        let lo = self.additive()?;
        self.expect(&TokenKind::DotDot)?;
        let hi = self.additive()?;
        self.expect(&TokenKind::Colon)?;
        let body = self.expr()?;
        let q = if forall {
            Quantifier::Forall
        } else {
            Quantifier::Exists
        };
        Ok(self.add(
            ExprKind::Quantified {
                q,
                var,
                lo,
                hi,
                body,
            },
            start,
        ))
    }

    pub(crate) fn string(&mut self, parts: Vec<StrPart>, start: Span) -> PResult<ExprId> {
        let mut pieces = Vec::new();
        for part in parts {
            match part {
                StrPart::Text(t) => pieces.push(StrPiece::Text(t)),
                StrPart::Code(mut tokens, span) => {
                    tokens.push(veree_lexer::Token {
                        kind: TokenKind::Eof,
                        span: Span::new(span.end as usize, span.end as usize),
                    });
                    let saved_tokens = std::mem::replace(&mut self.tokens, tokens);
                    let saved_pos = std::mem::replace(&mut self.pos, 0);
                    let saved_end = self.last_end;
                    let result = self.expr().and_then(|e| {
                        if self.at(&TokenKind::Eof) {
                            Ok(e)
                        } else {
                            Err(self.unexpected("`}` after the interpolated expression"))
                        }
                    });
                    self.tokens = saved_tokens;
                    self.pos = saved_pos;
                    self.last_end = saved_end;
                    pieces.push(StrPiece::Expr(result?));
                }
            }
        }
        Ok(self.add(ExprKind::Str(pieces), start))
    }
}
