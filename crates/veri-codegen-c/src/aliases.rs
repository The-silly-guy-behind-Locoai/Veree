//! Loop variables and `match` bindings that are part of a value the
//! function still owns. They read its arrays without a copy, so while
//! the loop's or the arm's code may replace, move or lend the value, what
//! is freed waits until that code ends (`veri_defer`, runtime.c).

use crate::FnGen;
use veri_ast::tast::*;
use veri_ast::walk::children;

/// The local a place starts at.
pub(crate) fn root(prog: &TProgram, e: TExprId) -> Option<LocalId> {
    match &prog.expr(e).kind {
        TExprKind::Local(l) => Some(*l),
        TExprKind::Field(b, _)
        | TExprKind::Index(b, _)
        | TExprKind::Wrap(b)
        | TExprKind::Unwrap(b)
        | TExprKind::Refine(b) => root(prog, *b),
        _ => None,
    }
}

/// The locals `e` itself, not its parts, may free something of: it
/// assigns to a place in one, takes from an array in one, lends one as
/// `&mut`, or moves one.
pub(crate) fn touched(prog: &TProgram, e: TExprId) -> Vec<LocalId> {
    match &prog.expr(e).kind {
        TExprKind::Local(l) if prog.moved.contains_key(&e) => vec![*l],
        TExprKind::Assign(target, _, _) | TExprKind::Pop(target) => {
            root(prog, *target).into_iter().collect()
        }
        TExprKind::Call(f, args) => args
            .iter()
            .zip(&prog.func(*f).modes)
            .filter(|(_, m)| **m == ParamMode::Mut)
            .filter_map(|(a, _)| root(prog, *a))
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether running `e` may free something the value of `l` holds.
fn disturbs(prog: &TProgram, e: TExprId, l: LocalId) -> bool {
    touched(prog, e).contains(&l) || children(prog, e).into_iter().any(|c| disturbs(prog, c, l))
}

impl FnGen<'_> {
    /// Whether names for parts of `whole` need frees to wait while
    /// `code` runs: `whole` is a place, and `code` may free it.
    pub(crate) fn alias_defers(&self, whole: TExprId, code: &[TExprId]) -> bool {
        if !self.frees || !crate::drops::needs_drop(self.prog, &self.prog.expr(whole).ty) {
            return false;
        }
        root(self.prog, whole).is_some_and(|l| code.iter().any(|c| disturbs(self.prog, *c, l)))
    }

    /// Open a scope in which frees wait, until [`FnGen::close_scope`] or
    /// a jump out of it.
    pub(crate) fn open_deferring(&mut self) {
        self.line("veri_defer++;");
        self.open_scope(false);
        if let Some(s) = self.scopes.last_mut() {
            s.defers = true;
        }
    }
}
