//! Bit operations, on WebAssembly's own instructions.

use crate::encode::Val;
use crate::encode::op::*;
use crate::func::FnGen;
use veree_ast::tast::*;

impl FnGen<'_, '_> {
    pub(crate) fn bits(&mut self, id: TExprId, op: BitOp, a: TExprId, b: Option<TExprId>) {
        let narrow = self.ty(a) == Ty::I32;
        let val = if narrow { Val::I32 } else { Val::I64 };
        self.expr(a);
        let x = self.stash(val);
        let y = b.map(|b| {
            self.expr(b);
            if op.is_shift() {
                if self.keeps(Check::Op(id)) {
                    let span = self.cx.prog.expr(id).span;
                    let (loc, check) = (self.cx.loc(span), self.cx.rt.shift_amount);
                    self.c().i64_const(if narrow { 32 } else { 64 });
                    self.c().i32_const(loc);
                    self.c().call(check);
                }
                // The amount is an i64; an i32 is shifted by an i32.
                if narrow {
                    self.c().op(I32_WRAP_I64);
                }
            }
            self.stash(val)
        });
        self.c().local_get(x);
        if let Some(y) = y {
            self.c().local_get(y);
        }
        let pick = |wide: u8, small: u8| if narrow { small } else { wide };
        match op {
            BitOp::And => self.c().op(pick(I64_AND, I32_AND)),
            BitOp::Or => self.c().op(pick(I64_OR, I32_OR)),
            BitOp::Xor => self.c().op(pick(I64_XOR, I32_XOR)),
            BitOp::Not => {
                if narrow {
                    self.c().i32_const(-1);
                } else {
                    self.c().i64_const(-1);
                }
                self.c().op(pick(I64_XOR, I32_XOR));
            }
            BitOp::ShiftLeft => self.c().op(pick(I64_SHL, I32_SHL)),
            BitOp::ShiftRight => self.c().op(pick(I64_SHR_S, I32_SHR_S)),
            BitOp::ShiftRightZeros => self.c().op(pick(I64_SHR_U, I32_SHR_U)),
            BitOp::CountOnes => {
                self.c().op(pick(I64_POPCNT, I32_POPCNT));
                if narrow {
                    self.c().op(I64_EXTEND_I32_U);
                }
            }
        }
    }
}
