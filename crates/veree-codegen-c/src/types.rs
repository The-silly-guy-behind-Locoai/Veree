//! C names and definitions for Veree types.
//!
//! - Primitives map to `int32_t`, `int64_t`, `double`, `bool`, `veree_str`
//!   and `veree_unit`.
//! - A distinct type is a `typedef` of its base.
//! - A struct is a C struct with fields `f_<name>`.
//! - A sum type is `{ uint32_t tag; union { struct {...} v0; ... } u; }`.
//! - `Option[T]` is `{ tag; T value; }`, `Result[T, E]` is
//!   `{ tag; T ok; E err; }`, and `[T]` is a pointer to a shared header
//!   `{ T *ptr; int64_t len; int64_t cap; }`, so every alias sees `push`.
//! - `Shared[T]` is a pointer to a cell `{ veree_cell head; T value; }`.

use std::collections::BTreeSet;
use std::fmt::Write;
use veree_ast::tast::*;

/// The C type name of a Veree type.
pub fn c_type(prog: &TProgram, ty: &Ty) -> String {
    match ty {
        Ty::I32 => "int32_t".into(),
        Ty::I64 => "int64_t".into(),
        Ty::F64 => "double".into(),
        Ty::Bool => "bool".into(),
        Ty::Str => "veree_str".into(),
        Ty::Measure(base, _) | Ty::Secret(base) | Ty::Untrusted(base) => c_type(prog, base),
        Ty::Unit | Ty::Never | Ty::Error | Ty::Param(_) | Ty::State(_) | Ty::Fn(..) => {
            "veree_unit".into()
        }
        Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => format!("V_{}", type_ident(prog, *id)),
        Ty::Array(_) | Ty::Option(_) | Ty::Result(..) | Ty::Shared(_) => {
            format!("vt_{}", mangle(prog, ty))
        }
    }
}

/// An unambiguous identifier fragment for a type.
pub fn mangle(prog: &TProgram, ty: &Ty) -> String {
    match ty {
        Ty::I32 => "i32".into(),
        Ty::I64 => "i64".into(),
        Ty::F64 => "f64".into(),
        Ty::Bool => "bool".into(),
        Ty::Str => "str".into(),
        Ty::Measure(base, _) | Ty::Secret(base) | Ty::Untrusted(base) => mangle(prog, base),
        Ty::Unit | Ty::Never | Ty::Error | Ty::Param(_) | Ty::State(_) | Ty::Fn(..) => {
            "unit".into()
        }
        Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => type_ident(prog, *id),
        Ty::Array(t) => format!("arr_{}_", mangle(prog, t)),
        Ty::Option(t) => format!("opt_{}_", mangle(prog, t)),
        Ty::Shared(t) => format!("shr_{}_", mangle(prog, t)),
        Ty::Result(t, e) => format!("res_{}_{}_", mangle(prog, t), mangle(prog, e)),
    }
}

/// The identifier of a user type: its name, or for a copy of a generic type
/// (`Pair[i64, Str]`) its number and a cleaned name. User names never
/// start with a digit, so the two cannot clash.
fn type_ident(prog: &TProgram, id: TypeId) -> String {
    let name = prog.type_def(id).name();
    if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        name.to_string()
    } else {
        format!("{}_{}", id.0, c_ident(name))
    }
}

/// `name` with every character that C does not allow in an identifier
/// replaced by `_`, and spaces dropped.
pub(crate) fn c_ident(name: &str) -> String {
    name.chars()
        .filter(|c| *c != ' ')
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// True if `ty` mentions a type parameter: it belongs to the check of a
/// generic body, which is never run, so it gets no C definition.
fn is_open(prog: &TProgram, ty: &Ty) -> bool {
    match ty {
        Ty::Param(_) => true,
        Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) => is_open(prog, t),
        Ty::Result(t, e) => is_open(prog, t) || is_open(prog, e),
        Ty::Struct(id) | Ty::Sum(id) => prog.open_types.contains(id),
        _ => false,
    }
}

/// Every type the program uses, including the parts of compound types.
pub fn used_types(prog: &TProgram) -> Vec<Ty> {
    let mut set: Vec<Ty> = Vec::new();
    fn add(set: &mut Vec<Ty>, prog: &TProgram, ty: &Ty) {
        if set.contains(ty) || is_open(prog, ty) {
            return;
        }
        set.push(ty.clone());
        match ty {
            Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) => add(set, prog, t),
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
        Ty::Option(t) | Ty::Shared(t) => vec![(**t).clone()],
        Ty::Result(t, e) => vec![(**t).clone(), (**e).clone()],
        Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => member_types(prog, *id),
        _ => vec![],
    }
}

fn is_compound(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Struct(_) | Ty::Sum(_) | Ty::Array(_) | Ty::Option(_) | Ty::Result(..) | Ty::Shared(_)
    )
}

/// C declarations for every type the program uses: forward `typedef`s,
/// then definitions with each type after the types it contains.
pub fn emit_types(prog: &TProgram, out: &mut String) {
    let types = used_types(prog);
    for ty in types.iter().filter(|t| is_compound(t)) {
        let name = c_type(prog, ty);
        if matches!(ty, Ty::Array(_) | Ty::Shared(_)) {
            let _ = writeln!(out, "typedef struct {} *{name};", struct_name(prog, ty));
        } else {
            let _ = writeln!(out, "typedef struct {name} {name};");
        }
    }
    // After the forward declarations: a refinement type's base may be an
    // array or another compound type.
    for ty in &types {
        if let Ty::Distinct(id) = ty
            && let TypeDef::Distinct { base, .. } = prog.type_def(*id)
        {
            let _ = writeln!(out, "typedef {} {};", c_type(prog, base), c_type(prog, ty));
        }
    }
    out.push('\n');
    let mut done = BTreeSet::new();
    for ty in &types {
        emit_definition(prog, ty, &mut done, out);
    }
}

