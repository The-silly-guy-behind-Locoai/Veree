//! Each Veri function as two C functions: the body `vb_NAME`, and the
//! wrapper `v_NAME` that counts call depth and checks the contracts
//! around it.

use crate::{FnGen, c_string, drops, local_name, threads, types};
use std::collections::BTreeSet;
use veri_ast::tast::*;
use veri_diagnostics::Sources;

pub(crate) fn signature(prog: &TProgram, f: &TFn, name: &str, wrapper: bool) -> String {
    let mut params: Vec<String> = Vec::new();
    if wrapper {
        params.push("const char *site".into());
    }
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
    if params.is_empty() {
        params.push("void".into());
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
        g.scopes = Some(vec![drops::Scope::default()]);
        for (p, mode) in f.params.iter().zip(&f.modes) {
            if *mode == ParamMode::Owned {
                g.own(*p);
            }
        }
    }
    if g.steps {
        g.line("int64_t veri_start = veri_steps; (void)veri_start;");
    }
    if f.ret == Ty::Unit {
        g.emit_into(f.body, None);
        g.close_scope(&[]);
        g.line("return 0;");
    } else {
        let r = g.temp();
        g.line(&format!("{} {r};", g.cty(&f.ret)));
        g.emit_into(f.body, Some(&r));
        let mut kept = Vec::new();
        g.tail_locals(f.body, &mut kept);
        g.close_scope(&kept);
        g.line(&format!("return {r};"));
    }
    let lifted = g.threads.map(|t| t.lifted).unwrap_or_default();
    format!(
        "{lifted}{} {{\n{}}}\n\n",
        signature(prog, f, name, false),
        g.out
    )
}

pub(crate) fn wrapper_fn(
    prog: &TProgram,
    file: &Sources,
    f: &TFn,
    name: &str,
    erased: &BTreeSet<Check>,
) -> String {
    let mut g = FnGen::new(prog, file, f, erased);
    g.line("veri_enter(site);");
    g.count_step();
    if g.steps {
        g.line("int64_t veri_start = veri_steps; (void)veri_start;");
    }
    g.spec_begin();
    for c in f
        .requires
        .iter()
        .filter(|c| !erased.contains(&Check::Contract(c.cond)))
    {
        let cond = g.expr(c.cond);
        let msg = c_string(&format!("requires of `{}` failed: {}", f.name, c.text));
        g.line(&format!("veri_check({cond}, site, {msg});"));
    }
    // In a program that frees arrays, the body may free or change what
    // it is given, so `old(x)` and the parameters `ensures` reads are
    // copies made before it runs, freed after the checks.
    let frees = !prog.owned.is_empty();
    let mut copies: Vec<(Ty, String)> = Vec::new();
    for (local, e) in &f.olds {
        let lty = f.locals[local.0 as usize].ty.clone();
        let mut v = g.expr(*e);
        if frees && drops::needs_drop(prog, &lty) {
            if !drops::fresh(prog, *e) {
                v = format!("{}({v})", crate::clone::clone_fn(prog, &lty));
            }
            copies.push((lty.clone(), local_name(f, *local)));
        }
        let ty = g.cty(&lty);
        let name = local_name(f, *local);
        g.line(&format!("{ty} {name} = {v}; (void){name};"));
    }
    g.spec_end();
    let read = ensured_params(prog, f, erased);
    let mut saved = Vec::new();
    for p in &read {
        let ty = f.locals[p.0 as usize].ty.clone();
        let (t, n) = (g.temp(), local_name(f, *p));
        let clone = crate::clone::clone_fn(prog, &ty);
        g.line(&format!("{} {t} = {clone}({n});", g.cty(&ty)));
        saved.push((t, n.clone()));
        copies.push((ty, n));
    }
    let args: Vec<String> = f.params.iter().map(|p| local_name(f, *p)).collect();
    let result = local_name(f, f.result);
    g.line(&format!(
        "{} {result} = vb_{name}({});",
        g.cty(&f.ret),
        args.join(", ")
    ));
    for (t, n) in saved {
        g.line(&format!("{n} = {t};"));
    }
    g.spec_begin();
    for c in f
        .ensures
        .iter()
        .filter(|c| !erased.contains(&Check::Contract(c.cond)))
    {
        let cond = g.expr(c.cond);
        let msg = c_string(&format!("ensures of `{}` failed: {}", f.name, c.text));
        let loc = g.loc(c.span);
        g.line(&format!("veri_check({cond}, {loc}, {msg});"));
    }
    g.spec_end();
    for (ty, n) in copies {
        g.drop_value(&ty, &n);
    }
    g.line("veri_depth--;");
    g.line(&format!("return {result};"));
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
    veri_ast::walk::children(prog, e)
        .into_iter()
        .any(|c| reads(prog, c, l))
}
