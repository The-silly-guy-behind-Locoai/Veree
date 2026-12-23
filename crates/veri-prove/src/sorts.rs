//! Veri types as SMT sorts.
//!
//! - `i32` and `i64` are mathematical integers (`Int`); every operation
//!   that could leave the type's range is a proof goal.
//! - `f64` is IEEE double precision (`Float64`), exactly as the hardware.
//! - `Str` is an opaque sort with a length function: string contents are
//!   not modeled.
//! - An array is a reference (`Int`) into the heap (see `heap.rs`), so
//!   aliases and `push` behave as at runtime.
//! - Structs, sum types, `Option` and `Result` are SMT datatypes.
//! - `()` is `Int` (always 0). A distinct type is its base type.
//! - A shared cell is an opaque `Int`: what it holds is not modeled.

use veri_ast::tast::*;

/// The SMT sort of a Veri type.
pub fn sort(prog: &TProgram, ty: &Ty) -> String {
    match ty {
        Ty::I32 | Ty::I64 => "Int".into(),
        Ty::Bool => "Bool".into(),
        Ty::F64 => "Float64".into(),
        Ty::Str => "Str".into(),
        Ty::Measure(base, _) | Ty::Secret(base) | Ty::Untrusted(base) => sort(prog, base),
        Ty::Unit
        | Ty::Never
        | Ty::Error
        | Ty::Param(_)
        | Ty::State(_)
        | Ty::Array(_)
        | Ty::Fn(..)
        | Ty::Shared(_) => "Int".into(),
        Ty::Distinct(id) => match prog.type_def(*id) {
            TypeDef::Distinct { base, .. } => sort(prog, base),
            _ => unreachable!("distinct id"),
        },
        Ty::Struct(id) | Ty::Sum(id) => format!("T{}", id.0),
        Ty::Option(t) => format!("Opt_{}", mangle(prog, t)),
        Ty::Result(t, e) => format!("Res_{}_{}", mangle(prog, t), mangle(prog, e)),
    }
}

/// An identifier fragment for a sort.
fn mangle(prog: &TProgram, ty: &Ty) -> String {
    match sort(prog, ty).as_str() {
        "Float64" => "F64".into(),
        s => s.to_string(),
    }
}

/// The name of an array type's element heap, by element type.
pub fn heap_name(prog: &TProgram, elem: &Ty) -> String {
    format!("heap_{}", mangle(prog, elem))
}

/// The constructor and field accessors of a value of type `ty` with tag
/// `tag` (0 for a struct).
pub fn ctor(prog: &TProgram, ty: &Ty, tag: u32) -> (String, Vec<String>) {
    let s = sort(prog, ty);
    match ty {
        Ty::Struct(id) => {
            let n = match prog.type_def(*id) {
                TypeDef::Struct { fields, .. } => fields.len(),
                _ => 0,
            };
            (
                format!("{s}_mk"),
                (0..n).map(|i| format!("{s}_f{i}")).collect(),
            )
        }
        Ty::Sum(id) => {
            let n = match prog.type_def(*id) {
                TypeDef::Sum { variants, .. } => variants[tag as usize].fields.len(),
                _ => 0,
            };
            (
                format!("{s}_v{tag}"),
                (0..n).map(|i| format!("{s}_v{tag}_f{i}")).collect(),
            )
        }
        Ty::Option(_) if tag == 0 => (format!("{s}_none"), vec![]),
        Ty::Option(_) => (format!("{s}_some"), vec![format!("{s}_value")]),
        Ty::Result(..) if tag == 0 => (format!("{s}_ok"), vec![format!("{s}_okv")]),
        Ty::Result(..) => (format!("{s}_err"), vec![format!("{s}_errv")]),
        _ => unreachable!("constructor of a non-datatype"),
    }
}

/// The field types of variant `tag` of `ty`.
pub fn field_types(prog: &TProgram, ty: &Ty, tag: u32) -> Vec<Ty> {
    match ty {
        Ty::Struct(id) => match prog.type_def(*id) {
            TypeDef::Struct { fields, .. } => fields.iter().map(|f| f.ty.clone()).collect(),
            _ => vec![],
        },
        Ty::Sum(id) => match prog.type_def(*id) {
            TypeDef::Sum { variants, .. } => variants[tag as usize]
                .fields
                .iter()
                .map(|f| f.ty.clone())
                .collect(),
            _ => vec![],
        },
        Ty::Option(t) if tag == 1 => vec![(**t).clone()],
        Ty::Result(t, _) if tag == 0 => vec![(**t).clone()],
        Ty::Result(_, e) if tag == 1 => vec![(**e).clone()],
        _ => vec![],
    }
}

