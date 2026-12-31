//! Bit operations in the solver, where integers are mathematical ones.
//! Where an operation is simple arithmetic it is said exactly: `bit_not`,
//! a shift by a literal and `bit_and` with a literal mask of low bits.
//! Anything else is a function the solver knows little about: its result
//! is in the type's range, and a few facts that hold for all numbers.

use crate::exec::Exec;
use veree_ast::tast::*;
use veree_diagnostics::Span;

/// `k` where `n` is `2^k - 1`, the mask of the lowest `k` bits.
fn mask_bits(n: i64) -> Option<u32> {
    (n >= 0 && n & n.wrapping_add(1) == 0).then(|| n.count_ones())
}

fn power(k: u32) -> u128 {
    1u128 << k
}

impl Exec<'_> {
    pub(crate) fn bits(
        &mut self,
        id: TExprId,
        op: BitOp,
        a: TExprId,
        b: Option<TExprId>,
        span: Span,
    ) -> Option<String> {
        let width: u32 = if *self.ty(a) == Ty::I32 { 32 } else { 64 };
        let x = self.exec(a)?;
        let y = match b {
            Some(b) => self.exec(b)?,
            None => String::new(),
        };
        if let Some(b) = b
            && op.is_shift()
        {
            let msg = format!(
                "the shift amount `{}` is in range 0..{width}",
                self.text(self.span(b))
            );
            let goal = format!("(and (<= 0 {y}) (< {y} {width}))");
            self.goal(Check::Op(id), &goal, span, msg);
        }
        match self.exact_bits(op, a, b, &x, &y, width) {
            Some(r) => Some(r),
            None => Some(self.opaque_bits(id, op, &x, &y, width)),
        }
    }

    /// The operation as arithmetic, if it is simple arithmetic.
    fn exact_bits(
        &self,
        op: BitOp,
        a: TExprId,
        b: Option<TExprId>,
        x: &str,
        y: &str,
        width: u32,
    ) -> Option<String> {
        let literal = |e: TExprId| match self.prog.expr(e).kind {
            TExprKind::Int(n) => Some(n),
            _ => None,
        };
        let by = b
            .and_then(literal)
            .filter(|n| (0..i64::from(width)).contains(n))
            .map(|n| n as u32);
        match op {
            BitOp::Not => Some(format!("(- (- {x}) 1)")),
            BitOp::And => match b.and_then(literal).and_then(mask_bits) {
                Some(k) => Some(format!("(mod {x} {})", power(k))),
                None => literal(a)
                    .and_then(mask_bits)
                    .map(|k| format!("(mod {y} {})", power(k))),
            },
            BitOp::ShiftRight => by.map(|n| format!("(div {x} {})", power(n))),
            BitOp::ShiftLeft => by.map(|n| {
                let (half, all) = (power(width - 1), power(width));
                format!("(- (mod (+ (* {x} {}) {half}) {all}) {half})", power(n))
            }),
            BitOp::ShiftRightZeros => by.map(|n| match n {
                0 => x.to_string(),
                _ => format!("(div (mod {x} {}) {})", power(width), power(n)),
            }),
            BitOp::Or | BitOp::Xor | BitOp::CountOnes => None,
        }
    }

    /// The operation as a function of its operands, with true facts.
    fn opaque_bits(&mut self, id: TExprId, op: BitOp, x: &str, y: &str, width: u32) -> String {
        // `!` is in no other name the prover makes.
        let name = format!("bit!{}{width}", op.as_str());
        let two = op.has_argument();
        if self.bit_functions.insert(name.clone()) {
            let sorts = if two { "Int Int" } else { "Int" };
            self.smt
                .tell(&format!("(declare-fun {name} ({sorts}) Int)"));
        }
        let r = if two {
            format!("({name} {x} {y})")
        } else {
            format!("({name} {x})")
        };
        let ty = self.ty(id);
        self.typed(&r, &ty);
        match op {
            BitOp::And => {
                for side in [y, x] {
                    self.assume(format!("(=> (<= 0 {side}) (<= 0 {r} {side}))"));
                }
            }
            BitOp::Or | BitOp::Xor => {
                self.assume(format!("(=> (and (<= 0 {x}) (<= 0 {y})) (<= 0 {r}))"));
            }
            BitOp::CountOnes => self.assume(format!("(<= 0 {r} {width})")),
            _ => {}
        }
        r
    }
}
