//! The lines around items: attributes (`@linear`), `module a.b` and
//! `use a.b`.

use crate::{PResult, Parser};
use veree_ast::*;
use veree_diagnostics::codes;
use veree_lexer::TokenKind;

impl Parser {
    /// `@linear`, `@must_use`: one attribute per line before an item.
    pub(crate) fn attributes(&mut self) -> PResult<Vec<Name>> {
        let mut attrs = Vec::new();
        while self.eat(&TokenKind::At) {
            let name = self.ident("an attribute, like `linear`")?;
            if !matches!(name.text.as_str(), "linear" | "must_use") {
                return Err(self
                    .error(
                        codes::EXPECTED,
                        name.span,
                        format!("unknown attribute `@{}`", name.text),
                    )
                    .with_hint("the attributes are `@linear` and `@must_use`"));
            }
            if attrs.iter().any(|a: &Name| a.text == name.text) {
                return Err(self.error(
                    codes::EXPECTED,
                    name.span,
                    format!("`@{}` is written twice", name.text),
                ));
            }
            self.end_line()?;
            attrs.push(name);
        }
        Ok(attrs)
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