/// How many variants a datatype has.
pub fn tags(prog: &TProgram, ty: &Ty) -> u32 {
    match ty {
        Ty::Sum(id) => match prog.type_def(*id) {
            TypeDef::Sum { variants, .. } => variants.len() as u32,
            _ => 1,
        },
        Ty::Option(_) | Ty::Result(..) => 2,
        _ => 1,
    }
}

fn is_datatype(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Struct(_) | Ty::Sum(_) | Ty::Option(_) | Ty::Result(..)
    )
}

/// True if a value of `ty` holds an array or a float, directly or inside:
/// then `==` on it is not plain SMT equality.
pub fn needs_deep_eq(prog: &TProgram, ty: &Ty) -> bool {
    match ty {
        Ty::Array(_) | Ty::F64 => true,
        Ty::Distinct(id) => match prog.type_def(*id) {
            TypeDef::Distinct { base, .. } => needs_deep_eq(prog, base),
            _ => false,
        },
        _ if is_datatype(ty) => (0..tags(prog, ty)).any(|tag| {
            field_types(prog, ty, tag)
                .iter()
                .any(|t| needs_deep_eq(prog, t))
        }),
        _ => false,
    }
}

/// True if a value of `ty` can reach an array (so a call that receives it
/// may change the heap).
pub fn reaches_array(prog: &TProgram, ty: &Ty) -> bool {
    match ty {
        Ty::Array(_) => true,
        _ if is_datatype(ty) => (0..tags(prog, ty)).any(|tag| {
            field_types(prog, ty, tag)
                .iter()
                .any(|t| reaches_array(prog, t))
        }),
        _ => false,
    }
}

/// The SMT declarations for every datatype in `types`, dependencies
/// first, plus the string sort.
pub fn declarations(prog: &TProgram, types: &[Ty]) -> Vec<String> {
    let mut out = vec![
        "(declare-sort Str 0)".to_string(),
        "(declare-fun str_len (Str) Int)".to_string(),
        "(declare-fun str_byte (Str Int) Int)".to_string(),
    ];
    let mut done: Vec<String> = Vec::new();
    for ty in types {
        declare(prog, ty, &mut done, &mut out);
    }
    out
}

fn declare(prog: &TProgram, ty: &Ty, done: &mut Vec<String>, out: &mut Vec<String>) {
    let ty = &resolve_distinct(prog, ty);
    if !is_datatype(ty) {
        if let Ty::Array(t) = ty {
            declare(prog, t, done, out);
        }
        return;
    }
    let s = sort(prog, ty);
    if done.contains(&s) {
        return;
    }
    done.push(s.clone());
    for tag in 0..tags(prog, ty) {
        for t in field_types(prog, ty, tag) {
            declare(prog, &t, done, out);
        }
    }
    let mut ctors = Vec::new();
    for tag in 0..tags(prog, ty) {
        let (c, accessors) = ctor(prog, ty, tag);
        let fields: Vec<String> = accessors
            .iter()
            .zip(field_types(prog, ty, tag))
            .map(|(a, t)| format!("({a} {})", sort(prog, &t)))
            .collect();
        if fields.is_empty() {
            ctors.push(format!("({c})"));
        } else {
            ctors.push(format!("({c} {})", fields.join(" ")));
        }
    }
    out.push(format!(
        "(declare-datatypes (({s} 0)) (({})))",
        ctors.join(" ")
    ));
}

/// `ty`, or the base type of a distinct type.
pub fn resolve_distinct(prog: &TProgram, ty: &Ty) -> Ty {
    match ty {
        Ty::Distinct(id) => match prog.type_def(*id) {
            TypeDef::Distinct { base, .. } => base.clone(),
            _ => ty.clone(),
        },
        _ => ty.clone(),
    }
}

/// An exact SMT literal for a float.
pub fn float_literal(x: f64) -> String {
    let bits = x.to_bits();
    let sign = bits >> 63;
    let exp = (bits >> 52) & 0x7ff;
    let mant = bits & ((1u64 << 52) - 1);
    format!("(fp #b{sign:01b} #b{exp:011b} #b{mant:052b})")
}

/// The range of an integer type.
/// The longest array or string the prover allows for: 2^56 elements,
/// more than any machine can address.
pub const MAX_LEN: i64 = 1 << 56;

pub fn int_range(ty: &Ty) -> (i64, i64) {
    match ty {
        Ty::I32 => (i32::MIN as i64, i32::MAX as i64),
        _ => (i64::MIN, i64::MAX),
    }
}

/// An integer literal in SMT syntax.
pub fn int_literal(n: i64) -> String {
    if n < 0 {
        format!("(- {})", (n as i128).abs())
    } else {
        n.to_string()
    }
}
