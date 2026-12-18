//! Walking the typed AST: the sub-expressions of an expression, and what
//! a loop body can change.

use veri_ast::tast::*;
use veri_ast::walk::children;

/// What a loop body can change.
#[derive(Default)]
pub struct Effects {
    /// The locals it assigns (the root of each assignment target).
    pub assigned: Vec<LocalId>,
    /// The array-valued expressions whose arrays it can change (the
    /// target of `push`, `pop` and `xs[i] = v`, and call arguments).
    pub touched: Vec<TExprId>,
    /// It can create arrays.
    pub allocates: bool,
}

pub fn effects(prog: &TProgram, keeps: &[bool], id: TExprId, fx: &mut Effects) {
    let kind = &prog.expr(id).kind;
    match kind {
        TExprKind::Assign(target, _, _) => {
            let mut place = *target;
            loop {
                match &prog.expr(place).kind {
                    TExprKind::Local(l) => {
                        if !fx.assigned.contains(l) {
                            fx.assigned.push(*l);
                        }
                        break;
                    }
                    TExprKind::Field(base, _) => place = *base,
                    TExprKind::Index(base, _) => {
                        fx.touched.push(*base);
                        break;
                    }
                    _ => break,
                }
            }
        }
        TExprKind::Push(a, _) | TExprKind::Pop(a) => fx.touched.push(*a),
        TExprKind::Array(_) | TExprKind::Slice(..) => fx.allocates = true,
        TExprKind::Call(callee, args) => {
            fx.allocates = true;
            if keeps[callee.0 as usize] {
                // Changes no array that already exists.
            } else {
                fx.touched.extend(
                    args.iter()
                        .filter(|a| crate::sorts::reaches_array(prog, &prog.expr(**a).ty)),
                );
            }
        }
        _ => {}
    }
    for c in children(prog, id) {
        effects(prog, keeps, c, fx);
    }
}

/// Which functions leave every array that existed before the call as it
/// was: their bodies change only arrays they made themselves (a local
/// that only ever holds an array literal or a slice, which copies), and
/// call only such functions. A call to one of them changes no argument.
pub fn keeps_arrays(prog: &TProgram) -> Vec<bool> {
    let mut keeps = vec![true; prog.fns.len()];
    loop {
        let mut changed = false;
        for (i, f) in prog.fns.iter().enumerate() {
            if keeps[i] && !body_keeps(prog, f, &keeps) {
                keeps[i] = false;
                changed = true;
            }
        }
        if !changed {
            return keeps;
        }
    }
}

fn body_keeps(prog: &TProgram, f: &TFn, keeps: &[bool]) -> bool {
    let mut owned = vec![true; f.locals.len()];
    for p in &f.params {
        owned[p.0 as usize] = false;
    }
    let mut all = vec![f.body];
    let mut i = 0;
    while i < all.len() {
        let kids = children(prog, all[i]);
        all.extend(kids);
        i += 1;
    }
    let fresh = |e: TExprId| {
        matches!(
            prog.expr(e).kind,
            TExprKind::Array(_) | TExprKind::Slice(..)
        )
    };
    for &e in &all {
        match &prog.expr(e).kind {
            TExprKind::Let(l, v) if !fresh(*v) => owned[l.0 as usize] = false,
            TExprKind::Assign(t, _, v) => {
                if let TExprKind::Local(l) = prog.expr(*t).kind
                    && !fresh(*v)
                {
                    owned[l.0 as usize] = false;
                }
            }
            TExprKind::Loop {
                kind: TLoop::Each { var, .. } | TLoop::Range { var, .. },
                ..
            } => owned[var.0 as usize] = false,
            TExprKind::Match(_, arms) => {
                for arm in arms {
                    if let TPattern::Tag { bindings, .. } = &arm.pattern {
                        for (_, l) in bindings {
                            owned[l.0 as usize] = false;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let own = |e: TExprId| matches!(prog.expr(e).kind, TExprKind::Local(l) if owned[l.0 as usize]);
    all.iter().all(|&e| match &prog.expr(e).kind {
        TExprKind::Push(a, _) | TExprKind::Pop(a) => own(*a),
        TExprKind::Assign(t, _, _) => match &prog.expr(*t).kind {
            TExprKind::Index(base, _) => own(*base),
            TExprKind::Field(..) => {
                // A field of an array element changes that array.
                let mut place = *t;
                loop {
                    match &prog.expr(place).kind {
                        TExprKind::Field(b, _) => place = *b,
                        TExprKind::Index(b, _) => break own(*b),
                        _ => break true,
                    }
                }
            }
            _ => true,
        },
        TExprKind::Call(callee, _) => keeps[callee.0 as usize],
        _ => true,
    })
}

/// Which functions a call can run in place (their value is then known
/// exactly): those with no `ensures`, whose body has no loop or `return`.
pub fn inlinable(prog: &TProgram) -> Vec<bool> {
    prog.fns
        .iter()
        .map(|f| {
            if !f.ensures.is_empty() {
                return false;
            }
            let mut stack = vec![f.body];
            while let Some(e) = stack.pop() {
                if matches!(
                    prog.expr(e).kind,
                    TExprKind::Loop { .. } | TExprKind::Return(_)
                ) {
                    return false;
                }
                stack.extend(children(prog, e));
            }
            true
        })
        .collect()
}
