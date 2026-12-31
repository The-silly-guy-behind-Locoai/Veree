//! Which C functions the code that runs can get to. Only programs built
//! as C can call them.

use crate::tast::*;
use std::collections::{BTreeSet, VecDeque};

/// The first `extern` function that running `roots` can call, nearest
/// first: through calls, function values, refinements and contracts.
pub fn first_extern(prog: &TProgram, roots: &[FnId]) -> Option<FnId> {
    if prog.externs.is_empty() {
        return None;
    }
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    let mut queue: VecDeque<FnId> = roots.iter().copied().collect();
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id.0) {
            continue;
        }
        if prog.externs.contains_key(&id) {
            return Some(id);
        }
        let f = prog.func(id);
        let mut exprs: Vec<TExprId> = vec![f.body];
        exprs.extend(f.requires.iter().chain(&f.ensures).map(|c| c.cond));
        exprs.extend(f.olds.iter().map(|(_, e)| *e));
        while let Some(e) = exprs.pop() {
            match &prog.expr(e).kind {
                TExprKind::Call(g, _)
                | TExprKind::Closure(Closure::Named(g) | Closure::Lambda { func: g, .. }) => {
                    queue.push_back(*g);
                }
                TExprKind::Refine(_) => {
                    if let Ty::Distinct(t) = prog.expr(e).ty
                        && let TypeDef::Distinct {
                            refine: Some(r), ..
                        } = prog.type_def(t)
                    {
                        queue.push_back(r.pred);
                    }
                }
                _ => {}
            }
            exprs.extend(crate::walk::children(prog, e));
        }
    }
    None
}
