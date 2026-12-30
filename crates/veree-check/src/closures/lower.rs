//! Function values become sum types, once the program is checked.
//!
//! Each function type `fn(A) -> R` becomes a sum type with a variant for
//! each lambda and each named function used as a value at that type; a
//! lambda's variant holds the values it copied. A call of a value becomes
//! a call of the type's dispatch function, which matches on the variant
//! and calls the function it stands for. So no backend, and not the
//! prover, sees a function value. A copied value that itself holds a
//! function value is kept in an array of one, since a sum type may hold
//! itself only through an array.

use veree_ast::tast::*;
use veree_ast::walk::children;
use veree_diagnostics::Span;

/// Lower every function value of `prog`.
pub(crate) fn lower(prog: &mut TProgram) {
    let mut types: Vec<Ty> = Vec::new();
    each_type(prog, &mut |t| collect(t, &mut types));
    if types.is_empty() {
        return;
    }
    let ids: Vec<TypeId> = types
        .iter()
        .map(|t| {
            let id = TypeId(prog.types.len() as u32);
            prog.types.push(TypeDef::Sum {
                name: prog.ty_name(t),
                variants: vec![],
            });
            if has_open(t) {
                prog.open_types.push(id);
            }
            id
        })
        .collect();
    note_values(prog);
    let map = |t: &Ty| map_ty(t, &types, &ids);
    // The variants: (type index, target, field types, whether each field
    // is wrapped in an array).
    let mut variants: Vec<Vec<(FnId, usize)>> = vec![vec![]; types.len()];
    let mut tags: Vec<(TExprId, usize, u32)> = Vec::new();
    for i in 0..prog.exprs.len() {
        let e = &prog.exprs[i];
        let target = match &e.kind {
            TExprKind::Closure(Closure::Lambda { func, .. }) if prog.dropped.contains(func) => {
                continue;
            }
            TExprKind::Closure(Closure::Lambda { func, captures }) => (*func, captures.len()),
            TExprKind::Closure(Closure::Named(func)) => (*func, 0),
            _ => continue,
        };
        let k = position(&types, &e.ty);
        let tag = match variants[k].iter().position(|v| v.0 == target.0) {
            Some(tag) => tag,
            None => {
                variants[k].push(target);
                variants[k].len() - 1
            }
        };
        tags.push((TExprId(i as u32), k, tag as u32));
    }
    let mut wrapped: Vec<Vec<Vec<bool>>> = vec![vec![]; types.len()];
    for (k, vs) in variants.iter().enumerate() {
        let mut defs = Vec::new();
        for (func, count) in vs {
            let f = prog.func(*func);
            let fields: Vec<Ty> = f.params[..*count]
                .iter()
                .map(|p| f.locals[p.0 as usize].ty.clone())
                .collect();
            let wraps: Vec<bool> = fields.iter().map(|t| holds_fn(prog, t, 0)).collect();
            defs.push(VariantDef {
                name: f.name.clone(),
                fields: fields
                    .iter()
                    .zip(&wraps)
                    .enumerate()
                    .map(|(i, (t, w))| FieldDef {
                        name: format!("v{i}"),
                        ty: if *w {
                            Ty::Array(Box::new(map(t)))
                        } else {
                            map(t)
                        },
                    })
                    .collect(),
            });
            wrapped[k].push(wraps);
        }
        if defs.is_empty() {
            // A function type no value is ever made of: its calls are
            // never reached.
            defs.push(VariantDef {
                name: "none".into(),
                fields: vec![],
            });
        }
        if let TypeDef::Sum { variants, .. } = &mut prog.types[ids[k].0 as usize] {
            *variants = defs;
        }
    }
    let dispatch: Vec<FnId> = (0..types.len())
        .map(|k| dispatcher(prog, &types[k], ids[k], &variants[k], &wrapped[k], &map))
        .collect();
    for (k, t) in types.iter().enumerate() {
        if has_open(t) {
            prog.dropped.push(dispatch[k]);
        } else {
            prog.dispatch.push(dispatch[k]);
        }
    }
    for (id, k, tag) in tags {
        let span = prog.expr(id).span;
        let fields = match prog.expr(id).kind.clone() {
            TExprKind::Closure(Closure::Lambda { captures, .. }) => captures
                .into_iter()
                .zip(&wrapped[k][tag as usize])
                .map(|(c, w)| match w {
                    true => {
                        let ty = Ty::Array(Box::new(prog.expr(c).ty.clone()));
                        prog.add_expr(TExprKind::Array(vec![c]), ty, span)
                    }
                    false => c,
                })
                .collect(),
            _ => vec![],
        };
        prog.exprs[id.0 as usize].kind = TExprKind::Variant(tag, fields);
    }
    for i in 0..prog.exprs.len() {
        if let TExprKind::Closure(Closure::Call(callee, args)) = &prog.exprs[i].kind {
            let k = position(&types, &prog.expr(*callee).ty);
            let all = std::iter::once(*callee)
                .chain(args.iter().copied())
                .collect();
            prog.exprs[i].kind = TExprKind::Call(dispatch[k], all);
        }
    }
    each_type_mut(prog, &mut |t| *t = map(t));
}

