//! Proof erasure: the runtime checks `veri prove` showed can never fail
//! are left out of the C code.

use crate::FnGen;
use std::collections::BTreeSet;
use veri_ast::tast::*;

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

/// The sub-expressions of a contract condition (which is an expression:
/// no statements, loops or assignments).
fn children(prog: &TProgram, id: TExprId) -> Vec<TExprId> {
    match &prog.expr(id).kind {
        TExprKind::Interp(parts) => parts
            .iter()
            .filter_map(|p| match p {
                TInterp::Value(v) => Some(*v),
                TInterp::Text(_) => None,
            })
            .collect(),
        TExprKind::Call(_, xs) | TExprKind::Array(xs) | TExprKind::Block(xs) => xs.clone(),
        TExprKind::Struct(xs) | TExprKind::Variant(_, xs) | TExprKind::Chain(xs, _) => xs.clone(),
        TExprKind::Print(a)
        | TExprKind::Neg(a)
        | TExprKind::Not(a)
        | TExprKind::Len(a)
        | TExprKind::Pop(a)
        | TExprKind::Is(a, _)
        | TExprKind::Field(a, _)
        | TExprKind::Wrap(a)
        | TExprKind::Unwrap(a)
        | TExprKind::Convert(a)
        | TExprKind::TryInto(a) => vec![*a],
        TExprKind::Arith(_, a, b)
        | TExprKind::Compare(_, a, b)
        | TExprKind::And(a, b)
        | TExprKind::Or(a, b)
        | TExprKind::Index(a, b)
        | TExprKind::Push(a, b)
        | TExprKind::Join(a, b)
        | TExprKind::Implies(a, b) => vec![*a, *b],
        TExprKind::Slice(a, lo, hi) => {
            let mut v = vec![*a];
            v.extend(lo.iter().chain(hi.iter()).copied());
            v
        }
        TExprKind::If(branches, otherwise) => {
            let mut v: Vec<TExprId> = branches.iter().flat_map(|(c, b)| [*c, *b]).collect();
            v.extend(otherwise.iter().copied());
            v
        }
        TExprKind::Match(s, arms) => {
            let mut v = vec![*s];
            v.extend(arms.iter().map(|a| a.body));
            v
        }
        TExprKind::Quantified { lo, hi, body, .. } => vec![*lo, *hi, *body],
        _ => vec![],
    }
}

impl FnGen<'_> {
    /// Whether check `c` stays in the C code.
    pub fn keeps(&self, c: Check) -> bool {
        !self.erased.contains(&c)
    }
}
