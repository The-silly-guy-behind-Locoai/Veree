//! Functions made per type on first use: structural equality
//! `eq(a, b) -> bool` and deep copy `clone(a) -> a`. A copy gets new arrays
//! all the way down, so it shares nothing with the original. Those that
//! give memory back are in moving.rs.

use crate::calls::PTR;
use crate::encode::op::*;
use crate::encode::{Code, Func, Val};
use crate::runtime::Fb;
use crate::{Ctx, Derived, layout};
use veree_ast::tast::*;

pub fn build(cx: &mut Ctx, kind: Derived, ty: &Ty) -> Func {
    match kind {
        Derived::Eq => eq(cx, ty),
        Derived::Clone => clone(cx, ty),
        Derived::Size => crate::moving::size(cx, ty),
        Derived::Move => crate::moving::moved(cx, ty),
        Derived::Wipe => crate::moving::wipe(cx),
    }
}

/// Push field `offset` of box local `p` as type `ty`.
fn field(cx: &Ctx, c: &mut Code, p: u32, offset: u32, ty: &Ty) {
    c.local_get(p);
    c.load(layout::slot(cx.prog, ty), offset);
}

/// Return 0 unless the fields at `offset` of locals 0 and 1 are equal.
fn require_eq(cx: &mut Ctx, c: &mut Code, offset: u32, ty: &Ty) {
    field(cx, c, 0, offset, ty);
    field(cx, c, 1, offset, ty);
    equal(cx, c, ty);
    c.op(I32_EQZ);
    c.if_(None);
    c.i32_const(0);
    c.op(RETURN);
    c.end();
}

/// Compare the two values of type `ty` on the stack.
fn equal(cx: &mut Ctx, c: &mut Code, ty: &Ty) {
    match cx.prog.base(ty) {
        Ty::I64 => c.op(I64_EQ),
        Ty::F64 => c.op(F64_EQ),
        Ty::I32 | Ty::Bool => c.op(I32_EQ),
        Ty::Unit | Ty::Never | Ty::Error | Ty::Param(_) | Ty::State(_) => {
            c.op(DROP);
            c.op(DROP);
            c.i32_const(1);
        }
        Ty::Str => c.call(cx.rt.str_eq),
        _ => {
            let f = cx.derived(Derived::Eq, ty);
            c.call(f);
        }
    }
}

/// Return 0 unless the tags of boxes 0 and 1 are equal; leave the tag in
/// local `tag`.
fn same_tag(c: &mut Code, tag: u32) {
    c.local_get(0);
    c.load(Val::I32, 0);
    c.local_tee(tag);
    c.local_get(1);
    c.load(Val::I32, 0);
    c.op(I32_NE);
    c.if_(None);
    c.i32_const(0);
    c.op(RETURN);
    c.end();
}

fn eq(cx: &mut Ctx, ty: &Ty) -> Func {
    let v = layout::slot(cx.prog, ty);
    let mut f = Fb::new(&[v, v], &[Val::I32]);
    let base = cx.prog.base(ty);
    match &base {
        Ty::Array(elem) => {
            let (n, i, a, b) = (
                f.local(Val::I32),
                f.local(Val::I32),
                f.local(PTR),
                f.local(PTR),
            );
            let ev = layout::slot(cx.prog, elem);
            let c = &mut f.c;
            c.local_get(0);
            c.load(PTR, 0);
            c.local_tee(n);
            c.local_get(1);
            c.load(PTR, 0);
            c.op(I32_NE);
            c.if_(None);
            c.i32_const(0);
            c.op(RETURN);
            c.end();
            c.local_get(0);
            c.load(PTR, 8);
            c.local_set(a);
            c.local_get(1);
            c.load(PTR, 8);
            c.local_set(b);
            c.i32_const(0);
            c.local_set(i);
            c.block(None);
            c.loop_(None);
            c.local_get(i);
            c.local_get(n);
            c.op(I32_GE_S);
            c.br_if(1);
            for p in [a, b] {
                c.local_get(p);
                c.local_get(i);
                c.i32_const(3);
                c.op(I32_SHL);
                c.op(I32_ADD);
                c.load(ev, 0);
            }
            equal(cx, c, elem);
            c.op(I32_EQZ);
            c.if_(None);
            c.i32_const(0);
            c.op(RETURN);
            c.end();
            c.local_get(i);
            c.i32_const(1);
            c.op(I32_ADD);
            c.local_set(i);
            c.br(0);
            c.end();
            c.end();
            c.i32_const(1);
        }
        Ty::Struct(_) => {
            let fields = layout::struct_fields(cx.prog, &base).to_vec();
            for (i, fd) in fields.iter().enumerate() {
                require_eq(cx, &mut f.c, 8 * i as u32, &fd.ty);
            }
            f.c.i32_const(1);
        }
        Ty::Option(_) | Ty::Result(..) | Ty::Sum(_) => {
            let tag = f.local(Val::I32);
            same_tag(&mut f.c, tag);
            for t in 0..layout::variant_count(cx.prog, &base) {
                let types = layout::variant_fields(cx.prog, &base, t);
                if types.is_empty() {
                    continue;
                }
                f.c.local_get(tag);
                f.c.i32_const(t as i32);
                f.c.op(I32_EQ);
                f.c.if_(None);
                for (j, fty) in types.iter().enumerate() {
                    require_eq(cx, &mut f.c, 8 + 8 * j as u32, fty);
                }
                f.c.end();
            }
            f.c.i32_const(1);
        }
        _ => {
            f.c.local_get(0);
            f.c.local_get(1);
            equal(cx, &mut f.c, &base);
        }
    }
    f.done()
}

