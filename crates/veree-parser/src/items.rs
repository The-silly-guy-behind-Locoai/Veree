//! Top-level items: functions, `impl` blocks and the file itself.

use crate::{BlockCtx, MAX_ERRORS, PResult, Parser};
use veree_ast::*;
use veree_diagnostics::{Diagnostic, codes, trim_end};
use veree_lexer::{Keyword, TokenKind};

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

    /// `test "name":` and its block.
    fn test_decl(&mut self) -> PResult<ItemKind> {
        self.bump();
        let name_span = self.span();
        let TokenKind::Str(parts) = self.peek().clone() else {
            return Err(self
                .unexpected("the test's name in quotes")
                .with_hint("write `test \"what it shows\":`"));
        };
        let name = match parts.as_slice() {
            [] => String::new(),
            [veree_lexer::StrPart::Text(t)] => t.clone(),
            _ => {
                return Err(self
                    .error(codes::EXPECTED, name_span, "a test's name is plain text")
                    .with_hint("leave `{...}` out of the name"));
            }
        };
        if trim_end(&name).is_empty() {
            return Err(self
                .error(codes::EXPECTED, name_span, "a test needs a name")
                .with_hint("say what the test shows: `test \"pops in order\":`"));
        }
        self.bump();
        let params = if self.at(&TokenKind::LParen) {
            self.params(false)?
        } else {
            Vec::new()
        };
        self.expect(&TokenKind::Colon)?;
        let body = self.block(BlockCtx::Other)?;
        Ok(ItemKind::Test {
            name,
            name_span,
            params,
            body,
        })
    }

    /// `@skip` and `@tag` go before a `test`, the others before a `type`.
    fn attributes_fit(&mut self, attrs: &[Name]) -> PResult<()> {
        let test = matches!(self.peek(), TokenKind::Keyword(Keyword::Test));
        // The first attribute that does not go here.
        let Some(wrong) = attrs.iter().find(|a| a.text.contains('(') != test) else {
            if test || matches!(self.peek(), TokenKind::Keyword(Keyword::Type)) {
                return Ok(());
            }
            return Err(self
                .unexpected("`type` after an attribute")
                .with_hint("`@linear` and `@must_use` mark a type declaration"));
        };
        let word = wrong.text.split('(').next().unwrap_or_default();
        let (message, hint) = if test {
            (
                format!("`@{word}` marks a type declaration, not a test"),
                "remove it, or write it above a `type`",
            )
        } else {
            (
                format!("`@{word}` marks a `test` block"),
                "write it on the line above `test \"...\":`",
            )
        };
        Err(self
            .error(codes::MISPLACED_ATTRIBUTE, wrong.span, message)
            .with_hint(hint))
    }

    /// Parse one top-level item. Returns false at the end of the file.
    fn item(&mut self) -> PResult<bool> {
        {
            while self.eat(&TokenKind::Newline) {}
            let blank_before = self.blank_before();
            let start = self.span();
            if matches!(self.peek(), TokenKind::At)
                && matches!(self.peek_at(1), TokenKind::Ident(w) if w == "level")
            {
                let kind = self.level_line(start)?;
                let span = start.to(self.prev_span());
                self.ast.items.push(Item {
                    kind,
                    attrs: Vec::new(),
                    public: false,
                    span,
                    blank_before,
                });
                return Ok(true);
            }
            let attrs = self.attributes()?;
            let public = self.eat_kw(Keyword::Pub);
            if !attrs.is_empty() {
                self.attributes_fit(&attrs)?;
            }
            if public
                && !matches!(
                    self.peek(),
                    TokenKind::Keyword(Keyword::Fn)
                        | TokenKind::Keyword(Keyword::Type)
                        | TokenKind::Keyword(Keyword::View)
                )
                && !self.at_style_decl()
                && !self.at_macro_decl()
            {
                if self.at_extern_block() {
                    return Err(self
                        .unexpected("a declaration")
                        .with_hint("write `pub` on the lines of the `extern` block"));
                }
                return Err(self
                    .unexpected("`fn`, `type`, `view` or `style` after `pub`")
                    .with_hint(
                        "`pub` marks a declaration other modules may use; in an `impl` block, write it on each `fn`",
                    ));
            }
            let kind = match self.peek().clone() {
                TokenKind::Eof => return Ok(false),
                TokenKind::Keyword(Keyword::Module) => self.module_line(start)?,
                TokenKind::Keyword(Keyword::Use) => self.use_line(start)?,
                TokenKind::Comment { .. } => {
                    let c = self.comment_token().expect("at a comment");
                    self.end_line()?;
                    ItemKind::Comment(c)
                }
                TokenKind::Keyword(Keyword::Fn) => ItemKind::Fn(self.fn_decl(false)?),
                TokenKind::Keyword(Keyword::Test) => self.test_decl()?,
                TokenKind::Keyword(Keyword::View) => self.view_decl()?,
                TokenKind::Ident(_) if self.at_style_decl() => self.style_decl()?,
                TokenKind::Ident(_) if self.at_theme_decl() => self.theme_decl()?,
                TokenKind::Ident(_) if self.at_macro_decl() => self.macro_decl()?,
                TokenKind::Ident(_) if self.at_extern_block() => self.extern_block()?,
                TokenKind::Keyword(Keyword::Impl) => self.impl_decl()?,
                TokenKind::Keyword(Keyword::Trait) => self.trait_decl()?,
                TokenKind::Keyword(Keyword::Type) if self.at_unit_decl() => self.unit_decl()?,
                TokenKind::Keyword(Keyword::Type) => self.type_decl()?,
                TokenKind::Keyword(k) if k.is_reserved_only() => {
                    return Err(self
                        .error(
                            codes::RESERVED,
                            start,
                            format!("`{}` is reserved for a later version of Veree", k.as_str()),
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
            let span = start.to(veree_diagnostics::Span::new(
                self.last_end as usize,
                self.last_end as usize,
            ));
            self.ast.items.push(Item {
                kind,
                attrs,
                public,
                span,
                blank_before,
            });
        }
        Ok(true)
    }

    /// `[A, B]` after a type or function name, or nothing.
    pub(crate) fn type_param_list(&mut self) -> PResult<Vec<Name>> {
        let mut params = Vec::new();
        if self.eat(&TokenKind::LBracket) {
            loop {
                params.push(self.type_name("a type parameter")?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBracket)?;
        }
        Ok(params)
    }

    /// A function. Inside an `impl` block its first parameter may be
    /// `self`, written without a type.
    pub(crate) fn fn_decl(&mut self, in_impl: bool) -> PResult<FnDecl> {
        let public = in_impl && self.eat_kw(Keyword::Pub);
        self.bump();
        let name = self.value_name("a function name")?;
        let (type_params, bounds) = self.bounded_type_params()?;
        let params = self.params(in_impl)?;
        let ret = if self.eat(&TokenKind::Arrow) {
            Some(self.type_expr()?)
        } else {
            None
        };
        let mut effects = Vec::new();
        if self.eat(&TokenKind::Bang) {
            loop {
                effects.push(self.ident("an effect name, like `io`")?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::Colon)?;
        let body = self.block(BlockCtx::Fn)?;
        Ok(FnDecl {
            public,
            name,
            type_params,
            bounds,
            params,
            ret,
            effects,
            body,
        })
    }

    /// `(a: T, b: U)`; inside an `impl` block or a trait the first
    /// parameter may be `self`, written without a type.
    pub(crate) fn params(&mut self, in_impl: bool) -> PResult<Vec<Param>> {
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();
        while !self.at(&TokenKind::RParen) {
            let amp = self.at(&TokenKind::Amp)
                && matches!(self.peek_at(1), TokenKind::Ident(w) if w == "mut")
                && matches!(self.peek_at(2), TokenKind::Ident(w) if w == "self");
            if amp {
                self.bump();
                self.bump();
            }
            if matches!(self.peek(), TokenKind::Ident(w) if w == "self") {
                let span = self.bump().span;
                if !in_impl || !params.is_empty() {
                    return Err(self
                        .error(
                            codes::EXPECTED,
                            span,
                            "`self` can only be the first parameter of a method",
                        )
                        .with_hint("methods are declared inside an `impl` block"));
                }
                let name = Name {
                    text: "self".into(),
                    span,
                };
                params.push(Param {
                    name,
                    ty: None,
                    mut_self: amp,
                });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
                continue;
            }
            let pname = self.value_name("a parameter name")?;
            self.expect(&TokenKind::Colon)?;
            let ty = Some(self.type_expr()?);
            params.push(Param {
                name: pname,
                ty,
                mut_self: false,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(params)
    }

    /// The type an `impl` names: a type name, or a built-in number type or
    /// `bool`, which the checker allows only after `for`.
    fn impl_target(&mut self) -> PResult<Name> {
        if let TokenKind::Ident(w) = self.peek()
            && matches!(w.as_str(), "i32" | "i64" | "f64" | "bool")
        {
            return self.ident("a type name");
        }
        self.type_name("a type name")
    }

    /// `impl Type:` followed by indented methods and comments.
    fn impl_decl(&mut self) -> PResult<ItemKind> {
        self.bump();
        let mut target = self.impl_target()?;
        let mut trait_name = None;
        if self.eat_kw(Keyword::For) {
            trait_name = Some(target);
            target = self.impl_target()?;
        }
        let params = self.type_param_list()?;
        self.expect(&TokenKind::Colon)?;
        let comment = self.end_line()?;
        let mut fns: Vec<Member<FnDecl>> = self
            .leading_comments()?
            .into_iter()
            .map(|(comment, blank_before)| Member::Comment {
                comment,
                blank_before,
            })
            .collect();
        if !self.eat(&TokenKind::Indent) {
            return Err(self
                .unexpected("indented methods")
                .with_hint("put each `fn` of the `impl` block on its own indented lines"));
        }
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            while self.eat(&TokenKind::Newline) {}
            if self.at(&TokenKind::Dedent) {
                break;
            }
            let blank_before = self.blank_before();
            if let Some(c) = self.comment_token() {
                self.end_line()?;
                fns.push(Member::Comment {
                    comment: c,
                    blank_before,
                });
                continue;
            }
            let starts_fn = self.at(&TokenKind::Keyword(Keyword::Fn))
                || (self.at(&TokenKind::Keyword(Keyword::Pub))
                    && *self.peek_at(1) == TokenKind::Keyword(Keyword::Fn));
            if !starts_fn {
                return Err(self
                    .unexpected("`fn`")
                    .with_hint("an `impl` block holds only functions"));
            }
            let item = self.fn_decl(true)?;
            fns.push(Member::Item {
                item,
                blank_before,
                comment: None,
            });
        }
        self.eat(&TokenKind::Dedent);
        if !fns.iter().any(|m| matches!(m, Member::Item { .. })) {
            return Err(self.error(
                codes::EXPECTED,
                target.span,
                "an `impl` block needs at least one function",
            ));
        }
        Ok(ItemKind::Impl {
            target,
            params,
            trait_name,
            comment,
            fns,
        })
    }

    pub(crate) fn prev_span(&self) -> veree_diagnostics::Span {
        veree_diagnostics::Span {
            start: self.last_end,
            end: self.last_end,
        }
    }
}
