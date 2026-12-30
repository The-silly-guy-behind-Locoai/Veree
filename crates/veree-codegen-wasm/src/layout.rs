//! How Veree values live in WebAssembly.
//!
//! - `i64` is an i64, `f64` an f64; `i32`, `bool` and `()` are i32 (with
//!   `()` always 0). `!` has no value.
//! - Every other value is an i32 pointer into linear memory:
//!   - `Str`: a 4-byte length, then the bytes. Strings never change.
//!   - `[T]`: a header `{len: i32, cap: i32, data: i32}` shared by every
//!     alias (like C), with elements in 8-byte slots at `data`.
//!   - a struct: field `i` in the 8-byte slot at `8 * i`.
//!   - a sum type, `Option` or `Result`: the tag at 0, then the fields of
//!     the variant in slots from 8 (`Some`'s value, `Ok`'s or `Err`'s at 8).
//!   - `Shared[T]`: a cell, one 8-byte slot that every copy of the
//!     pointer reaches (a lock's slot holds whether it is held).
//!
//! Structs, sums, options and results are values: a box is changed in
//! place only through a place (`p.x = 1`), and the place first gets its
//! own copy of the box (see places.rs), so no other value sees the change.
//! Memory is given back at the end of calls and iterations (regions.rs).

use crate::encode::Val;
use veree_ast::tast::*;

/// The WebAssembly type of a value of `ty`; `None` for `!`.
pub fn val(prog: &TProgram, ty: &Ty) -> Option<Val> {
    match ty {
        Ty::I64 => Some(Val::I64),
        Ty::F64 => Some(Val::F64),
        Ty::Never => None,
        Ty::Distinct(_) => val(prog, &prog.base(ty)),
        Ty::Measure(base, _) | Ty::Secret(base) | Ty::Untrusted(base) => val(prog, base),
        _ => Some(Val::I32),
    }
}

/// Like [`val`], with `!` stored as an i32 (a local that never gets a value).
pub fn slot(prog: &TProgram, ty: &Ty) -> Val {
    val(prog, ty).unwrap_or(Val::I32)
}

/// The fields of struct type `ty`.
pub fn struct_fields<'p>(prog: &'p TProgram, ty: &Ty) -> &'p [FieldDef] {
    match ty {
        Ty::Struct(id) => match prog.type_def(*id) {
            TypeDef::Struct { fields, .. } => fields,
            _ => unreachable!("struct id"),
        },
        Ty::Distinct(_) => struct_fields(prog, &prog.base(ty)),
        _ => unreachable!("a struct type, found {ty:?}"),
    }
}

/// The size in bytes of a struct box.
pub fn struct_size(prog: &TProgram, ty: &Ty) -> i32 {
    8 * (struct_fields(prog, ty).len().max(1) as i32)
}

/// The types of the fields of variant `tag` of a sum type, Option or Result.
pub fn variant_fields(prog: &TProgram, ty: &Ty, tag: u32) -> Vec<Ty> {
    match ty {
        Ty::Option(t) if tag == 1 => vec![(**t).clone()],
        Ty::Option(_) => vec![],
        Ty::Result(t, _) if tag == 0 => vec![(**t).clone()],
        Ty::Result(_, e) => vec![(**e).clone()],
        Ty::Sum(id) => match prog.type_def(*id) {
            TypeDef::Sum { variants, .. } => variants[tag as usize]
                .fields
                .iter()
                .map(|f| f.ty.clone())
                .collect(),
            _ => unreachable!("sum id"),
        },
        Ty::Distinct(_) => variant_fields(prog, &prog.base(ty), tag),
        _ => unreachable!("a variant type, found {ty:?}"),
    }
}

/// The number of variants of a sum type, Option or Result.
pub fn variant_count(prog: &TProgram, ty: &Ty) -> u32 {
    match ty {
        Ty::Option(_) | Ty::Result(..) => 2,
        Ty::Sum(id) => match prog.type_def(*id) {
            TypeDef::Sum { variants, .. } => variants.len() as u32,
            _ => unreachable!("sum id"),
        },
        Ty::Distinct(_) => variant_count(prog, &prog.base(ty)),
        _ => unreachable!("a variant type"),
    }
}

/// The element type of an array type.
pub fn elem(prog: &TProgram, ty: &Ty) -> Ty {
    match ty {
        Ty::Array(t) => (**t).clone(),
        Ty::Distinct(_) => elem(prog, &prog.base(ty)),
        _ => unreachable!("an array type, found {ty:?}"),
    }
}
