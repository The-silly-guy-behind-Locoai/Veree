//! Units of measure: `type usd = unit`, the type `f64[m/s^2]` and the
//! conversion `f64[m](x)`.

use crate::{PResult, Parser};
use veree_ast::*;
use veree_diagnostics::{Span, codes};
use veree_lexer::{Keyword, TokenKind};

/// The number types that can carry a unit.
pub(crate) fn is_number_type(name: &str) -> bool {
    matches!(name, "i32" | "i64" | "f64")
}

impl Parser {
    /// At `type`: whether the line is `type name = unit`.
    pub(crate) fn at_unit_decl(&self) -> bool {
        *self.peek() == TokenKind::Keyword(Keyword::Type)
            && matches!(self.peek_at(1), TokenKind::Ident(_))
            && *self.peek_at(2) == TokenKind::Eq
            && matches!(self.peek_at(3), TokenKind::Ident(u) if u == "unit")
            && matches!(self.peek_at(4), TokenKind::Newline | TokenKind::Eof)
    }

    /// `type usd = unit`. Unit names are lower case, like `m` and `kg`.
    pub(crate) fn unit_decl(&mut self) -> PResult<ItemKind> {
        self.bump();
        let name = self.ident("a unit name")?;
        if name.text.starts_with(|c: char| c.is_ascii_uppercase()) && name.text.len() > 1 {
            let lower = name.text.to_lowercase();
            return Err(self
                .error(
                    codes::BAD_CASING,
                    name.span,
                    format!("unit names are lower case, like `{lower}`"),
                )
                .with_hint(format!("rename `{}` to `{lower}`", name.text)));
        }
        self.bump();
        self.bump();
        self.end_line()?;
        Ok(ItemKind::Unit { name })
    }

    /// `[m/s^2]` after a number type: the unit in brackets.
    pub(crate) fn unit_brackets(&mut self) -> PResult<UnitExpr> {
        self.expect(&TokenKind::LBracket)?;
        let start = self.span();
        let mut factors = Vec::new();
        // `1/s`: a unit with only powers below the line.
        if matches!(self.peek(), TokenKind::Int(1)) && *self.peek_at(1) == TokenKind::Slash {
            self.bump();
        } else {
            factors.push(self.unit_factor(1)?);
        }
        loop {
            let sign = match self.peek() {
                TokenKind::Star => 1,
                TokenKind::Slash => -1,
                _ => break,
            };
            self.bump();
            factors.push(self.unit_factor(sign)?);
        }
        let span = start.to(self.prev_span());
        self.expect(&TokenKind::RBracket)?;
        Ok(UnitExpr { factors, span })
    }

    /// `s` or `s^2`, with the sign of its side of the `/`.
    fn unit_factor(&mut self, sign: i32) -> PResult<(Name, i32)> {
        let name = self.ident("a unit name")?;
        if !self.eat(&TokenKind::Caret) {
            return Ok((name, sign));
        }
        match self.peek().clone() {
            TokenKind::Int(n @ 2..=9) => {
                self.bump();
                Ok((name, sign * n as i32))
            }
            _ => Err(self
                .unexpected("a power from 2 to 9")
                .with_hint("write a power like `s^2`; put units with negative powers after `/`")),
        }
    }

    /// `f64[m/s]` as a type, after the number type's name.
    pub(crate) fn measure_type(&mut self, base: Name, start: Span) -> PResult<TypeExprId> {
        let unit = self.unit_brackets()?;
        let span = start.to(self.prev_span());
        Ok(self
            .ast
            .add_type(TypeExprKind::Measure { base, unit }, span))
    }

    /// `f64[m](x)` as an expression, after the number type's name.
    pub(crate) fn measure_expr(&mut self, base: Name, start: Span) -> PResult<ExprId> {
        let unit = self.unit_brackets()?;
        self.expect(&TokenKind::LParen)?;
        let arg = self.expr()?;
        self.expect(&TokenKind::RParen)?;
        Ok(self.add(ExprKind::Measure { base, unit, arg }, start))
    }
}