fn emit_definition(prog: &TProgram, ty: &Ty, done: &mut BTreeSet<String>, out: &mut String) {
    let name = struct_name(prog, ty);
    if !is_compound(ty) || done.contains(&name) {
        return;
    }
    done.insert(name.clone());
    for dep in value_deps(prog, ty) {
        emit_definition(prog, &dep, done, out);
    }
    let field = |t: &Ty, n: &str| format!("    {} {n};\n", c_type(prog, t));
    let body = match ty {
        Ty::Array(t) => format!(
            "    {} *ptr;\n    int64_t len;\n    int64_t cap;\n",
            c_type(prog, t)
        ),
        Ty::Option(t) => format!("    uint32_t tag;\n{}", field(t, "value")),
        Ty::Shared(t) => format!("    veree_cell head;\n{}", field(t, "value")),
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

/// The C struct tag of a compound type: for an array, its header.
pub fn struct_name(prog: &TProgram, ty: &Ty) -> String {
    match ty {
        Ty::Array(_) | Ty::Shared(_) => format!("vs_{}", mangle(prog, ty)),
        _ => c_type(prog, ty),
    }
}

/// The name of the equality function for a type.
pub fn eq_fn(prog: &TProgram, ty: &Ty) -> String {
    format!("veq_{}", mangle(prog, ty))
}

/// Equality functions `veq_T(a, b)` for every type the program uses:
/// prototypes, then definitions (a type may contain itself via an array).
pub fn emit_equality(prog: &TProgram, out: &mut String) {
    let mut seen = BTreeSet::new();
    let types: Vec<Ty> = used_types(prog)
        .into_iter()
        .filter(|t| seen.insert(eq_fn(prog, t)))
        .collect();
    for ty in &types {
        let (f, t) = (eq_fn(prog, ty), c_type(prog, ty));
        let _ = writeln!(out, "VEREE_RT bool {f}({t} a, {t} b);");
    }
    out.push('\n');
    for ty in &types {
        let (f, t) = (eq_fn(prog, ty), c_type(prog, ty));
        let body = eq_body(prog, ty);
        let _ = writeln!(out, "VEREE_RT bool {f}({t} a, {t} b) {{\n{body}}}\n");
    }
}

fn eq_body(prog: &TProgram, ty: &Ty) -> String {
    let eq = |t: &Ty, a: &str, b: &str| format!("{}({a}, {b})", eq_fn(prog, t));
    match ty {
        Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Measure(..) | Ty::Shared(_) => {
            "    return a == b;\n".into()
        }
        Ty::Str => "    return veree_str_eq(a, b);\n".into(),
        Ty::Secret(t) | Ty::Untrusted(t) => format!("    return {};\n", eq(t, "a", "b")),
        Ty::Unit | Ty::Never | Ty::Error | Ty::Param(_) | Ty::State(_) | Ty::Fn(..) => {
            "    (void)a;\n    (void)b;\n    return true;\n".into()
        }
        Ty::Distinct(id) => match prog.type_def(*id) {
            TypeDef::Distinct { base, .. } => format!("    return {};\n", eq(base, "a", "b")),
            _ => unreachable!("distinct id"),
        },
        Ty::Array(t) => format!(
            "    if (a->len != b->len) return false;\n    for (int64_t i = 0; i < a->len; i++) {{\n        if (!{}) return false;\n    }}\n    return true;\n",
            eq(t, "a->ptr[i]", "b->ptr[i]")
        ),
        Ty::Option(t) => format!(
            "    return a.tag == b.tag && (a.tag == 0 || {});\n",
            eq(t, "a.value", "b.value")
        ),
        Ty::Result(t, e) => format!(
            "    if (a.tag != b.tag) return false;\n    return a.tag == 0 ? {} : {};\n",
            eq(t, "a.ok", "b.ok"),
            eq(e, "a.err", "b.err")
        ),
        Ty::Struct(id) => match prog.type_def(*id) {
            TypeDef::Struct { fields, .. } => {
                let mut s = String::from("    (void)a;\n    (void)b;\n");
                for f in fields {
                    let n = format!("f_{}", f.name);
                    let _ = writeln!(
                        s,
                        "    if (!{}) return false;",
                        eq(&f.ty, &format!("a.{n}"), &format!("b.{n}"))
                    );
                }
                s.push_str("    return true;\n");
                s
            }
            _ => unreachable!("struct id"),
        },
        Ty::Sum(id) => match prog.type_def(*id) {
            TypeDef::Sum { variants, .. } => {
                let mut s = String::from("    if (a.tag != b.tag) return false;\n");
                for (i, v) in variants.iter().enumerate() {
                    for f in &v.fields {
                        let n = format!("u.v{i}.f_{}", f.name);
                        let test = eq(&f.ty, &format!("a.{n}"), &format!("b.{n}"));
                        let _ = writeln!(s, "    if (a.tag == {i} && !{test}) return false;");
                    }
                }
                s.push_str("    return true;\n");
                s
            }
            _ => unreachable!("sum id"),
        },
    }
}