/// Replace the value of type `ty` on the stack by its deep copy.
fn copy_value(cx: &mut Ctx, c: &mut Code, ty: &Ty) {
    if !cx.prog.is_copy(ty) {
        let f = cx.derived(Derived::Clone, ty);
        c.call(f);
    }
}

/// Copy box local 0 (`size` bytes) into local `r`, then deep-copy its
/// fields of `types` starting at `first`.
fn copy_box(cx: &mut Ctx, c: &mut Code, r: u32, size: i32, first: u32, types: &[Ty]) {
    c.local_get(0);
    c.i32_const(size);
    c.call(cx.rt.copy);
    c.local_set(r);
    for (j, fty) in types.iter().enumerate() {
        if cx.prog.is_copy(fty) {
            continue;
        }
        let offset = first + 8 * j as u32;
        let v = layout::slot(cx.prog, fty);
        c.local_get(r);
        c.local_get(r);
        c.load(v, offset);
        copy_value(cx, c, fty);
        c.store(v, offset);
    }
}

fn clone(cx: &mut Ctx, ty: &Ty) -> Func {
    let v = layout::slot(cx.prog, ty);
    let mut f = Fb::new(&[v], &[v]);
    if cx.prog.is_copy(ty) {
        f.c.local_get(0);
        return f.done();
    }
    let base = cx.prog.base(ty);
    let r = f.local(PTR);
    match &base {
        Ty::Array(elem) => {
            let (n, i) = (f.local(Val::I32), f.local(Val::I32));
            let ev = layout::slot(cx.prog, elem);
            let new_array = cx.rt.new_array;
            let c = &mut f.c;
            c.local_get(0);
            c.load(PTR, 0);
            c.local_tee(n);
            c.call(new_array);
            c.local_set(r);
            c.i32_const(0);
            c.local_set(i);
            c.block(None);
            c.loop_(None);
            c.local_get(i);
            c.local_get(n);
            c.op(I32_GE_S);
            c.br_if(1);
            for p in [r, 0] {
                c.local_get(p);
                c.load(PTR, 8);
                c.local_get(i);
                c.i32_const(3);
                c.op(I32_SHL);
                c.op(I32_ADD);
            }
            c.load(ev, 0);
            copy_value(cx, c, elem);
            c.store(ev, 0);
            c.local_get(i);
            c.i32_const(1);
            c.op(I32_ADD);
            c.local_set(i);
            c.br(0);
            c.end();
            c.end();
            c.local_get(r);
        }
        Ty::Struct(_) => {
            let types: Vec<Ty> = layout::struct_fields(cx.prog, &base)
                .iter()
                .map(|f| f.ty.clone())
                .collect();
            let size = layout::struct_size(cx.prog, &base);
            copy_box(cx, &mut f.c, r, size, 0, &types);
            f.c.local_get(r);
        }
        Ty::Option(_) | Ty::Result(..) | Ty::Sum(_) => {
            // Each variant with fields is copied with its own size.
            for t in 0..layout::variant_count(cx.prog, &base) {
                let types = layout::variant_fields(cx.prog, &base, t);
                if types.iter().all(|t| cx.prog.is_copy(t)) {
                    continue;
                }
                f.c.local_get(0);
                f.c.load(Val::I32, 0);
                f.c.i32_const(t as i32);
                f.c.op(I32_EQ);
                f.c.if_(None);
                let size = 8 + 8 * types.len() as i32;
                copy_box(cx, &mut f.c, r, size, 8, &types);
                f.c.local_get(r);
                f.c.op(RETURN);
                f.c.end();
            }
            f.c.local_get(0);
        }
        _ => {
            f.c.local_get(0);
            copy_value(cx, &mut f.c, &base);
        }
    }
    f.done()
}
