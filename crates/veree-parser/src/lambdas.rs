//! Function values: `fn(x: i64) -> i64: x * k`.

use crate::{PResult, Parser};
use veree_ast::*;
use veree_diagnostics::{Span, codes};
use veree_lexer::{Keyword, TokenKind};

impl Parser {
    /// A lambda, at `fn`: its parameters (each with a type), its result
    /// type (none for `()`), `:` and one expression on the same line.
    pub(crate) fn lambda(&mut self, start: Span) -> PResult<ExprId> {
        self.expect(&TokenKind::Keyword(Keyword::Fn))?;
        // `fn(x)`: a name without its type.
        if matches!(self.peek_at(1), TokenKind::Ident(_))
            && matches!(self.peek_at(2), TokenKind::Comma | TokenKind::RParen)
        {
            self.bump();
            let at = self.span();
            return Err(self
                .error(
                    codes::EXPECTED,
                    at,
                    "a parameter of a function value needs a type",
                )
                .with_hint("write each as `name: Type`, like `fn(x: i64) -> i64: x * 2`"));
        }
        let params = self.params(false)?;
        let ret = if self.eat(&TokenKind::Arrow) {
            Some(self.type_expr()?)
        } else {
            None
        };
        self.expect(&TokenKind::Colon)?;
        if self.at(&TokenKind::Newline) {
            return Err(self
                .error(
                    codes::EXPECTED,
                    self.span(),
                    "the body of a function value is one expression on the same line",
                )
                .with_hint(
                    "for a longer body, declare a named `fn` and use its name as the value",
                ));
        }
        let body = self.expr()?;
        let span = start.to(self.prev_span());
        Ok(self.add(ExprKind::Lambda { params, ret, body }, span))
    }
}
