//! Operands that a later one changes: `b.n + bump(&mut b)`.
//!
//! Operands are evaluated from left to right, and a number or string read
//! first is a value: what comes after it does not change it. A backend
//! writes a read as the name of the place, though, looked at when all
//! operands are done. So where a later operand changes something an
//! earlier one reads, the earlier one goes into a local of its own first.
//! (Where the earlier one is no copy but the place itself, the program is
//! an error: ownership/places.rs `steady`.)

use veree_ast::aliases::disturbs;
use veree_ast::tast::*;
use veree_ast::walk::children;

/// `old(xs)` of a value that holds an array is a copy made on entry: the
/// array itself is what the body changes.
pub(crate) fn copy_olds(prog: &mut TProgram) {
    for i in 0..prog.fns.len() {
        for k in 0..prog.fns[i].olds.len() {
            let e = prog.fns[i].olds[k].1;
            let TExpr { ty, span, .. } = prog.expr(e).clone();
            if prog.holds_array(&ty) {
                prog.fns[i].olds[k].1 = prog.add_expr(TExprKind::Clone(e), ty, span);
            }
        }
    }
}

pub(crate) fn hold_operands(prog: &mut TProgram) {
    for i in 0..prog.fns.len() {
        let body = prog.fns[i].body;
        hold(prog, i, body);
    }
}

fn hold(prog: &mut TProgram, f: usize, id: TExprId) {
    let parts = children(prog, id);
    for (i, (part, copied)) in operands(prog, id).into_iter().enumerate() {
        if copied
            && parts[i + 1..]
                .iter()
                .any(|later| reads_changed(prog, part, *later))
        {
            keep(prog, f, part);
        }
    }
    for c in parts {
        hold(prog, f, c);
    }
}

/// The operands of `id`, which a backend may look at together, and
/// whether each is a value rather than a place.
fn operands(prog: &TProgram, id: TExprId) -> Vec<(TExprId, bool)> {
    let e = prog.expr(id);
    let value = |c: TExprId| prog.is_copy(&prog.expr(c).ty);
    match &e.kind {
        TExprKind::Call(f, args) => args
            .iter()
            .zip(&prog.func(*f).modes)
            .map(|(a, m)| (*a, *m != ParamMode::Mut && value(*a)))
            .collect(),
        // These run their parts one after another.
        TExprKind::Block(_)
        | TExprKind::If(..)
        | TExprKind::Match(..)
        | TExprKind::Let(..)
        | TExprKind::Assign(..)
        | TExprKind::And(..)
        | TExprKind::Or(..)
        | TExprKind::Implies(..)
        | TExprKind::Assert(_)
        | TExprKind::Quantified { .. }
        | TExprKind::Unsafe { .. }
        | TExprKind::Loop {
            kind: TLoop::Each { .. } | TLoop::While(_) | TLoop::Forever,
            ..
        } => Vec::new(),
        TExprKind::Loop {
            kind: TLoop::Range { lo, .. },
            ..
        } => vec![(*lo, true)],
        _ => {
            let parts = children(prog, id).into_iter();
            parts.map(|c| (c, value(c))).collect()
        }
    }
}

/// Whether `e` reads a local that running `later` changes.
fn reads_changed(prog: &TProgram, e: TExprId, later: TExprId) -> bool {
    match &prog.expr(e).kind {
        TExprKind::Local(l) => disturbs(prog, later, *l),
        _ => children(prog, e)
            .into_iter()
            .any(|c| reads_changed(prog, c, later)),
    }
}

/// Make `e` a block that puts its value in a new local and gives that.
fn keep(prog: &mut TProgram, f: usize, e: TExprId) {
    let old = prog.expr(e).clone();
    let (ty, span) = (old.ty.clone(), old.span);
    let locals = &mut prog.fns[f].locals;
    let held = LocalId(locals.len() as u32);
    locals.push(Local {
        name: "held".into(),
        ty: ty.clone(),
        mutable: false,
    });
    let mut add = |kind, ty| {
        prog.exprs.push(TExpr { kind, ty, span });
        TExprId(prog.exprs.len() as u32 - 1)
    };
    let value = add(old.kind, ty.clone());
    let bind = add(TExprKind::Let(held, value), Ty::Unit);
    let read = add(TExprKind::Local(held), ty);
    prog.exprs[e.0 as usize].kind = TExprKind::Block(vec![bind, read]);
}
