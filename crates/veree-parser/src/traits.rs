//! Traits (`trait Show:`), and bounds on type parameters (`[T: Show]`).

use crate::{BlockCtx, PResult, Parser};
use veree_ast::*;
use veree_diagnostics::codes;
use veree_lexer::{Keyword, TokenKind};

impl Parser {
    /// `trait Name:` followed by indented signatures, laws and comments.
    pub(crate) fn trait_decl(&mut self) -> PResult<ItemKind> {
        self.bump();
        let name = self.type_name("a trait name")?;
        if self.at(&TokenKind::LBracket) {
            return Err(self
                .error(
                    codes::EXPECTED,
                    self.span(),
                    "a trait cannot have type parameters yet",
                )
                .with_hint("use `Self` for the type that implements the trait"));
        }
        self.expect(&TokenKind::Colon)?;
        let comment = self.end_line()?;
        let mut members: Vec<Member<TraitItem>> = self
            .leading_comments()?
            .into_iter()
            .map(|(comment, blank_before)| Member::Comment {
                comment,
                blank_before,
            })
            .collect();
        if !self.eat(&TokenKind::Indent) {
            return Err(self
                .unexpected("indented signatures")
                .with_hint("put each `fn` and `law` of the trait on its own indented lines"));
        }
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
            let (item, comment) = match self.peek() {
                TokenKind::Keyword(Keyword::Fn) => {
                    self.bump();
                    let name = self.value_name("a function name")?;
                    let params = self.params(true)?;
                    let ret = if self.eat(&TokenKind::Arrow) {
                        Some(self.type_expr()?)
                    } else {
                        None
                    };
                    if self.at(&TokenKind::Colon) {
                        return Err(self
                            .error(codes::EXPECTED, self.span(), "a trait function has no body")
                            .with_hint("write the body in each `impl` of the trait"));
                    }
                    let comment = self.end_line()?;
                    (TraitItem::Sig { name, params, ret }, comment)
                }
                TokenKind::Keyword(Keyword::Law) => {
                    self.bump();
                    let name = self.value_name("a law name")?;
                    let params = self.params(false)?;
                    self.expect(&TokenKind::Colon)?;
                    let body = self.block(BlockCtx::Fn)?;
                    (TraitItem::Law { name, params, body }, None)
                }
                _ => {
                    return Err(self
                        .unexpected("`fn` or `law`")
                        .with_hint("a trait holds function signatures and laws"));
                }
            };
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
                name.span,
                "a trait needs at least one function",
            ));
        }
        Ok(ItemKind::Trait {
            name,
            comment,
            members,
        })
    }

    /// A function's type parameters, each with the traits it must
    /// implement: `[T: Show + Ord, U]`.
    pub(crate) fn bounded_type_params(&mut self) -> PResult<(Vec<Name>, Vec<Vec<Name>>)> {
        let mut params = Vec::new();
        let mut bounds = Vec::new();
        if self.eat(&TokenKind::LBracket) {
            loop {
                params.push(self.type_name("a type parameter")?);
                let mut these = Vec::new();
                if self.eat(&TokenKind::Colon) {
                    loop {
                        these.push(self.type_name("a trait name")?);
                        if !self.eat(&TokenKind::Plus) {
                            break;
                        }
                    }
                }
                bounds.push(these);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBracket)?;
        }
        Ok((params, bounds))
    }
}
