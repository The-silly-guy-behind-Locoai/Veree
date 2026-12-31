//! Expressions, from lowest to highest precedence: `implies`, `or`,
//! `and`, `not`, comparisons and `is`, `+ -`, `* / %`, unary `-`, postfix.

use crate::{PResult, Parser};
use veree_ast::*;
use veree_diagnostics::{Span, codes};
use veree_lexer::{Keyword, TokenKind};

impl Parser {
    pub(crate) fn add(&mut self, kind: ExprKind, start: Span) -> ExprId {
        let span = start.to(self.prev_span());
        self.ast.add_expr(kind, span)
    }

    /// An expression that may also be a block expression (`if`, `match`,
    /// `for`). Block expressions end the line, so they are only allowed where
    /// a statement could end: at the start of a statement, after `=`, and
    /// after `return`, `assert` and contract keywords.
    pub(crate) fn rhs(&mut self, inline: bool) -> PResult<ExprId> {
        let is_block = matches!(
            self.peek(),
            TokenKind::Keyword(Keyword::If | Keyword::Match | Keyword::For | Keyword::Unsafe)
        ) || self.at_quote();
        if !is_block {
            return self.expr();
        }
        if inline {
            return Err(self
                .error(
                    codes::BLOCK_EXPR_POSITION,
                    self.span(),
                    "a block written on its header line cannot contain `if`, `match`, `for`, `unsafe` or `quote`",
                )
                .with_hint("move the block to its own indented lines"));
        }
        match self.peek() {
            TokenKind::Keyword(Keyword::If) => self.if_expr(),
            TokenKind::Keyword(Keyword::Match) => self.match_expr(),
            TokenKind::Keyword(Keyword::Unsafe) => self.unsafe_expr(),
            TokenKind::Keyword(Keyword::For) => self.for_expr(),
            _ => self.quote_expr(),
        }
    }

    pub(crate) fn expr(&mut self) -> PResult<ExprId> {
        let e = self.implies_expr()?;
        if self.at(&TokenKind::Question) {
            return Err(self
                .error(
                    codes::NO_TERNARY,
                    self.span(),
                    "Veree has no `?` operator in phase 1",
                )
                .with_hint(
                    "to choose a value, write `if cond: a` and `else: b` on separate lines",
                ));
        }
        Ok(e)
    }

    /// `a implies b implies c` groups to the right.
    fn implies_expr(&mut self) -> PResult<ExprId> {
        let start = self.span();
        let left = self.or_expr()?;
        if matches!(self.peek(), TokenKind::Ident(w) if w == "implies") {
            self.bump();
            let right = self.implies_expr()?;
            return Ok(self.add(ExprKind::Binary(BinOp::Implies, left, right), start));
        }
        Ok(left)
    }

    fn or_expr(&mut self) -> PResult<ExprId> {
        let start = self.span();
        let mut left = self.and_expr()?;
        while self.eat_kw(Keyword::Or) {
            let right = self.and_expr()?;
            left = self.add(ExprKind::Binary(BinOp::Or, left, right), start);
        }
        Ok(left)
    }

    fn and_expr(&mut self) -> PResult<ExprId> {
        let start = self.span();
        let mut left = self.not_expr()?;
        while self.eat_kw(Keyword::And) {
            let right = self.not_expr()?;
            left = self.add(ExprKind::Binary(BinOp::And, left, right), start);
        }
        Ok(left)
    }

    fn not_expr(&mut self) -> PResult<ExprId> {
        let start = self.span();
        if self.eat_kw(Keyword::Not) {
            let inner = self.not_expr()?;
            return Ok(self.add(ExprKind::Unary(UnaryOp::Not, inner), start));
        }
        if self.at(&TokenKind::Bang) {
            return Err(self
                .error(
                    codes::EXPECTED,
                    self.span(),
                    "Veree writes logical not as `not`",
                )
                .with_hint("write `not x`"));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> PResult<ExprId> {
        let start = self.span();
        let first = self.additive()?;
        if self.eat_kw(Keyword::Is) {
            let name = self.ident("a variant name")?;
            return Ok(self.add(ExprKind::Is(first, name), start));
        }
        let mut rest = Vec::new();
        while let Some(op) = comparison_op(self.peek()) {
            self.bump();
            rest.push((op, self.additive()?));
        }
        Ok(match rest.len() {
            0 => first,
            1 => {
                let (op, right) = rest[0];
                self.add(ExprKind::Binary(op, first, right), start)
            }
            _ => self.add(ExprKind::Chain(first, rest), start),
        })
    }

    pub(crate) fn additive(&mut self) -> PResult<ExprId> {
        let start = self.span();
        let mut left = self.multiplicative()?;
        loop {
            let op = match self.peek() {
                TokenKind::Plus => BinOp::Add,
                TokenKind::Minus => BinOp::Sub,
                _ => return Ok(left),
            };
            self.bump();
            let right = self.multiplicative()?;
            left = self.add(ExprKind::Binary(op, left, right), start);
        }
    }

    fn multiplicative(&mut self) -> PResult<ExprId> {
        let start = self.span();
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                TokenKind::Percent => BinOp::Rem,
                TokenKind::Caret => {
                    return Err(self
                        .error(
                            codes::BAD_CHAR,
                            self.span(),
                            "Veree has no bitwise operators",
                        )
                        .with_hint("use the methods `a.bit_and(b)`, `a.bit_or(b)`, `a.bit_xor(b)` or `a.shift_left(n)`"));
                }
                _ => return Ok(left),
            };
            self.bump();
            let right = self.unary()?;
            left = self.add(ExprKind::Binary(op, left, right), start);
        }
    }

