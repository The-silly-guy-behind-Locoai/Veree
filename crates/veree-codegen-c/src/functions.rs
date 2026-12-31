//! Each Veree function as two C functions: the body `vb_NAME`, and the
//! wrapper `v_NAME` that checks the call depth and the contracts around
//! it. Both get the depth, `veree_depth`, and hand it to what they call.

use crate::counts::{How, MARK};
use crate::{FnGen, c_string, drops, local_name, threads, types};
use std::collections::BTreeSet;
use veree_ast::tast::*;
use veree_diagnostics::Sources;

pub(crate) fn signature(prog: &TProgram, f: &TFn, name: &str, wrapper: bool) -> String {
    let mut params: Vec<String> = Vec::new();
    if wrapper {
        params.push("const char *site".into());
    }
    params.push("int64_t veree_depth".into());
    for (p, mode) in f.params.iter().zip(&f.modes) {
        let l = &f.locals[p.0 as usize];
        // A `&mut` parameter points at the caller's value.
        let star = if *mode == ParamMode::Mut { "*" } else { "" };
        params.push(format!(
            "{}{star} {}",
            types::c_type(prog, &l.ty),
            local_name(f, *p)
        ));
    }
    let prefix = if wrapper { "v" } else { "vb" };
    format!(
        "static {} {prefix}_{name}({})",
        types::c_type(prog, &f.ret),
        params.join(", ")
    )
}

pub(crate) fn body_fn(
    prog: &TProgram,
    file: &Sources,
    (f, id): (&TFn, FnId),
    name: &str,
    erased: &BTreeSet<Check>,
    threads: bool,
) -> String {
    let mut g = FnGen::new(prog, file, f, erased);
    if threads {
        g.threads = Some(threads::Threads::new(name));
    }
    g.predicate = drops::is_predicate(prog, id);
    // The body owns the parameters it takes by value (drops.rs).
    if prog.owned.contains(&id.0) && !prog.dispatch.contains(&id) && !g.predicate {
        g.frees = true;
        for (p, mode) in f.params.iter().zip(&f.modes) {
            // The caller keeps the strings of a counted one.
            if *mode == ParamMode::Owned && g.dropped(&f.locals[p.0 as usize].ty) {
                g.own(*p);
            }
        }
    }
    if g.steps {
        g.line("int64_t veree_start = veree_steps; (void)veree_start;");
    }
    if g.frees {
        for (p, mode) in f.params.iter().zip(&f.modes) {
            let ty = &f.locals[p.0 as usize].ty;
            if *mode == ParamMode::Shared
                && matches!(ty, Ty::Array(_))
                && read_in_loop(prog, f.body, *p)
            {
                view(&mut g, ty, &local_name(f, *p));
            }
        }
    }
    if f.ret == Ty::Unit {
        g.emit_into(f.body, None);
        g.close_scope(&[]);
        if g.pooled > 0 {
            g.drain_to(MARK);
        }
        g.line("return 0;");
    } else {
        let r = g.temp();
        g.line(&format!("{} {r};", g.cty(&f.ret)));
        g.emit_into(f.body, Some(&r));
        g.give_result(f.body, &r);
        g.line(&format!("return {r};"));
    }
    g.place_mark(MARK, 0);
    let lifted = g.threads.map(|t| t.lifted).unwrap_or_default();
    format!(
        "{lifted}{} {{\n{}}}\n\n",
        signature(prog, f, name, false),
        g.out
    )
}

/// A borrowed array stays as it is while the function runs, which C cannot
/// know. With its header copied to the stack, a loop reads the address and
/// the length of the elements once, not at every pass.
fn view(g: &mut FnGen, ty: &Ty, name: &str) {
    let header = types::struct_name(g.prog, ty);
    g.line(&format!("struct {header} {name}_view = *{name};"));
    g.line(&format!("{name} = &{name}_view;"));
}

/// Whether a loop in `e` reads the local `l`.
fn read_in_loop(prog: &TProgram, e: TExprId, l: LocalId) -> bool {
    if matches!(prog.expr(e).kind, TExprKind::Loop { .. }) {
        return reads(prog, e, l);
    }
    veree_ast::walk::children(prog, e)
        .into_iter()
        .any(|c| read_in_loop(prog, c, l))
}