/// Note where the program first makes a value of each named function, for
/// the prover: from there on it can be called with any arguments. (Not in
/// examples and tests, which run and are not proved.)
fn note_values(prog: &mut TProgram) {
    for i in 0..prog.fns.len() {
        if prog.is_test(FnId(i as u32)) {
            continue;
        }
        let f = &prog.fns[i];
        let mut rest = vec![f.body];
        rest.extend(f.requires.iter().chain(&f.ensures).map(|c| c.cond));
        while let Some(id) = rest.pop() {
            rest.extend(children(prog, id));
            let e = prog.expr(id);
            if let TExprKind::Closure(Closure::Named(func)) = &e.kind {
                let (func, span) = (*func, e.span);
                let first = prog.valued.entry(func).or_insert(span);
                if span.start < first.start {
                    *first = span;
                }
            }
        }
    }
}

/// The function that calls a value of the sum type `id` for `fn_ty`.
fn dispatcher(
    prog: &mut TProgram,
    fn_ty: &Ty,
    id: TypeId,
    variants: &[(FnId, usize)],
    wrapped: &[Vec<bool>],
    map: &dyn Fn(&Ty) -> Ty,
) -> FnId {
    let Ty::Fn(params, ret) = fn_ty else {
        unreachable!("a function type");
    };
    let span = Span::default();
    let ret = map(ret);
    let mut locals = vec![Local {
        name: "f".into(),
        ty: Ty::Sum(id),
        mutable: false,
    }];
    for (i, p) in params.iter().enumerate() {
        locals.push(Local {
            name: format!("a{i}"),
            ty: map(p),
            mutable: false,
        });
    }
    let count = locals.len() as u32;
    let arg_ids: Vec<LocalId> = (1..count).map(LocalId).collect();
    let mut arms = Vec::new();
    for (tag, (func, _)) in variants.iter().enumerate() {
        let mut bindings = Vec::new();
        let mut args = Vec::new();
        // One entry per value the variant holds.
        for (i, &wrap) in wrapped[tag].iter().enumerate() {
            let f = prog.func(*func);
            let ty = map(&f.locals[f.params[i].0 as usize].ty);
            let local = LocalId(locals.len() as u32);
            locals.push(Local {
                name: format!("v{i}"),
                ty: if wrap {
                    Ty::Array(Box::new(ty.clone()))
                } else {
                    ty.clone()
                },
                mutable: false,
            });
            bindings.push((i as u32, local));
            let read = prog.add_expr(
                TExprKind::Local(local),
                locals[local.0 as usize].ty.clone(),
                span,
            );
            args.push(if wrap {
                let zero = prog.add_expr(TExprKind::Int(0), Ty::I64, span);
                prog.add_expr(TExprKind::Index(read, zero), ty, span)
            } else {
                read
            });
        }
        for a in &arg_ids {
            let read = prog.add_expr(TExprKind::Local(*a), locals[a.0 as usize].ty.clone(), span);
            // Handed on to the one function called (veree-codegen-c drops.rs).
            prog.moved.insert(read, None);
            args.push(read);
        }
        // A `requires` that fails is reported where the value was made.
        let at = prog.valued.get(func).copied().unwrap_or(span);
        let body = prog.add_expr(TExprKind::Call(*func, args), ret.clone(), at);
        arms.push(TArm {
            pattern: TPattern::Tag {
                tag: tag as u32,
                bindings,
            },
            body,
        });
    }
    if variants.is_empty() {
        let body = prog.add_expr(TExprKind::Todo, Ty::Never, span);
        arms.push(TArm {
            pattern: TPattern::Tag {
                tag: 0,
                bindings: vec![],
            },
            body,
        });
    }
    let scrutinee = prog.add_expr(TExprKind::Local(LocalId(0)), Ty::Sum(id), span);
    let matched = prog.add_expr(TExprKind::Match(scrutinee, arms), ret.clone(), span);
    let body = prog.add_expr(TExprKind::Block(vec![matched]), ret.clone(), span);
    let result = LocalId(locals.len() as u32);
    locals.push(Local {
        name: "result".into(),
        ty: ret.clone(),
        mutable: false,
    });
    let func = FnId(prog.fns.len() as u32);
    prog.fns.push(TFn {
        name: format!("call {}", prog.ty_name(fn_ty)),
        params: (0..count).map(LocalId).collect(),
        ret,
        locals,
        requires: vec![],
        ensures: vec![],
        olds: vec![],
        result,
        body,
        span,
        effects: vec![],
        modes: vec![ParamMode::Owned; count as usize],
        no_alloc: None,
        stack: None,
        decreases: None,
        level: Level::Checked,
    });
    func
}