    fn unary(&mut self) -> PResult<ExprId> {
        let start = self.span();
        if self.eat(&TokenKind::Amp) {
            let mutable = self.eat_mut();
            let inner = self.unary()?;
            return Ok(self.add(ExprKind::Borrow { mutable, inner }, start));
        }
        if self.eat(&TokenKind::Minus) {
            let inner = self.unary()?;
            return Ok(self.add(ExprKind::Unary(UnaryOp::Neg, inner), start));
        }
        if self.at(&TokenKind::MinusMinus) || self.at(&TokenKind::PlusPlus) {
            return Err(self
                .error(
                    codes::NO_INCREMENT,
                    self.span(),
                    "Veree has no `++` or `--` operators",
                )
                .with_hint("write `x += 1` or `x -= 1` as a statement"));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> PResult<ExprId> {
        let start = self.span();
        let mut e = self.primary()?;
        loop {
            if self.eat(&TokenKind::Dot) {
                let name = self.ident("a field or method name")?;
                let mut type_args = Vec::new();
                if self.at(&TokenKind::LBracket) && self.brackets_then_call() {
                    self.bump();
                    loop {
                        type_args.push(self.type_expr()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RBracket)?;
                }
                if self.eat(&TokenKind::LParen) {
                    let mut args = Vec::new();
                    while !self.at(&TokenKind::RParen) {
                        args.push(self.expr()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RParen)?;
                    let kind = ExprKind::MethodCall {
                        recv: e,
                        name,
                        type_args,
                        args,
                    };
                    e = self.add(kind, start);
                } else {
                    e = self.add(ExprKind::Field(e, name), start);
                }
            } else if self.eat(&TokenKind::LBracket) {
                let lo = if self.at(&TokenKind::DotDot) {
                    None
                } else {
                    Some(self.expr()?)
                };
                if self.eat(&TokenKind::DotDot) {
                    let hi = if self.at(&TokenKind::RBracket) {
                        None
                    } else {
                        Some(self.expr()?)
                    };
                    self.expect(&TokenKind::RBracket)?;
                    e = self.add(ExprKind::Slice(e, lo, hi), start);
                } else {
                    self.expect(&TokenKind::RBracket)?;
                    let index = lo.expect("an index without `..` has an expression");
                    e = self.add(ExprKind::Index(e, index), start);
                }
            } else {
                return Ok(e);
            }
        }
    }

    /// At `[`: true if the matching `]` is directly followed by `(`, which
    /// makes the brackets a method's type arguments.
    fn brackets_then_call(&self) -> bool {
        let mut depth = 0;
        let mut i = 0;
        loop {
            match self.peek_at(i) {
                TokenKind::LBracket => depth += 1,
                TokenKind::RBracket => {
                    depth -= 1;
                    if depth == 0 {
                        return *self.peek_at(i + 1) == TokenKind::LParen;
                    }
                }
                TokenKind::Eof | TokenKind::Newline => return false,
                _ => {}
            }
            i += 1;
        }
    }

    fn primary(&mut self) -> PResult<ExprId> {
        let start = self.span();
        match self.peek().clone() {
            TokenKind::Int(v) => {
                self.bump();
                Ok(self.add(ExprKind::Int(v), start))
            }
            TokenKind::Float(v, text) => {
                self.bump();
                Ok(self.add(ExprKind::Float(v, text), start))
            }
            TokenKind::Str(parts) => {
                self.bump();
                self.string(parts, start)
            }
            TokenKind::Ident(name) => self.name_expr(name, start),
            TokenKind::Keyword(Keyword::Fn) => self.lambda(start),
            TokenKind::LBrace if self.quotes > 0 => {
                self.bump();
                let inner = self.expr()?;
                self.expect(&TokenKind::RBrace)?;
                Ok(self.add(ExprKind::Splice(inner), start))
            }
            TokenKind::LBrace => Err(self
                .error(
                    codes::EXPECTED,
                    start,
                    "`{x}` puts a tree into the code of a `quote:` block, so it is only written there",
                )
                .with_hint("Veree marks blocks by indentation, not braces")),
            TokenKind::LParen => {
                self.bump();
                if self.eat(&TokenKind::RParen) {
                    return Ok(self.add(ExprKind::Unit, start));
                }
                let inner = self.expr()?;
                self.expect(&TokenKind::RParen)?;
                Ok(inner)
            }
            TokenKind::LBracket => {
                self.bump();
                let mut items = Vec::new();
                while !self.at(&TokenKind::RBracket) {
                    items.push(self.expr()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RBracket)?;
                Ok(self.add(ExprKind::Array(items), start))
            }
            TokenKind::Keyword(Keyword::If | Keyword::Match | Keyword::For | Keyword::Unsafe) => Err(self
                .error(
                    codes::BLOCK_EXPR_POSITION,
                    start,
                    "`if`, `match`, `for` and `unsafe` must start a statement or follow `=` or `return`",
                )
                .with_hint("bind the value with `let` first, then use the name")),
            TokenKind::Keyword(k) if k.is_reserved_only() => Err(self.error(
                codes::RESERVED,
                start,
                format!("`{}` is reserved for a later version of Veree", k.as_str()),
            )),
            _ => Err(self.unexpected("an expression")),
        }
    }
}

fn comparison_op(t: &TokenKind) -> Option<BinOp> {
    Some(match t {
        TokenKind::EqEq => BinOp::Eq,
        TokenKind::NotEq => BinOp::Ne,
        TokenKind::Lt => BinOp::Lt,
        TokenKind::LtEq => BinOp::Le,
        TokenKind::Gt => BinOp::Gt,
        TokenKind::GtEq => BinOp::Ge,
        _ => return None,
    })
}
