//! The lines around items: attributes (`@linear`), `module a.b` and
//! `use a.b`.

use crate::{PResult, Parser};
use veree_ast::*;
use veree_diagnostics::{Span, codes, str_literal, trim_end};
use veree_lexer::{StrPart, TokenKind};

impl Parser {
    /// `@linear`, `@must_use`, `@skip("why")`, `@tag("slow")`: one
    /// attribute per line before an item. One with an argument keeps it in
    /// its name, written the one way it may be.
    pub(crate) fn attributes(&mut self) -> PResult<Vec<Name>> {
        let mut attrs: Vec<Name> = Vec::new();
        while self.eat(&TokenKind::At) {
            let mut name = self.ident("an attribute, like `linear`")?;
            let word = name.text.clone();
            if !matches!(word.as_str(), "linear" | "must_use" | "skip" | "tag") {
                return Err(self
                    .error(
                        codes::EXPECTED,
                        name.span,
                        format!("unknown attribute `@{word}`"),
                    )
                    .with_hint(
                        "the attributes are `@linear`, `@must_use`, `@skip(\"why\")` and `@tag(\"name\")`",
                    ));
            }
            if matches!(word.as_str(), "skip" | "tag") {
                let text = self.attribute_text(&word, name.span)?;
                name.text = format!("{word}({})", str_literal(&text));
            }
            // A test may have several tags, but one of anything else.
            let twice = attrs
                .iter()
                .any(|a| a.text == name.text || (word == "skip" && a.text.starts_with("skip(")));
            if twice {
                return Err(self.error(
                    codes::EXPECTED,
                    name.span,
                    format!("`@{word}` is written twice"),
                ));
            }
            self.end_line()?;
            attrs.push(name);
        }
        Ok(attrs)
    }

    /// The `("text")` of `@skip` and `@tag`.
    fn attribute_text(&mut self, word: &str, span: Span) -> PResult<String> {
        let mut text = None;
        if self.eat(&TokenKind::LParen)
            && let TokenKind::Str(parts) = self.peek().clone()
            && let [StrPart::Text(t)] = parts.as_slice()
            && !trim_end(t).is_empty()
        {
            self.bump();
            if self.eat(&TokenKind::RParen) {
                text = Some(t.clone());
            }
        }
        text.ok_or_else(|| {
            let what = if word == "skip" { "a reason" } else { "a name" };
            let example = if word == "skip" { "why" } else { "slow" };
            self.error(
                codes::BAD_ATTRIBUTE,
                span,
                format!("`@{word}` takes {what} in quotes"),
            )
            .with_hint(format!("write `@{word}(\"{example}\")`"))
        })
    }

    /// `@level proved`, which must be the first line of the file.
    pub(crate) fn level_line(&mut self, start: veree_diagnostics::Span) -> PResult<ItemKind> {
        if !self.ast.items.is_empty() {
            return Err(self
                .error(
                    codes::EXPECTED,
                    start,
                    "`@level` must be the first line of the file",
                )
                .with_hint("move it above everything else, comments too"));
        }
        self.bump();
        self.bump();
        let level = self.ident("a proof level: `sketch`, `checked` or `proved`")?;
        self.end_line()?;
        Ok(ItemKind::Level(level))
    }

    /// `module a.b`, which must come first in the file (after `@level`).
    pub(crate) fn module_line(&mut self, start: veree_diagnostics::Span) -> PResult<ItemKind> {
        if self
            .ast
            .items
            .iter()
            .any(|i| !matches!(i.kind, ItemKind::Comment(_) | ItemKind::Level(_)))
        {
            return Err(self
                .error(
                    codes::EXPECTED,
                    start,
                    "`module` must be the first line of the file",
                )
                .with_hint("move it above every `use` and declaration"));
        }
        self.bump();
        let path = self.module_path()?;
        let comment = self.end_line()?;
        Ok(ItemKind::Module { path, comment })
    }

    /// `use a.b`, which must come before every declaration.
    pub(crate) fn use_line(&mut self, start: veree_diagnostics::Span) -> PResult<ItemKind> {
        if self.ast.items.iter().any(|i| {
            !matches!(
                i.kind,
                ItemKind::Comment(_)
                    | ItemKind::Level(_)
                    | ItemKind::Module { .. }
                    | ItemKind::Use { .. }
            )
        }) {
            return Err(self
                .error(
                    codes::EXPECTED,
                    start,
                    "`use` must come before every declaration",
                )
                .with_hint("put all `use` lines at the top of the file, after `module`"));
        }
        self.bump();
        let path = self.module_path()?;
        let comment = self.end_line()?;
        Ok(ItemKind::Use { path, comment })
    }

    /// A dotted module path such as `net.http`, as one name.
    pub(crate) fn module_path(&mut self) -> PResult<Name> {
        let mut path = self.value_name("a module name")?;
        while self.eat(&TokenKind::Dot) {
            let next = self.value_name("a module name")?;
            path = Name {
                text: format!("{}.{}", path.text, next.text),
                span: path.span.to(next.span),
            };
        }
        Ok(path)
    }
}
