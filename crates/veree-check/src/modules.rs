//! Programs made of several files. Every type and function has a
//! qualified name: `geo.Point` for `Point` in module `geo`, and the plain
//! name in the file given on the command line. Inside a module, its own
//! names are written plainly; other modules' names are written through
//! the alias of a `use` line (`use shapes.geo` gives `geo.Point`), and
//! must be `pub`.

use crate::Checker;
use veree_ast::{Ast, ItemKind};
use veree_diagnostics::{Span, codes};

/// One file of a program, as the checker needs it.
pub struct Module<'a> {
    /// The dotted module path; empty for the file given on the command line.
    pub name: String,
    pub ast: &'a Ast,
    /// The file's text, used to quote contracts in runtime errors.
    pub src: &'a str,
    /// The offset of the file in the program (its spans start there).
    pub base: u32,
    /// The modules its `use` lines name: alias (the last part of the path)
    /// and index in the program's list of modules.
    pub uses: Vec<(String, usize)>,
}

impl<'a> Checker<'a> {
    /// Make module `m` the current one. Returns the previous one, for
    /// [`Checker::enter`] to go back to.
    pub(crate) fn enter(&mut self, m: usize) -> usize {
        let prev = self.module;
        let module = &self.modules[m];
        self.module = m;
        self.ast = module.ast;
        self.src = module.src;
        self.base = module.base;
        prev
    }

    /// The qualified name of `name` declared in module `m`.
    pub(crate) fn key_in(&self, m: usize, name: &str) -> String {
        let module = &self.modules[m].name;
        if module.is_empty() {
            name.to_string()
        } else {
            format!("{module}.{name}")
        }
    }

    /// The qualified name of `name` declared in the current module.
    pub(crate) fn key(&self, name: &str) -> String {
        self.key_in(self.module, name)
    }

    /// Whether the current module is one of the standard library (when it
    /// is the file given on the command line, by its own `module` line).
    pub(crate) fn in_std(&self) -> bool {
        let module = &self.modules[self.module];
        module.name.starts_with("std.")
            || module.ast.items.iter().any(|i| match &i.kind {
                ItemKind::Module { path, .. } => path.text.starts_with("std."),
                _ => false,
            })
    }

    /// The module a `use` line of the current file calls `alias`.
    pub(crate) fn module_alias(&self, alias: &str) -> Option<usize> {
        self.modules[self.module]
            .uses
            .iter()
            .find(|(a, _)| a == alias)
            .map(|(_, m)| *m)
    }

    /// The qualified name of a type or function name as written in the
    /// current module: `X` for its own, `alias.X` for another module's.
    /// Reports an unknown module, or a name that is not `pub`.
    pub(crate) fn resolve_key(&mut self, written: &str, span: Span) -> Option<String> {
        let Some((alias, rest)) = written.split_once('.') else {
            return Some(self.key(written));
        };
        let Some(m) = self.module_alias(alias) else {
            self.error_hint(
                codes::UNKNOWN_NAME,
                span,
                format!("unknown module `{alias}`"),
                format!("add `use {alias}` at the top of the file"),
            );
            return None;
        };
        let key = self.key_in(m, rest);
        if self.decl_spans.contains_key(&key) && !self.public.contains(&key) {
            self.private_error(rest, m, span);
        }
        Some(key)
    }

    /// Module function call `alias.f(args)`: the qualified name of `f`, or
    /// `None` if `alias` is not a module of this file.
    pub(crate) fn module_fn_key(&mut self, alias: &str, f: &str, span: Span) -> Option<String> {
        if self.lookup(alias).is_some() {
            return None;
        }
        self.module_alias(alias)?;
        self.resolve_key(&format!("{alias}.{f}"), span)
    }

    pub(crate) fn private_error(&mut self, name: &str, m: usize, span: Span) {
        let module = self.modules[m].name.clone();
        let msg = format!("`{name}` is private to module `{module}`");
        let hint = format!("declare it with `pub` in `{module}`, or use it only there");
        self.error_hint(codes::PRIVATE, span, msg, hint);
    }
}
