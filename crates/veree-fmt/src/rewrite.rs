//! The formatter's rewrites of equivalent forms into the canonical one.

use crate::printer::Printer;
use veree_ast::*;

impl Printer<'_> {
    /// `x = x + e` is written `x += e`.
    pub(crate) fn canonical_assign(
        &self,
        target: ExprId,
        op: AssignOp,
        value: ExprId,
    ) -> (AssignOp, ExprId) {
        if op != AssignOp::Set {
            return (op, value);
        }
        if let ExprKind::Binary(bin, left, right) = &self.ast.expr(value).kind {
            let new_op = match bin {
                BinOp::Add => AssignOp::Add,
                BinOp::Sub => AssignOp::Sub,
                BinOp::Mul => AssignOp::Mul,
                _ => return (op, value),
            };
            if self.same_place(target, *left) {
                return (new_op, *right);
            }
        }
        (op, value)
    }

    /// Structural equality of two simple places with no side effects.
    fn same_place(&self, a: ExprId, b: ExprId) -> bool {
        match (&self.ast.expr(a).kind, &self.ast.expr(b).kind) {
            (ExprKind::Name(x), ExprKind::Name(y)) => x == y,
            (ExprKind::Int(x), ExprKind::Int(y)) => x == y,
            (ExprKind::Field(x, f), ExprKind::Field(y, g)) => {
                f.text == g.text && self.same_place(*x, *y)
            }
            (ExprKind::Index(x, i), ExprKind::Index(y, j)) => {
                self.same_place(*x, *y) && self.same_place(*i, *j)
            }
            _ => false,
        }
    }
}