pub(crate) fn wrapper_fn(
    prog: &TProgram,
    file: &Sources,
    f: &TFn,
    name: &str,
    erased: &BTreeSet<Check>,
) -> String {
    let mut g = FnGen::new(prog, file, f, erased);
    // The contracts' own new values are freed as soon as they are read.
    let frees = !prog.owned.is_empty();
    g.frees = frees;
    g.line("veree_depth = veree_enter(site, veree_depth);");
    g.count_step();
    if g.steps {
        g.line("int64_t veree_start = veree_steps; (void)veree_start;");
    }
    g.spec_begin();
    for c in f
        .requires
        .iter()
        .filter(|c| !erased.contains(&Check::Contract(c.cond)))
    {
        let cond = g.expr(c.cond);
        let msg = c_string(&format!("requires of `{}` failed: {}", f.name, c.text));
        g.line(&format!("veree_check({cond}, site, {msg});"));
    }
    // In a program that frees arrays, the body may free or change what
    // it is given, so `old(x)` and the parameters `ensures` reads are
    // copies made before it runs, freed after the checks.
    let mut copies: Vec<(Ty, String)> = Vec::new();
    for (local, e) in &f.olds {
        let lty = f.locals[local.0 as usize].ty.clone();
        // A copy of a new value would leave the value itself to nobody.
        let e = match &prog.expr(*e).kind {
            TExprKind::Clone(v) if drops::fresh(prog, *v) => v,
            _ => e,
        };
        let mut v = g.expr(*e);
        let counts = g.counts(&lty);
        if frees && drops::needs_drop(prog, &lty) {
            if !drops::fresh(prog, *e) {
                let copy = format!("{}({v})", crate::clone::clone_fn(prog, &lty));
                v = g.bind(&lty, &copy);
                g.after_copy(*e);
            }
            copies.push((lty.clone(), local_name(f, *local)));
        }
        let ty = g.cty(&lty);
        let name = local_name(f, *local);
        g.line(&format!("{ty} {name} = {v}; (void){name};"));
        if counts {
            g.count(&lty, &name, How::Keep);
            copies.push((lty.clone(), name));
        }
    }
    g.spec_end();
    // An `ensures` reading a parameter the body owns sees it after the
    // body, so what the body frees waits until the check (runtime.c).
    let defer = !ensured_params(prog, f, erased).is_empty();
    if g.pooled > 0 {
        g.drain_to(MARK);
    }
    if defer {
        g.line("veree_defer++;");
    }
    let mut args = vec!["veree_depth".to_string()];
    args.extend(f.params.iter().map(|p| local_name(f, *p)));
    let result = local_name(f, f.result);
    g.line(&format!(
        "{} {result} = vb_{name}({});",
        g.cty(&f.ret),
        args.join(", ")
    ));
    let (after, pooled) = (g.out.len(), g.pooled);
    g.spec_begin();
    for c in f
        .ensures
        .iter()
        .filter(|c| !erased.contains(&Check::Contract(c.cond)))
    {
        let cond = g.expr(c.cond);
        let what = if c.trusted {
            "trusted ensures"
        } else {
            "ensures"
        };
        let msg = c_string(&format!("{what} of `{}` failed: {}", f.name, c.text));
        let loc = g.loc(c.span);
        g.line(&format!("veree_check({cond}, {loc}, {msg});"));
    }
    g.spec_end();
    if g.pooled > pooled {
        // The result stays in the pool, for the caller.
        g.drain_to("veree_after");
        g.place_mark("veree_after", after);
    }
    if defer {
        g.line("veree_defer_end();");
    }
    for (ty, n) in copies {
        g.drop_value(&ty, &n);
    }
    g.line(&format!("return {result};"));
    g.place_mark(MARK, 0);
    format!("{} {{\n{}}}\n\n", signature(prog, f, name, true), g.out)
}

/// The parameters `f` owns, of types that hold arrays, that a checked
/// `ensures` reads, in a program that frees arrays.
fn ensured_params(prog: &TProgram, f: &TFn, erased: &BTreeSet<Check>) -> Vec<LocalId> {
    let mut out = Vec::new();
    if prog.owned.is_empty() {
        return out;
    }
    for (p, mode) in f.params.iter().zip(&f.modes) {
        let ty = &f.locals[p.0 as usize].ty;
        if *mode != ParamMode::Owned || !drops::needs_drop(prog, ty) {
            continue;
        }
        let read = f
            .ensures
            .iter()
            .filter(|c| !erased.contains(&Check::Contract(c.cond)))
            .any(|c| reads(prog, c.cond, *p));
        if read {
            out.push(*p);
        }
    }
    out
}

fn reads(prog: &TProgram, e: TExprId, l: LocalId) -> bool {
    if matches!(prog.expr(e).kind, TExprKind::Local(x) if x == l) {
        return true;
    }
    veree_ast::walk::children(prog, e)
        .into_iter()
        .any(|c| reads(prog, c, l))
}
