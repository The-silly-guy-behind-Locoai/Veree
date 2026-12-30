//! Which locals a piece of typed code changes, for backends that free
//! memory: loop variables and `match` bindings are names for parts of a
//! value the function still owns, read without a copy, so what the value
//! gives up must stay while they are in use.

use crate::tast::*;
use crate::walk::children;

/// The local a place starts at.
pub fn root(prog: &TProgram, e: TExprId) -> Option<LocalId> {
    match &prog.expr(e).kind {
        TExprKind::Local(l) => Some(*l),
        TExprKind::Field(b, _)
        | TExprKind::Index(b, _)
        | TExprKind::Wrap(b)
        | TExprKind::Unwrap(b)
        | TExprKind::Refine(b) => root(prog, *b),
        _ => None,
    }
}

/// The locals `e` itself, not its parts, may free something of: it
/// assigns to a place in one, takes from an array in one, lends one as
/// `&mut`, or moves one.
pub fn touched(prog: &TProgram, e: TExprId) -> Vec<LocalId> {
    match &prog.expr(e).kind {
        TExprKind::Local(l) if prog.moved.contains_key(&e) => vec![*l],
        TExprKind::Assign(target, _, _) | TExprKind::Pop(target) => {
            root(prog, *target).into_iter().collect()
        }
        TExprKind::Call(f, args) => args
            .iter()
            .zip(&prog.func(*f).modes)
            .filter(|(_, m)| **m == ParamMode::Mut)
            .filter_map(|(a, _)| root(prog, *a))
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether running `e` may free something the value of `l` holds.
pub fn disturbs(prog: &TProgram, e: TExprId, l: LocalId) -> bool {
    touched(prog, e).contains(&l) || children(prog, e).into_iter().any(|c| disturbs(prog, c, l))
}
