//! Macros: `macro name(a, b) = expr` or `macro name(a, b):` with a block,
//! and calls `name!(x, y)` or `alias.name!(x, y)`. `macro` is a word only
//! at the start of an item, so it stays free as a name elsewhere.

use crate::{BlockCtx, PResult, Parser};
use veree_ast::{ExprId, ExprKind, ItemKind, MacroBody, MacroDecl, Name};
use veree_diagnostics::Span;
use veree_lexer::{Keyword, TokenKind};

impl Parser {
    /// Whether the next tokens start `macro name(` or `macro fn`.
    pub(crate) fn at_macro_decl(&self) -> bool {
        let template =
            matches!(self.peek_at(1), TokenKind::Ident(_)) && *self.peek_at(2) == TokenKind::LParen;
        let code = *self.peek_at(1) == TokenKind::Keyword(Keyword::Fn);
        matches!(self.peek(), TokenKind::Ident(w) if w == "macro") && (template || code)
    }

    pub(crate) fn macro_decl(&mut self) -> PResult<ItemKind> {
        self.bump();
        if self.at(&TokenKind::Keyword(Keyword::Fn)) {
            // `macro fn name(x: Str) -> Str:` and a body.
            let decl = self.fn_decl(false)?;
            let params = decl.params.iter().map(|p| p.name.clone()).collect();
            return Ok(ItemKind::Macro(MacroDecl {
                name: decl.name.clone(),
                params,
                body: MacroBody::Code(decl),
                comment: None,
            }));
        }
        let name = self.value_name("a macro name")?;
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();
        while !self.at(&TokenKind::RParen) {
            params.push(self.value_name("a parameter name")?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        let mut comment = None;
        let body = if self.eat(&TokenKind::Eq) {
            let e = self.expr()?;
            comment = self.end_line()?;
            MacroBody::Expr(e)
        } else {
            if !self.at(&TokenKind::Colon) {
                return Err(self
                    .unexpected("`=` or `:`")
                    .with_hint("write `macro name(x) = expr`, or `macro name(x):` and a block"));
            }
            self.bump();
            MacroBody::Block(self.block(BlockCtx::Other)?)
        };
        Ok(ItemKind::Macro(MacroDecl {
            name,
            params,
            body,
            comment,
        }))
    }

    /// Whether `!(` follows: the name just read is a macro's.
    pub(crate) fn at_macro_call(&self) -> bool {
        *self.peek() == TokenKind::Bang && *self.peek_at(1) == TokenKind::LParen
    }

    /// Whether `.name!(` follows: a macro of another module.
    pub(crate) fn at_module_macro_call(&self) -> bool {
        *self.peek() == TokenKind::Dot
            && matches!(self.peek_at(1), TokenKind::Ident(_))
            && *self.peek_at(2) == TokenKind::Bang
            && *self.peek_at(3) == TokenKind::LParen
    }

    /// `!(args)` after the macro's name.
    pub(crate) fn macro_call(&mut self, name: Name, start: Span) -> PResult<ExprId> {
        self.bump();
        self.bump();
        let mut args = Vec::new();
        while !self.at(&TokenKind::RParen) {
            args.push(self.expr()?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(self.add(ExprKind::MacroCall { name, args }, start))
    }
}
