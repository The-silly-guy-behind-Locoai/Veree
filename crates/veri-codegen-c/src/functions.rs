//! Each Veri function as two C functions: the body `vb_NAME`, and the
//! wrapper `v_NAME` that counts call depth and checks the contracts
//! around it.

use crate::{FnGen, c_string, local_name, threads, types};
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
    f: &TFn,
    name: &str,
    erased: &BTreeSet<Check>,
    threads: bool,
) -> String {
    let mut g = FnGen::new(prog, file, f, erased);
    if threads {
        g.threads = Some(threads::Threads::new(name));
    }
    if g.steps {
        g.line("int64_t veri_start = veri_steps; (void)veri_start;");
    }
    if f.ret == Ty::Unit {
        g.emit_into(f.body, None);
        g.line("return 0;");
    } else {
        let r = g.temp();
        g.line(&format!("{} {r};", g.cty(&f.ret)));
        g.emit_into(f.body, Some(&r));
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
    for (local, e) in &f.olds {
        let v = g.expr(*e);
        let ty = g.cty(&f.locals[local.0 as usize].ty);
        let name = local_name(f, *local);
        g.line(&format!("{ty} {name} = {v}; (void){name};"));
    }
    g.spec_end();
    let args: Vec<String> = f.params.iter().map(|p| local_name(f, *p)).collect();
    let result = local_name(f, f.result);
    g.line(&format!(
        "{} {result} = vb_{name}({});",
        g.cty(&f.ret),
        args.join(", ")
    ));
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
    g.line("veri_depth--;");
    g.line(&format!("return {result};"));
    format!("{} {{\n{}}}\n\n", signature(prog, f, name, true), g.out)
}
