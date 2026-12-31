//! Walking the typed AST: the sub-expressions of an expression, and what
//! a loop body can change.

use veree_ast::tast::*;
use veree_ast::walk::children;

impl Effects {
    /// Whether the arrays `l` holds are those it held before, or made by
    /// the code since.
    pub fn keeps_own(&self, l: LocalId) -> bool {
        !(self.replaced.contains(&l) || self.moves && self.lent.contains(&l))
    }
}

/// What a loop body can change.
#[derive(Default)]
pub struct Effects {
    /// The locals it assigns: the root of each assignment target, and of
    /// each place it lends as `&mut` (the call writes it back).
    pub assigned: Vec<LocalId>,
    /// Those of them that it lends.
    pub lent: Vec<LocalId>,
    /// Those of them whose arrays it can replace by others.
    pub replaced: Vec<LocalId>,
    /// It can move an array it did not make into a call, which can leave
    /// it in something lent.
    pub moves: bool,
    /// The array-valued expressions whose arrays it can change (the
    /// target of `push`, `pop` and `xs[i] = v`, and call arguments).
    pub touched: Vec<TExprId>,
    /// Those of them whose length it can change.
    pub resized: Vec<TExprId>,
    /// It can create arrays.
    pub allocates: bool,
}

pub fn effects(prog: &TProgram, keeps: &[bool], id: TExprId, fx: &mut Effects) {
    own_effects(prog, keeps, id, fx);
    for c in children(prog, id) {
        effects(prog, keeps, c, fx);
    }
}

/// What `id` changes itself, apart from its sub-expressions.
pub fn own_effects(prog: &TProgram, keeps: &[bool], id: TExprId, fx: &mut Effects) {
    let kind = &prog.expr(id).kind;
    match kind {
        TExprKind::Assign(target, _, _) => {
            if let Some(l) = assigned(prog, *target, fx)
                && crate::sorts::reaches_array(prog, &prog.expr(*target).ty)
            {
                fx.replaced.push(l);
            }
        }
        TExprKind::Push(a, _) | TExprKind::Pop(a) => {
            fx.touched.push(*a);
            fx.resized.push(*a);
        }
        TExprKind::Array(_) | TExprKind::Slice(..) => fx.allocates = true,
        TExprKind::Call(callee, args) => {
            fx.allocates = true;
            let f = prog.func(*callee);
            for ((a, p), mode) in args.iter().zip(&f.params).zip(&f.modes) {
                // An array changes in the heap, and stays the same array.
                let array = matches!(f.locals[p.0 as usize].ty, Ty::Array(_));
                if *mode == ParamMode::Mut && !array {
                    let l = assigned(prog, *a, fx);
                    fx.lent.extend(l);
                }
                let made = matches!(
                    prog.expr(*a).kind,
                    TExprKind::Array(_)
                        | TExprKind::Slice(..)
                        | TExprKind::Clone(_)
                        | TExprKind::Call(..)
                );
                if *mode == ParamMode::Owned && !made {
                    fx.moves |= crate::sorts::reaches_array(prog, &prog.expr(*a).ty);
                }
            }
            // Some change no array that already exists, and none changes
            // what it is only shown (`&T`).
            if !keeps.get(callee.0 as usize).is_some_and(|k| *k) {
                let arrays = args.iter().zip(&f.modes).filter(|(a, mode)| {
                    **mode != ParamMode::Shared
                        && crate::sorts::reaches_array(prog, &prog.expr(**a).ty)
                });
                let arrays: Vec<TExprId> = arrays.map(|(a, _)| *a).collect();
                fx.touched.extend(&arrays);
                fx.resized.extend(&arrays);
            }
        }
        _ => {}
    }
}

/// Code that changes `place` changes the local it is in, which this
/// returns, or the array.
fn assigned(prog: &TProgram, place: TExprId, fx: &mut Effects) -> Option<LocalId> {
    match &prog.expr(place).kind {
        TExprKind::Local(l) => {
            if !fx.assigned.contains(l) {
                fx.assigned.push(*l);
            }
            Some(*l)
        }
        TExprKind::Field(base, _) | TExprKind::Unwrap(base) => assigned(prog, *base, fx),
        TExprKind::Index(base, _) => {
            fx.touched.push(*base);
            None
        }
        _ => None,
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
    // C writes into the arrays it is lent with `&mut`.
    if matches!(prog.expr(f.body).kind, TExprKind::Extern(_)) {
        return !f.modes.contains(&ParamMode::Mut);
    }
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
            // An extern function is known only by its contracts.
            if !f.ensures.is_empty() || matches!(prog.expr(f.body).kind, TExprKind::Extern(_)) {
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
