//! Proof erasure: which runtime checks a backend may leave out because
//! `veree prove` showed they can never fail. Shared by every backend.

use crate::tast::*;
use crate::walk::children;
use std::collections::BTreeSet;

/// The checks to leave out. A contract clause is left out only when it
/// was proved, calls no function and prints nothing (a call could print,
/// trap or recurse when the clause is evaluated), and every check inside
/// it is left out too: then evaluating it can have no visible effect.
/// A refinement check calls its predicate, so it is left out only when
/// the predicate's body is quiet in the same way.
pub fn erasable(prog: &TProgram, proved: &BTreeSet<Check>) -> BTreeSet<Check> {
    let mut out: BTreeSet<Check> = proved
        .iter()
        .filter(|c| !matches!(c, Check::Contract(_) | Check::Refine(_)))
        .copied()
        .collect();
    for c in proved {
        let quiet_check = match c {
            Check::Contract(cond) => quiet(prog, *cond, &out),
            Check::Refine(id) => {
                let target = match &prog.expr(*id).kind {
                    TExprKind::Assign(t, ..) => *t,
                    _ => *id,
                };
                prog.refinement(&prog.expr(target).ty)
                    .is_some_and(|r| quiet(prog, prog.func(r.pred).body, &out))
            }
            _ => false,
        };
        if quiet_check {
            out.insert(*c);
        }
    }
    out
}

/// No call, no print, and every check inside is erased.
fn quiet(prog: &TProgram, id: TExprId, erased: &BTreeSet<Check>) -> bool {
    let e = prog.expr(id);
    let own = match &e.kind {
        TExprKind::Call(..) | TExprKind::Print(_) => false,
        TExprKind::Neg(_) | TExprKind::Index(..) | TExprKind::Slice(..) | TExprKind::Byte(..) => {
            erased.contains(&Check::Op(id))
        }
        TExprKind::Bits(op, ..) if op.is_shift() => erased.contains(&Check::Op(id)),
        TExprKind::Arith(..) if !matches!(e.ty, Ty::F64) => erased.contains(&Check::Op(id)),
        _ => true,
    };
    own && children(prog, id)
        .into_iter()
        .all(|c| quiet(prog, c, erased))
}
