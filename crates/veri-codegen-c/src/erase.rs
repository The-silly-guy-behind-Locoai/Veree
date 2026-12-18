//! Proof erasure: the runtime checks `veri prove` showed can never fail
//! are left out of the C code.

use crate::FnGen;
use std::collections::BTreeSet;
use veri_ast::tast::*;
use veri_ast::walk::children;

/// The checks to leave out. A contract clause is left out only when it
/// was proved, calls no function and prints nothing (a call could print,
/// trap or recurse when the clause is evaluated), and every check inside
/// it is left out too: then evaluating it can have no visible effect.
pub fn erasable(prog: &TProgram, proved: &BTreeSet<Check>) -> BTreeSet<Check> {
    let mut out: BTreeSet<Check> = proved
        .iter()
        .filter(|c| !matches!(c, Check::Contract(_)))
        .copied()
        .collect();
    for c in proved {
        if let Check::Contract(cond) = c
            && quiet(prog, *cond, &out)
        {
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
        TExprKind::Neg(_) | TExprKind::Index(..) | TExprKind::Slice(..) => {
            erased.contains(&Check::Op(id))
        }
        TExprKind::Arith(..) if !matches!(e.ty, Ty::F64) => erased.contains(&Check::Op(id)),
        _ => true,
    };
    own && children(prog, id)
        .into_iter()
        .all(|c| quiet(prog, c, erased))
}

impl FnGen<'_> {
    /// Whether check `c` stays in the C code.
    pub fn keeps(&self, c: Check) -> bool {
        !self.erased.contains(&c)
    }
}
