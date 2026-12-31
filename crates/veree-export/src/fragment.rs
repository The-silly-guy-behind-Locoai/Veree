//! Which functions the export can write: pure functions over integers,
//! booleans, text, arrays, and structs and sum types of them whose bodies use
//! only what has a Lean meaning here.

use veree_ast::tast::*;

/// Why a function is left out, or `None` if it can be exported given
/// that the functions it calls are.
pub(crate) fn reason(prog: &TProgram, f: &TFn) -> Option<String> {
    if f.name.contains('[') {
        return Some("it is a copy of a generic function".into());
    }
    // `main/fn1`: a lambda's body (veree-check closures.rs).
    if f.name.contains('/') {
        return Some("it is the body of a function value".into());
    }
    // The first by name: the order effects are found in is not fixed.
    if let Some(e) = f.effects.iter().min() {
        return Some(format!("it has the effect `{e}`"));
    }
    for &p in &f.params {
        let ty = &f.locals[p.0 as usize].ty;
        if !lean_type(prog, ty) {
            return Some(format!(
                "its parameter type `{}` has no Lean form here",
                prog.ty_name(ty)
            ));
        }
    }
    if !lean_type(prog, &f.ret) {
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

/// Whether values of `ty` are integers, booleans or text: `i64`, `i32`,
/// `bool`, `Str`, or a distinct type over one of them without a predicate.
pub(crate) fn simple(prog: &TProgram, ty: &Ty) -> bool {
    match ty {
        Ty::I64 | Ty::I32 | Ty::Bool | Ty::Str => true,
        Ty::Distinct(id) => match prog.type_def(*id) {
            TypeDef::Distinct {
                base, refine: None, ..
            } => simple(prog, base),
            _ => false,
        },
        _ => false,
    }
}

/// Whether values of `ty` have a Lean form: integers, booleans
/// and text ([`simple`]), structs and sum types (not copies of generic
/// ones, and not holding themselves) whose fields have one, which become
/// Lean structures and inductive types, and `Option` and arrays (`List`)
/// of such a type.
pub(crate) fn lean_type(prog: &TProgram, ty: &Ty) -> bool {
    lean_type_in(prog, ty, &mut Vec::new())
}

/// [`lean_type`], inside the types `outer`.
fn lean_type_in(prog: &TProgram, ty: &Ty, outer: &mut Vec<TypeId>) -> bool {
    if simple(prog, ty) {
        return true;
    }
    let id = match ty {
        Ty::Option(inner) | Ty::Array(inner) => return lean_type_in(prog, inner, outer),
        Ty::Struct(id) | Ty::Sum(id) => *id,
        _ => return false,
    };
    if outer.contains(&id) || !plain(prog.type_def(id).name()) {
        return false;
    }
    outer.push(id);
    let ok = fields_of(prog, id)
        .iter()
        .all(|f| lean_type_in(prog, &f.ty, outer));
    outer.pop();
    ok
}

/// Whether a type's name is one written in the program: not a copy of a
/// generic type (`Pair[i64]`) or the sum type of a function type
/// (`fn(i64) -> i64`, veree-check src/closures/lower.rs).
fn plain(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
}

/// The local a place of field and element reads (`p`, `p.a`, `p.a[i]`)
/// starts at.
pub(crate) fn root(prog: &TProgram, place: TExprId) -> Option<LocalId> {
    match prog.expr(place).kind {
        TExprKind::Local(id) => Some(id),
        TExprKind::Field(base, _) | TExprKind::Index(base, _) => root(prog, base),
        _ => None,
    }
}

/// The struct and sum types `ty` is or holds, added to `out` once each.
pub(crate) fn types_in(prog: &TProgram, ty: &Ty, out: &mut Vec<TypeId>) {
    let id = match ty {
        Ty::Option(inner) | Ty::Array(inner) => return types_in(prog, inner, out),
        Ty::Struct(id) | Ty::Sum(id) => *id,
        _ => return,
    };
    if out.contains(&id) {
        return;
    }
    out.push(id);
    for f in fields_of(prog, id) {
        types_in(prog, &f.ty, out);
    }
}

/// Every field of struct or sum type `id`, the variants' in order.
fn fields_of(prog: &TProgram, id: TypeId) -> Vec<&FieldDef> {
    match prog.type_def(id) {
        TypeDef::Struct { fields, .. } => fields.iter().collect(),
        TypeDef::Sum { variants, .. } => variants.iter().flat_map(|v| &v.fields).collect(),
        TypeDef::Distinct { .. } => Vec::new(),
    }
}

/// The types `used` in the order Lean needs: by name, each after the
/// types its fields hold.
pub(crate) fn in_order(prog: &TProgram, used: &[TypeId]) -> Vec<TypeId> {
    let mut by_name = used.to_vec();
    by_name.sort_by(|a, b| prog.type_def(*a).name().cmp(prog.type_def(*b).name()));
    let mut out = Vec::new();
    for id in by_name {
        after_fields(prog, id, &mut out);
    }
    out
}

fn after_fields(prog: &TProgram, id: TypeId, out: &mut Vec<TypeId>) {
    if out.contains(&id) {
        return;
    }
    for f in fields_of(prog, id) {
        let mut inner = &f.ty;
        while let Ty::Option(t) | Ty::Array(t) = inner {
            inner = t;
        }
        if let Ty::Struct(t) | Ty::Sum(t) = inner {
            after_fields(prog, *t, out);
        }
    }
    out.push(id);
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
        | TExprKind::Field(..)
        | TExprKind::Struct(_)
        | TExprKind::Variant(..)
        | TExprKind::Is(..)
        | TExprKind::Match(..)
        | TExprKind::Block(_)
        | TExprKind::If(..)
        | TExprKind::Let(..)
        | TExprKind::Array(_)
        | TExprKind::Clone(_)
        | TExprKind::Str(_)
        | TExprKind::Interp(_)
        | TExprKind::Byte(..)
        | TExprKind::Join(..)
        | TExprKind::Quantified { .. } => return None,
        TExprKind::Index(..) | TExprKind::Len(_) | TExprKind::Slice(..) => return None,
        TExprKind::Assign(place, _, _) | TExprKind::Push(place, _) => {
            if root(prog, *place).is_some() {
                return None;
            }
            "a change to a value that is not a variable's"
        }
        TExprKind::Loop {
            kind, decreases, ..
        } => match kind {
            TLoop::While(_) if decreases.is_some() => return None,
            TLoop::Range { .. } | TLoop::Each { .. } => return None,
            TLoop::While(_) => "a loop without `decreases`",
            TLoop::Forever => "a `for:` loop",
        },
        TExprKind::Return(_) => "`return`",
        TExprKind::Break | TExprKind::Continue => "`break` or `continue`",
        TExprKind::Assert(c) if c.recursion.is_some() => return None,
        TExprKind::Assert(_) => "`assert`",
        TExprKind::Unsafe { .. } => "an `unsafe:` block",
        TExprKind::Todo => "`todo()`",
        TExprKind::Bits(..) => "a bit operation",
        TExprKind::Steps => "`steps`",
        _ => {
            "a value that is not an integer, a boolean, text, or an array, struct or sum type of them"
        }
    };
    if !matches!(x.ty, Ty::Unit | Ty::Never) && !lean_type(prog, &x.ty) {
        return Some(format!("it uses a value of type `{}`", prog.ty_name(&x.ty)));
    }
    Some(format!("it uses {what}"))
}

/// Call `f` on `e` and every node under it, contracts of loops included.
pub(crate) fn walk(prog: &TProgram, e: TExprId, f: &mut dyn FnMut(TExprId)) {
    f(e);
    for c in veree_ast::walk::children(prog, e) {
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
