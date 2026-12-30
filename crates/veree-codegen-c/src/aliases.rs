//! Loop variables and `match` bindings that are part of a value the
//! function still owns. They read its arrays without a copy, so while
//! the loop's or the arm's code may replace, move or lend the value, what
//! is freed waits until that code ends (`veree_defer`, runtime.c).

use crate::FnGen;
use veree_ast::aliases::{disturbs, root};
use veree_ast::tast::*;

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
        self.line("veree_defer++;");
        self.open_scope(false);
        if let Some(s) = self.scopes.last_mut() {
            s.defers = true;
        }
    }
}
