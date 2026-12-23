//! Which functions the export can write: pure functions over integers
//! and booleans whose bodies use only what has a Lean meaning here.

use veri_ast::tast::*;

/// Why a function is left out, or `None` if it can be exported given
/// that the functions it calls are.
pub(crate) fn reason(prog: &TProgram, f: &TFn) -> Option<String> {
    if f.name.contains('[') {
        return Some("it is a copy of a generic function".into());
    }
    // The first by name: the order effects are found in is not fixed.
    if let Some(e) = f.effects.iter().min() {
        return Some(format!("it has the effect `{e}`"));
    }
    for &p in &f.params {
        let ty = &f.locals[p.0 as usize].ty;
        if !number_or_bool(prog, ty) {
            return Some(format!(
                "its parameter type `{}` has no Lean form here",
                prog.ty_name(ty)
            ));
        }
    }
    if !number_or_bool(prog, &f.ret) {
        return Some(format!(
            "its result type `{}` has no Lean form here",
            prog.ty_name(&f.ret)
        ));
    }
    let mut out = None;
    let mut seen = |e: TExprId| {
        if out.is_none() {
            out = node_reason(prog, e);
        }
    };
    for c in f.requires.iter().chain(&f.ensures) {
        walk(prog, c.cond, &mut seen);
    }
    walk(prog, f.body, &mut seen);
    out
}

/// The functions `f` calls, in its contracts and body, apart from itself.
pub(crate) fn callees(prog: &TProgram, f: &TFn) -> Vec<FnId> {
    let mut out = Vec::new();
    let mut add = |e: TExprId| {
        if let TExprKind::Call(g, _) = &prog.expr(e).kind
            && !out.contains(g)
            && prog.func(*g).name != f.name
        {
            out.push(*g);
        }
    };
    for c in f.requires.iter().chain(&f.ensures) {
        walk(prog, c.cond, &mut add);
    }
    walk(prog, f.body, &mut add);
    out
}

/// Whether values of `ty` are integers or booleans: `i64`, `i32`,
/// `bool`, or a distinct type over one of them without a predicate.
pub(crate) fn number_or_bool(prog: &TProgram, ty: &Ty) -> bool {
    match ty {
        Ty::I64 | Ty::I32 | Ty::Bool => true,
        Ty::Distinct(id) => match prog.type_def(*id) {
            TypeDef::Distinct {
                base, refine: None, ..
            } => number_or_bool(prog, base),
            _ => false,
        },
        _ => false,
    }
}

/// What makes this one node unexportable, if anything.
fn node_reason(prog: &TProgram, e: TExprId) -> Option<String> {
    let x = prog.expr(e);
    let what = match &x.kind {
        TExprKind::Int(_)
        | TExprKind::Bool(_)
        | TExprKind::Unit
        | TExprKind::Local(_)
        | TExprKind::Call(..)
        | TExprKind::Neg(_)
        | TExprKind::Not(_)
        | TExprKind::Arith(..)
        | TExprKind::Compare(..)
        | TExprKind::Chain(..)
        | TExprKind::And(..)
        | TExprKind::Or(..)
        | TExprKind::Implies(..)
        | TExprKind::Wrap(_)
        | TExprKind::Unwrap(_)
        | TExprKind::Convert(_)
        | TExprKind::Block(_)
        | TExprKind::If(..)
        | TExprKind::Let(..)
        | TExprKind::Quantified { .. } => return None,
        TExprKind::Assign(place, _, _) => {
            if matches!(prog.expr(*place).kind, TExprKind::Local(_)) {
                return None;
            }
            "an assignment to a field or an element"
        }
        TExprKind::Loop {
            kind, decreases, ..
        } => match kind {
            TLoop::While(_) if decreases.is_some() => return None,
            TLoop::Range { .. } => return None,
            TLoop::While(_) => "a loop without `decreases`",
            TLoop::Forever => "a `for:` loop",
            TLoop::Each { .. } => "a loop over an array",
        },
        TExprKind::Return(_) => "`return`",
        TExprKind::Break | TExprKind::Continue => "`break` or `continue`",
        TExprKind::Assert(c) if c.recursion.is_some() => return None,
        TExprKind::Assert(_) => "`assert`",
        TExprKind::Match(..) => "`match`",
        TExprKind::Unsafe { .. } => "an `unsafe:` block",
        TExprKind::Todo => "`todo()`",
        TExprKind::Steps => "`steps`",
        _ => "a value that is not an integer or a boolean",
    };
    if !matches!(x.ty, Ty::Unit | Ty::Never) && !number_or_bool(prog, &x.ty) {
        return Some(format!("it uses a value of type `{}`", prog.ty_name(&x.ty)));
    }
    Some(format!("it uses {what}"))
}

/// Call `f` on `e` and every node under it, contracts of loops included.
pub(crate) fn walk(prog: &TProgram, e: TExprId, f: &mut dyn FnMut(TExprId)) {
    f(e);
    for c in veri_ast::walk::children(prog, e) {
        walk(prog, c, f);
    }
}

/// Whether `f` calls itself.
pub(crate) fn recursive(prog: &TProgram, f: &TFn) -> bool {
    let mut out = false;
    walk(prog, f.body, &mut |e| {
        if let TExprKind::Call(g, _) = &prog.expr(e).kind
            && prog.func(*g).name == f.name
        {
            out = true;
        }
    });
    out
}
