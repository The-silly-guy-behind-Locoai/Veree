//! Bit operations. JavaScript's own operators work on 32 bits for Numbers
//! and on unbounded two's complement for BigInts.

use crate::FnGen;
use veree_ast::tast::*;

impl FnGen<'_, '_> {
    pub(crate) fn bits(
        &mut self,
        id: TExprId,
        op: BitOp,
        a: TExprId,
        b: Option<TExprId>,
    ) -> String {
        let narrow = self.prog.expr(a).ty == Ty::I32;
        let width = if narrow { 32 } else { 64 };
        let span = self.prog.expr(id).span;
        let x = self.expr(a);
        let mut y = b.map(|b| self.expr(b)).unwrap_or_default();
        if op.is_shift() {
            if self.keeps(Check::Op(id)) {
                y = format!("veree_shift({y}, {width}, {})", self.loc(span));
            }
            if narrow {
                y = format!("Number({y})");
            }
        }
        let value = match op {
            BitOp::And => format!("({x} & {y})"),
            BitOp::Or => format!("({x} | {y})"),
            BitOp::Xor => format!("({x} ^ {y})"),
            BitOp::Not => format!("(~{x})"),
            BitOp::ShiftLeft if narrow => format!("({x} << {y})"),
            BitOp::ShiftLeft => format!("BigInt.asIntN(64, {x} << {y})"),
            BitOp::ShiftRight => format!("({x} >> {y})"),
            BitOp::ShiftRightZeros if narrow => format!("(({x} >>> {y}) | 0)"),
            BitOp::ShiftRightZeros => {
                format!("BigInt.asIntN(64, BigInt.asUintN(64, {x}) >> {y})")
            }
            BitOp::CountOnes => format!("veree_ones{width}({x})"),
        };
        self.bind(&value)
    }
}
