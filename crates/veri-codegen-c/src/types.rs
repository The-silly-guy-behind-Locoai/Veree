//! C names and definitions for Veri types.
//!
//! - Primitives map to `int32_t`, `int64_t`, `double`, `bool`, `veri_str`
//!   and `veri_unit`.
//! - A distinct type is a `typedef` of its base.
//! - A struct is a C struct with fields `f_<name>`.
//! - A sum type is `{ uint32_t tag; union { struct {...} v0; ... } u; }`.
//! - `Option[T]` is `{ tag; T value; }`, `Result[T, E]` is
//!   `{ tag; T ok; E err; }`, and `[T]` is `{ T *ptr; int64_t len; }`.

use std::collections::BTreeSet;
use std::fmt::Write;
use veri_ast::tast::*;

/// The C type name of a Veri type.
pub fn c_type(prog: &TProgram, ty: &Ty) -> String {
    match ty {
        Ty::I32 => "int32_t".into(),
        Ty::I64 => "int64_t".into(),
        Ty::F64 => "double".into(),
        Ty::Bool => "bool".into(),
        Ty::Str => "veri_str".into(),
        Ty::Unit | Ty::Never | Ty::Error => "veri_unit".into(),
        Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => {
            format!("V_{}", prog.type_def(*id).name())
        }
        Ty::Array(_) | Ty::Option(_) | Ty::Result(..) => format!("vt_{}", mangle(prog, ty)),
    }
}

/// An unambiguous identifier fragment for a type.
fn mangle(prog: &TProgram, ty: &Ty) -> String {
    match ty {
        Ty::I32 => "i32".into(),
        Ty::I64 => "i64".into(),
        Ty::F64 => "f64".into(),
        Ty::Bool => "bool".into(),
        Ty::Str => "str".into(),
        Ty::Unit | Ty::Never | Ty::Error => "unit".into(),
        Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => prog.type_def(*id).name().to_string(),
        Ty::Array(t) => format!("arr_{}_", mangle(prog, t)),
        Ty::Option(t) => format!("opt_{}_", mangle(prog, t)),
        Ty::Result(t, e) => format!("res_{}_{}_", mangle(prog, t), mangle(prog, e)),
    }
}

/// Every type the program uses, including the parts of compound types.
pub fn used_types(prog: &TProgram) -> Vec<Ty> {
    let mut set: Vec<Ty> = Vec::new();
    fn add(set: &mut Vec<Ty>, prog: &TProgram, ty: &Ty) {
        if set.contains(ty) {
            return;
        }
        set.push(ty.clone());
        match ty {
            Ty::Array(t) | Ty::Option(t) => add(set, prog, t),
            Ty::Result(t, e) => {
                add(set, prog, t);
                add(set, prog, e);
            }
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => {
                for t in member_types(prog, *id) {
                    add(set, prog, &t);
                }
            }
            _ => {}
        }
    }
    for i in 0..prog.types.len() {
        let id = TypeId(i as u32);
        let ty = match prog.type_def(id) {
            TypeDef::Struct { .. } => Ty::Struct(id),
            TypeDef::Sum { .. } => Ty::Sum(id),
            TypeDef::Distinct { .. } => Ty::Distinct(id),
        };
        add(&mut set, prog, &ty);
    }
    for e in &prog.exprs {
        add(&mut set, prog, &e.ty);
    }
    for f in &prog.fns {
        for l in &f.locals {
            add(&mut set, prog, &l.ty);
        }
    }
    set
}

/// Types stored inside a user type.
fn member_types(prog: &TProgram, id: TypeId) -> Vec<Ty> {
    match prog.type_def(id) {
        TypeDef::Struct { fields, .. } => fields.iter().map(|f| f.ty.clone()).collect(),
        TypeDef::Sum { variants, .. } => variants
            .iter()
            .flat_map(|v| v.fields.iter().map(|f| f.ty.clone()))
            .collect(),
        TypeDef::Distinct { base, .. } => vec![base.clone()],
    }
}

/// Types whose complete definition must come before `ty`'s: those it
/// stores by value. Arrays store a pointer, so they need none.
fn value_deps(prog: &TProgram, ty: &Ty) -> Vec<Ty> {
    match ty {
        Ty::Option(t) => vec![(**t).clone()],
        Ty::Result(t, e) => vec![(**t).clone(), (**e).clone()],
        Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => member_types(prog, *id),
        _ => vec![],
    }
}

fn is_compound(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Struct(_) | Ty::Sum(_) | Ty::Array(_) | Ty::Option(_) | Ty::Result(..)
    )
}

/// C declarations for every type the program uses: forward `typedef`s,
/// then definitions with each type after the types it contains.
pub fn emit_types(prog: &TProgram, out: &mut String) {
    let types = used_types(prog);
    for ty in &types {
        if let Ty::Distinct(id) = ty
            && let TypeDef::Distinct { base, .. } = prog.type_def(*id)
        {
            let _ = writeln!(out, "typedef {} {};", c_type(prog, base), c_type(prog, ty));
        }
    }
    for ty in types.iter().filter(|t| is_compound(t)) {
        let name = c_type(prog, ty);
        let _ = writeln!(out, "typedef struct {name} {name};");
    }
    out.push('\n');
    let mut done = BTreeSet::new();
    for ty in &types {
        emit_definition(prog, ty, &mut done, out);
    }
}

fn emit_definition(prog: &TProgram, ty: &Ty, done: &mut BTreeSet<String>, out: &mut String) {
    let name = c_type(prog, ty);
    if !is_compound(ty) || done.contains(&name) {
        return;
    }
    done.insert(name.clone());
    for dep in value_deps(prog, ty) {
        emit_definition(prog, &dep, done, out);
    }
    let field = |t: &Ty, n: &str| format!("    {} {n};\n", c_type(prog, t));
    let body = match ty {
        Ty::Array(t) => format!("    {} *ptr;\n    int64_t len;\n", c_type(prog, t)),
        Ty::Option(t) => format!("    uint32_t tag;\n{}", field(t, "value")),
        Ty::Result(t, e) => format!("    uint32_t tag;\n{}{}", field(t, "ok"), field(e, "err")),
        Ty::Struct(id) => match prog.type_def(*id) {
            TypeDef::Struct { fields, .. } => fields
                .iter()
                .map(|f| field(&f.ty, &format!("f_{}", f.name)))
                .collect(),
            _ => unreachable!("struct id"),
        },
        Ty::Sum(id) => match prog.type_def(*id) {
            TypeDef::Sum { variants, .. } => {
                let mut s = String::from("    uint32_t tag;\n");
                let with_fields: Vec<(usize, &VariantDef)> = variants
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.fields.is_empty())
                    .collect();
                if !with_fields.is_empty() {
                    s.push_str("    union {\n");
                    for (i, v) in with_fields {
                        s.push_str("        struct {\n");
                        for f in &v.fields {
                            let _ =
                                writeln!(s, "            {} f_{};", c_type(prog, &f.ty), f.name);
                        }
                        let _ = writeln!(s, "        }} v{i}; /* {} */", v.name);
                    }
                    s.push_str("    } u;\n");
                }
                s
            }
            _ => unreachable!("sum id"),
        },
        _ => unreachable!("compound type"),
    };
    let _ = writeln!(out, "struct {name} {{\n{body}}};\n");
}
