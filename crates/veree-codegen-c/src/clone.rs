//! Deep copies, `vclone_T(a)` for every type the program uses, behind
//! `x.clone()` and slices of arrays that hold arrays. A copy gets new
//! arrays all the way down, so it shares nothing with the original.
//! The float comparison `a.near(b, tol)` is here too, to keep exprs.rs small.

use crate::FnGen;
use crate::counts::counted;
use crate::types::{c_type, mangle, struct_name, used_types};
use std::collections::BTreeSet;
use std::fmt::Write;
use veree_ast::tast::*;

pub fn clone_fn(prog: &TProgram, ty: &Ty) -> String {
    format!("vclone_{}", mangle(prog, ty))
}

/// Prototypes, then definitions (a type may contain itself via an array).
pub fn emit_clones(prog: &TProgram, out: &mut String) {
    let mut seen = BTreeSet::new();
    let types: Vec<Ty> = used_types(prog)
        .into_iter()
        .filter(|t| !matches!(t, Ty::Param(_) | Ty::Never | Ty::Error))
        .filter(|t| seen.insert(clone_fn(prog, t)))
        .collect();
    for ty in &types {
        let (f, t) = (clone_fn(prog, ty), c_type(prog, ty));
        let _ = writeln!(out, "VEREE_RT {t} {f}({t} a);");
    }
    out.push('\n');
    for ty in &types {
        let (f, t) = (clone_fn(prog, ty), c_type(prog, ty));
        let body = clone_body(prog, ty);
        let _ = writeln!(out, "VEREE_RT {t} {f}({t} a) {{\n{body}}}\n");
    }
}

fn clone_body(prog: &TProgram, ty: &Ty) -> String {
    if counted(prog, ty) {
        // The strings are shared: the copy counts in them too.
        let keep = mangle(prog, ty);
        return format!("    vkeep_{keep}(a, VEREE_KEEP);\n    return a;\n");
    }
    if prog.is_copy(ty) {
        return "    return a;\n".into();
    }
    let copy = |t: &Ty, v: &str| format!("{}({v})", clone_fn(prog, t));
    let copied = |t: &Ty| !prog.is_copy(t) || counted(prog, t);
    let mut s = String::new();
    match ty {
        Ty::Array(elem) => {
            let header = struct_name(prog, ty);
            let ecty = c_type(prog, elem);
            let _ = write!(
                s,
                "    {t} r = veree_alloc(veree_block(sizeof(struct {header}), a->len * (int64_t)sizeof({ecty})));\n    r->len = a->len;\n    r->cap = a->len;\n    r->ptr = veree_elements(r + 1, a->len * (int64_t)sizeof({ecty}));\n    for (int64_t i = 0; i < a->len; i++) r->ptr[i] = {};\n    return r;\n",
                copy(elem, "a->ptr[i]"),
                t = c_type(prog, ty)
            );
            return s;
        }
        Ty::Option(t) => {
            let _ = writeln!(s, "    if (a.tag == 1) a.value = {};", copy(t, "a.value"));
        }
        Ty::Result(t, e) => {
            let _ = writeln!(s, "    if (a.tag == 0) a.ok = {};", copy(t, "a.ok"));
            let _ = writeln!(s, "    if (a.tag == 1) a.err = {};", copy(e, "a.err"));
        }
        Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => match prog.type_def(*id) {
            TypeDef::Struct { fields, .. } => {
                for f in fields.iter().filter(|f| copied(&f.ty)) {
                    let n = format!("a.f_{}", f.name);
                    let _ = writeln!(s, "    {n} = {};", copy(&f.ty, &n));
                }
            }
            TypeDef::Sum { variants, .. } => {
                for (i, v) in variants.iter().enumerate() {
                    for f in v.fields.iter().filter(|f| copied(&f.ty)) {
                        let n = format!("a.u.v{i}.f_{}", f.name);
                        let _ = writeln!(s, "    if (a.tag == {i}) {n} = {};", copy(&f.ty, &n));
                    }
                }
            }
            TypeDef::Distinct { base, .. } => {
                return format!("    return {};\n", copy(base, "a"));
            }
        },
        _ => {}
    }
    s.push_str("    return a;\n");
    s
}

impl FnGen<'_> {
    /// `x.clone()`.
    pub fn clone_value(&mut self, v: TExprId, ty: &Ty) -> String {
        let s = self.expr(v);
        if self.counts(ty) {
            return s;
        }
        let t = self.bind(ty, &format!("{}({s})", clone_fn(self.prog, ty)));
        self.after_copy(v);
        t
    }

    /// `a.ct_eq(b)`: every byte is compared, with no early exit. Lengths
    /// are public.
    pub fn ct_eq(&mut self, a: TExprId, b: TExprId) -> String {
        let ty = self.prog.expr(a).ty.clone();
        let x = self.expr(a);
        let x = self.bind(&ty, &x);
        let y = self.expr(b);
        let y = self.bind(&ty, &y);
        match &ty {
            Ty::Str => format!("veree_ct_eq({x}.ptr, {x}.len, {y}.ptr, {y}.len)"),
            Ty::Array(e) => {
                let e = c_type(self.prog, e);
                format!(
                    "veree_ct_eq({x}->ptr, {x}->len * (int64_t)sizeof({e}), {y}->ptr, {y}->len * (int64_t)sizeof({e}))"
                )
            }
            _ => format!("veree_ct_eq(&{x}, (int64_t)sizeof({x}), &{y}, (int64_t)sizeof({y}))"),
        }
    }

    /// `a.near(b, tol)`: `|a - b| <= tol`, false for NaN.
    pub fn near(&mut self, a: TExprId, b: TExprId, tol: TExprId) -> String {
        let a = self.expr(a);
        let a = self.bind(&Ty::F64, &a);
        let b = self.expr(b);
        let b = self.bind(&Ty::F64, &b);
        let tol = self.expr(tol);
        format!("(fabs({a} - {b}) <= {tol})")
    }
}
