//! Bit operations: C's own operators where C gives them one meaning,
//! otherwise a helper of the runtime.

use crate::FnGen;
use veree_ast::tast::*;

impl FnGen<'_> {
    pub(crate) fn bits(
        &mut self,
        id: TExprId,
        op: BitOp,
        a: TExprId,
        b: Option<TExprId>,
    ) -> String {
        let width = if self.prog.expr(a).ty == Ty::I32 {
            32
        } else {
            64
        };
        let span = self.prog.expr(id).span;
        let ty = self.prog.expr(id).ty.clone();
        let x = self.expr(a);
        let mut y = b.map(|b| self.expr(b)).unwrap_or_default();
        if op.is_shift() && self.keeps(Check::Op(id)) {
            y = format!("veree_shift_amount({y}, {width}, {})", self.loc(span));
        }
        let value = match op {
            BitOp::And => format!("({x} & {y})"),
            BitOp::Or => format!("({x} | {y})"),
            BitOp::Xor => format!("({x} ^ {y})"),
            BitOp::Not => format!("(~{x})"),
            BitOp::ShiftLeft => format!("veree_shl{width}({x}, {y})"),
            BitOp::ShiftRight => format!("veree_shr{width}({x}, {y})"),
            BitOp::ShiftRightZeros => format!("veree_zshr{width}({x}, {y})"),
            BitOp::CountOnes => format!("veree_ones{width}({x})"),
        };
        self.bind(&ty, &value)
    }
}
