//! What a failing comparison compared. In a `test` block (and for an
//! example line) `veree test` shows both sides of `a == b` and the like.

use crate::eval::{Flow, Frame, Interp};
use crate::show::show_cut;
use veree_ast::tast::*;

impl Interp<'_> {
    /// An `assert`'s condition. In the test itself, a comparison that does
    /// not hold keeps both of its sides.
    pub(crate) fn asserted(&mut self, frame: &mut Frame, c: &TContract) -> Result<bool, Flow> {
        let mine = self.explain && self.depth == 1 && !c.trusted && c.recursion.is_none();
        let prog = self.prog;
        match prog.expr(c.cond).kind {
            TExprKind::Compare(op, l, r) if mine => {
                self.spec += 1;
                let sides = self
                    .eval(frame, l)
                    .and_then(|a| Ok((a, self.eval(frame, r)?)));
                self.spec -= 1;
                let (a, b) = sides?;
                let holds = crate::ops::compare(op, &a, &b);
                if !holds {
                    let left = show_cut(prog, &a, &prog.expr(l).ty);
                    let right = show_cut(prog, &b, &prog.expr(r).ty);
                    self.comparison = Some((left, right));
                }
                Ok(holds)
            }
            _ => Ok(self.spec_eval(frame, c.cond)?.bool()),
        }
    }
}
