//! Block expressions: `if`, `match` (with its patterns) and `for`.

use crate::{BlockCtx, PResult, Parser};
use veree_ast::*;
use veree_diagnostics::codes;
use veree_lexer::{Keyword, TokenKind};

impl Parser {
    pub(crate) fn if_expr(&mut self) -> PResult<ExprId> {
        let start = self.span();
        self.bump();
        let mut branches = Vec::new();
        let cond = self.expr()?;
        self.expect(&TokenKind::Colon)?;
        branches.push((cond, self.block(BlockCtx::Other)?));
        let mut else_block = None;
        loop {
            if self.eat_kw(Keyword::Elif) {
                let cond = self.expr()?;
                self.expect(&TokenKind::Colon)?;
                branches.push((cond, self.block(BlockCtx::Other)?));
            } else if self.eat_kw(Keyword::Else) {
                if self.at_kw(Keyword::If) {
                    return Err(self
                        .error(
                            codes::EXPECTED,
                            self.span(),
                            "Veree writes `else if` as `elif`",
                        )
                        .with_hint("write `elif cond:`"));
                }
                self.expect(&TokenKind::Colon)?;
                else_block = Some(self.block(BlockCtx::Other)?);
                break;
            } else {
                break;
            }
        }
        Ok(self.add(
            ExprKind::If {
                branches,
                else_block,
            },
            start,
        ))
    }

    /// `unsafe:` and its block, which must start with `trusted ensures`.
    pub(crate) fn unsafe_expr(&mut self) -> PResult<ExprId> {
        let start = self.span();
        self.bump();
        self.expect(&TokenKind::Colon)?;
        let body = self.block(BlockCtx::Unsafe)?;
        let first = self
            .ast
            .block(body)
            .stmts
            .iter()
            .find(|s| !matches!(s.kind, StmtKind::Comment(_)));
        if !matches!(
            first.map(|s| &s.kind),
            Some(StmtKind::Contract(ContractKind::Trusted, _))
        ) {
            return Err(self
                .error(
                    codes::EXPECTED,
                    start,
                    "an `unsafe:` block starts with what it promises: `trusted ensures`",
                )
                .with_hint(
                    "write `trusted ensures cond` as its first line; the prover assumes it, and `veree trust` lists it",
                ));
        }
        Ok(self.add(ExprKind::Unsafe(body), start))
    }

    /// At `quote:`, the word read as a keyword only before a colon.
    pub(crate) fn at_quote(&self) -> bool {
        matches!(self.peek(), TokenKind::Ident(w) if w == "quote")
            && *self.peek_at(1) == TokenKind::Colon
    }

    /// `quote:` and the block of code it makes a tree of, where `{x}`
    /// puts in the tree `x`.
    pub(crate) fn quote_expr(&mut self) -> PResult<ExprId> {
        let start = self.span();
        if self.quotes > 0 {
            return Err(self
                .error(
                    codes::EXPECTED,
                    start,
                    "a `quote:` block cannot hold another `quote:`",
                )
                .with_hint("build the inner tree in a function and splice it in with `{x}`"));
        }
        self.bump();
        self.expect(&TokenKind::Colon)?;
        self.quotes += 1;
        let body = self.block(BlockCtx::Other);
        self.quotes -= 1;
        Ok(self.add(ExprKind::Quote(body?), start))
    }

    pub(crate) fn match_expr(&mut self) -> PResult<ExprId> {
        let start = self.span();
        self.bump();
        let scrutinee = self.expr()?;
        self.expect(&TokenKind::Colon)?;
        let comment = self.comment_token();
        let bad = |p: &Parser| {
            p.unexpected("match arms on the following indented lines")
                .with_hint("write each arm on its own line, like `Some(x): x`")
        };
        if !self.eat(&TokenKind::Newline) {
            return Err(bad(self));
        }
        let mut arms: Vec<Member<Arm>> = self
            .leading_comments()?
            .into_iter()
            .map(|(comment, blank_before)| Member::Comment {
                comment,
                blank_before,
            })
            .collect();
        if !self.eat(&TokenKind::Indent) {
            return Err(bad(self));
        }
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            let blank_before = self.blank_before();
            if let Some(c) = self.comment_token() {
                self.end_line()?;
                arms.push(Member::Comment {
                    comment: c,
                    blank_before,
                });
                continue;
            }
            let pattern = self.pattern()?;
            self.expect(&TokenKind::Colon)?;
            let body = self.block(BlockCtx::Other)?;
            arms.push(Member::Item {
                item: Arm { pattern, body },
                blank_before,
                comment: None,
            });
        }
        self.eat(&TokenKind::Dedent);
        Ok(self.add(
            ExprKind::Match {
                scrutinee,
                comment,
                arms,
            },
            start,
        ))
    }

    fn pattern(&mut self) -> PResult<Pattern> {
        if self.at(&TokenKind::Underscore) {
            return Ok(Pattern::Wildcard(self.bump().span));
        }
        let name = self.type_name("a pattern such as `Some(x)` or `_`")?;
        if !self.eat(&TokenKind::LParen) {
            return Ok(Pattern::Variant {
                name,
                bindings: None,
            });
        }
        let mut bindings = Vec::new();
        while !self.at(&TokenKind::RParen) {
            let field = self.value_name("a field name")?;
            let rename = if self.eat(&TokenKind::Colon) {
                Some(self.value_name("a variable name")?)
            } else {
                None
            };
            bindings.push(Binding { field, rename });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        if bindings.is_empty() {
            return Err(self
                .error(codes::EXPECTED, name.span, "empty `()` in a pattern")
                .with_hint(format!("write `{}` without parentheses", name.text)));
        }
        Ok(Pattern::Variant {
            name,
            bindings: Some(bindings),
        })
    }

    pub(crate) fn for_expr(&mut self) -> PResult<ExprId> {
        let start = self.span();
        self.bump();
        let kind = if self.at(&TokenKind::Colon) {
            ForKind::Forever
        } else if matches!(self.peek(), TokenKind::Ident(_))
            && *self.peek_at(1) == TokenKind::Keyword(Keyword::In)
        {
            let var = self.value_name("a loop variable")?;
            self.bump();
            let first = self.additive()?;
            if self.eat(&TokenKind::DotDot) {
                let hi = self.additive()?;
                ForKind::Range { var, lo: first, hi }
            } else {
                ForKind::Each { var, iter: first }
            }
        } else {
            ForKind::While(self.expr()?)
        };
        self.expect(&TokenKind::Colon)?;
        let body = self.block(BlockCtx::Loop)?;
        Ok(self.add(ExprKind::For { kind, body }, start))
    }
}