/// Every function type inside `t`, inner ones first, each once.
fn collect(t: &Ty, out: &mut Vec<Ty>) {
    match t {
        Ty::Fn(params, ret) => {
            params.iter().for_each(|p| collect(p, out));
            collect(ret, out);
            if !out.contains(t) {
                out.push(t.clone());
            }
        }
        Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) | Ty::Secret(t) | Ty::Untrusted(t) => {
            collect(t, out)
        }
        Ty::Measure(t, _) => collect(t, out),
        Ty::Result(t, e) => {
            collect(t, out);
            collect(e, out);
        }
        _ => {}
    }
}

fn position(types: &[Ty], t: &Ty) -> usize {
    types
        .iter()
        .position(|x| x == t)
        .expect("every function type has a sum type")
}

fn map_ty(t: &Ty, types: &[Ty], ids: &[TypeId]) -> Ty {
    let go = |t: &Ty| Box::new(map_ty(t, types, ids));
    match t {
        Ty::Fn(..) => Ty::Sum(ids[position(types, t)]),
        Ty::Array(t) => Ty::Array(go(t)),
        Ty::Option(t) => Ty::Option(go(t)),
        Ty::Shared(t) => Ty::Shared(go(t)),
        Ty::Secret(t) => Ty::Secret(go(t)),
        Ty::Untrusted(t) => Ty::Untrusted(go(t)),
        Ty::Measure(t, u) => Ty::Measure(go(t), u.clone()),
        Ty::Result(t, e) => Ty::Result(go(t), go(e)),
        t => t.clone(),
    }
}

/// Whether `t` holds a function value somewhere, before lowering.
fn holds_fn(prog: &TProgram, t: &Ty, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    let go = |t: &Ty| holds_fn(prog, t, depth + 1);
    match t {
        Ty::Fn(..) => true,
        Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) | Ty::Secret(t) | Ty::Untrusted(t) => go(t),
        Ty::Result(t, e) => go(t) || go(e),
        Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => match prog.type_def(*id) {
            TypeDef::Struct { fields, .. } => fields.iter().any(|f| go(&f.ty)),
            TypeDef::Sum { variants, .. } => {
                variants.iter().any(|v| v.fields.iter().any(|f| go(&f.ty)))
            }
            TypeDef::Distinct { base, .. } => go(base),
        },
        _ => false,
    }
}

/// Whether `t` mentions a type parameter: a type only a generic template
/// has.
fn has_open(t: &Ty) -> bool {
    match t {
        Ty::Param(_) => true,
        Ty::Fn(params, ret) => params.iter().any(has_open) || has_open(ret),
        Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) | Ty::Secret(t) | Ty::Untrusted(t) => {
            has_open(t)
        }
        Ty::Measure(t, _) => has_open(t),
        Ty::Result(t, e) => has_open(t) || has_open(e),
        _ => false,
    }
}

/// Call `f` on every type the program holds.
fn each_type(prog: &TProgram, f: &mut dyn FnMut(&Ty)) {
    prog.exprs.iter().for_each(|e| f(&e.ty));
    for func in &prog.fns {
        f(&func.ret);
        func.locals.iter().for_each(|l| f(&l.ty));
    }
    for t in &prog.types {
        match t {
            TypeDef::Struct { fields, .. } => fields.iter().for_each(|x| f(&x.ty)),
            TypeDef::Sum { variants, .. } => variants
                .iter()
                .flat_map(|v| &v.fields)
                .for_each(|x| f(&x.ty)),
            TypeDef::Distinct { base, .. } => f(base),
        }
    }
}

fn each_type_mut(prog: &mut TProgram, f: &mut dyn FnMut(&mut Ty)) {
    prog.exprs.iter_mut().for_each(|e| f(&mut e.ty));
    for func in &mut prog.fns {
        f(&mut func.ret);
        func.locals.iter_mut().for_each(|l| f(&mut l.ty));
    }
    for t in &mut prog.types {
        match t {
            TypeDef::Struct { fields, .. } => fields.iter_mut().for_each(|x| f(&mut x.ty)),
            TypeDef::Sum { variants, .. } => variants
                .iter_mut()
                .flat_map(|v| &mut v.fields)
                .for_each(|x| f(&mut x.ty)),
            TypeDef::Distinct { base, .. } => f(base),
        }
    }
}
