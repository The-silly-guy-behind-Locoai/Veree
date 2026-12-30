//! Finding the macro a call names, and checking that a call can be
//! expanded.

use crate::{Expander, MAX_DEPTH, Macro};
use veree_ast::*;
use veree_diagnostics::{Diagnostic, codes};

impl Expander<'_> {
    /// The macro a call names, or the error is reported.
    pub(crate) fn find(&mut self, name: &Name) -> Option<Macro> {
        let (table, key) = match name.text.split_once('.') {
            Some((alias, rest)) => match self.uses.iter().find(|(a, _)| a == alias) {
                Some((_, m)) => (*m, rest),
                None => {
                    let msg = format!("unknown module `{alias}`");
                    self.diags
                        .push(Diagnostic::new(codes::UNKNOWN_MACRO, name.span, msg));
                    return None;
                }
            },
            None => (self.module, name.text.as_str()),
        };
        match self.macros[table].get(key) {
            Some(m) if m.home != self.module && !m.public => {
                let msg = format!("the macro `{key}` is not `pub`");
                self.diags.push(
                    Diagnostic::new(codes::PRIVATE, name.span, msg)
                        .with_hint("write `pub macro` to use it from other modules"),
                );
                None
            }
            Some(m) => Some(m.clone()),
            None => {
                let msg = format!("unknown macro `{}!`", name.text);
                self.diags.push(
                    Diagnostic::new(codes::UNKNOWN_MACRO, name.span, msg)
                        .with_hint("declare it with `macro name(params) = expr`"),
                );
                None
            }
        }
    }

    /// The macro a call at `id` names, its arguments, and the expansion
    /// depth its copy would have; `None` (with the error reported, and
    /// the call made `()`) if it cannot be expanded.
    pub(crate) fn prepare(&mut self, id: ExprId) -> Option<(Macro, Vec<ExprId>, usize)> {
        let ExprKind::MacroCall { name, args } = self.out.expr(id).kind.clone() else {
            return None;
        };
        let span = self.out.expr(id).span;
        let found = self.find(&name);
        let depth = self.depth.get(&id.0).copied().unwrap_or(0) + 1;
        let fail = match &found {
            None => true,
            Some(m) if m.decl.params.len() != args.len() => {
                let msg = format!(
                    "`{}!` takes {} argument(s), found {}",
                    name.text,
                    m.decl.params.len(),
                    args.len()
                );
                self.diags
                    .push(Diagnostic::new(codes::BAD_MACRO, span, msg));
                true
            }
            Some(_) if depth > MAX_DEPTH => {
                let msg = format!("macros expand more than {MAX_DEPTH} deep here");
                self.diags.push(
                    Diagnostic::new(codes::BAD_MACRO, span, msg)
                        .with_hint("a macro probably calls itself"),
                );
                true
            }
            Some(_) => false,
        };
        if fail {
            self.out.exprs[id.0 as usize].kind = ExprKind::Unit;
            return None;
        }
        found.map(|m| (m, args, depth))
    }

    /// The macro a name means, without reporting anything.
    pub(crate) fn peek(&self, name: &Name) -> Option<&Macro> {
        match name.text.split_once('.') {
            Some((alias, rest)) => {
                let (_, m) = self.uses.iter().find(|(a, _)| a == alias)?;
                self.macros[*m].get(rest)
            }
            None => self.macros[self.module].get(&name.text),
        }
    }
}
