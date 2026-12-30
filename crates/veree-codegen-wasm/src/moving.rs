//! The functions that give memory back (regions.rs), made per type:
//! `size(v, mark, budget)`, the budget less the bytes of `v` above `mark`
//! and 8 for each value looked at, stopping once it is below 0; and
//! `move(v, mark, top)`, `v` with what is above `mark` copied to the end
//! of the heap, its addresses written as they are once the heap from `top`
//! is moved down to `mark`. An array below `mark` keeps its place and gets
//! its new buffer and elements there.

use crate::calls::PTR;
use crate::encode::op::*;
use crate::encode::{Code, Func, Val};
use crate::regions::flat;
use crate::runtime::Fb;
use crate::{Ctx, Derived, global, layout};
use veree_ast::tast::*;

const VALUE: u32 = 0;
const MARK: u32 = 1;
/// The budget of `size`, the top of `move`.
const BUDGET: u32 = 2;
const TOP: u32 = 2;

/// Whether the address in local `p` is above the mark.
fn young(c: &mut Code, p: u32) {
    c.local_get(MARK);
    c.local_get(p);
    c.op(I32_GT_U);
    c.op(I32_EQZ);
}

/// Take what `bytes` pushes (an i32) from the budget, and return if that
/// was too much.
fn spend(c: &mut Code, bytes: impl FnOnce(&mut Code)) {
    c.local_get(BUDGET);
    bytes(c);
    c.op(I64_EXTEND_I32_U);
    c.op(I64_SUB);
    stop_below_zero(c);
}

/// Set the budget to the i64 on the stack; return it if it is below 0.
fn stop_below_zero(c: &mut Code) {
    c.local_tee(BUDGET);
    c.i64_const(0);
    c.op(I64_LT_S);
    c.if_(None);
    c.local_get(BUDGET);
    c.op(RETURN);
    c.end();
}

/// Take the size of the field at `offset` of the box in local `p`.
fn size_field(cx: &mut Ctx, c: &mut Code, p: u32, offset: u32, ty: &Ty) {
    let f = cx.derived(Derived::Size, ty);
    c.local_get(p);
    c.load(PTR, offset);
    c.local_get(MARK);
    c.local_get(BUDGET);
    c.call(f);
    stop_below_zero(c);
}

/// The pointers in a box: the offset and type of each field with one.
type Pointers = Vec<(u32, Ty)>;

fn pointers(cx: &Ctx, first: u32, types: &[Ty]) -> Pointers {
    let slots = types.iter().enumerate();
    slots
        .filter(|(_, t)| !flat(cx.prog, t))
        .map(|(j, t)| (first + 8 * j as u32, t.clone()))
        .collect()
}

/// The shapes a box of type `base` has: its tag, unless it is a struct,
/// its size and its pointers.
fn shapes(cx: &Ctx, base: &Ty) -> Vec<(Option<u32>, i32, Pointers)> {
    if matches!(base, Ty::Struct(_)) {
        let fields = layout::struct_fields(cx.prog, base);
        let types: Vec<Ty> = fields.iter().map(|f| f.ty.clone()).collect();
        let size = layout::struct_size(cx.prog, base);
        return vec![(None, size, pointers(cx, 0, &types))];
    }
    (0..layout::variant_count(cx.prog, base))
        .map(|t| {
            let types = layout::variant_fields(cx.prog, base, t);
            let size = 8 + 8 * types.len() as i32;
            (Some(t), size, pointers(cx, 8, &types))
        })
        .collect()
}

/// Emit `code` for each shape, where the box in local 0 has it.
fn by_shape(
    cx: &mut Ctx,
    c: &mut Code,
    base: &Ty,
    mut code: impl FnMut(&mut Ctx, &mut Code, i32, &[(u32, Ty)]),
) {
    for (tag, size, fields) in shapes(cx, base) {
        if let Some(t) = tag {
            c.local_get(VALUE);
            c.load(Val::I32, 0);
            c.i32_const(t as i32);
            c.op(I32_EQ);
            c.if_(None);
        }
        code(cx, c, size, &fields);
        if tag.is_some() {
            c.end();
        }
    }
}

/// Emit `for i in 0..n` around `body`, which gets the local holding the
/// address of element `i` of the buffer in local `data`.
fn each_slot(f: &mut Fb, data: u32, body: impl FnOnce(&mut Code, u32)) {
    let (i, n, at) = (f.local(Val::I32), f.local(Val::I32), f.local(PTR));
    let c = &mut f.c;
    c.local_get(VALUE);
    c.load(Val::I32, 0);
    c.local_set(n);
    crate::runtime::count_loop(c, i, n, |c| {
        c.local_get(data);
        c.local_get(i);
        c.i32_const(3);
        c.op(I32_SHL);
        c.op(I32_ADD);
        c.local_set(at);
        body(c, at);
    });
}

/// Push the bytes of the buffer of the array in local 0.
fn buffer_bytes(c: &mut Code) {
    c.local_get(VALUE);
    c.load(Val::I32, 4);
    c.i32_const(3);
    c.op(I32_SHL);
}

/// Push the bytes of the string in local 0.
fn string_bytes(c: &mut Code) {
    c.local_get(VALUE);
    c.load(Val::I32, 0);
    c.i32_const(4);
    c.op(I32_ADD);
}

pub fn size(cx: &mut Ctx, ty: &Ty) -> Func {
    let mut f = Fb::new(&[PTR, PTR, Val::I64], &[Val::I64]);
    let base = cx.prog.base(ty);
    spend(&mut f.c, |c| c.i32_const(8));
    if cx.prog.is_copy(ty) || base == Ty::Str {
        // A value below the mark that no one changes in place holds
        // nothing above it.
        young(&mut f.c, VALUE);
        f.c.op(I32_EQZ);
        f.c.if_(None);
        f.c.local_get(BUDGET);
        f.c.op(RETURN);
        f.c.end();
    }
    match &base {
        Ty::Str => spend(&mut f.c, string_bytes),
        Ty::Array(elem) => {
            let data = f.local(PTR);
            let c = &mut f.c;
            spend(c, |c| c.i32_const(16));
            c.local_get(VALUE);
            c.load(PTR, 8);
            c.local_set(data);
            young(c, data);
            c.if_(None);
            spend(c, buffer_bytes);
            c.end();
            if !flat(cx.prog, elem) {
                each_slot(&mut f, data, |c, at| size_field(cx, c, at, 0, elem));
            }
        }
        _ => by_shape(cx, &mut f.c, &base, |cx, c, size, fields| {
            spend(c, |c| c.i32_const(size));
            for (offset, t) in fields {
                size_field(cx, c, VALUE, *offset, t);
            }
        }),
    }
    f.c.local_get(BUDGET);
    f.done()
}

/// Copy what `bytes` says of local `from` to the end of the heap, into
/// local `to`.
fn lift(cx: &Ctx, c: &mut Code, from: u32, to: u32, bytes: impl FnOnce(&mut Code)) {
    c.local_get(from);
    bytes(c);
    c.call(cx.rt.copy);
    c.local_set(to);
}

/// Push the address the copy in local `p` will have.
fn settled(c: &mut Code, p: u32) {
    c.local_get(p);
    c.local_get(TOP);
    c.op(I32_SUB);
    c.local_get(MARK);
    c.op(I32_ADD);
}

/// Move the pointer at `offset` of the box in local `p`.
fn move_field(cx: &mut Ctx, c: &mut Code, p: u32, offset: u32, ty: &Ty) {
    let f = cx.derived(Derived::Move, ty);
    c.local_get(p);
    c.local_get(p);
    c.load(PTR, offset);
    c.local_get(MARK);
    c.local_get(TOP);
    c.call(f);
    c.store(PTR, offset);
}

pub fn moved(cx: &mut Ctx, ty: &Ty) -> Func {
    let mut f = Fb::new(&[PTR, PTR, PTR], &[PTR]);
    let base = cx.prog.base(ty);
    let new = f.local(PTR);
    if cx.prog.is_copy(ty) || base == Ty::Str {
        young(&mut f.c, VALUE);
        f.c.op(I32_EQZ);
        f.c.if_(None);
        f.c.local_get(VALUE);
        f.c.op(RETURN);
        f.c.end();
    }
    // The value itself: a copy if it is above the mark.
    let own = |cx: &Ctx, c: &mut Code, bytes: &dyn Fn(&mut Code)| {
        c.local_get(VALUE);
        c.local_set(new);
        young(c, VALUE);
        c.if_(None);
        lift(cx, c, VALUE, new, bytes);
        c.end();
    };
    match &base {
        Ty::Str => own(cx, &mut f.c, &string_bytes),
        Ty::Array(elem) => {
            let data = f.local(PTR);
            let c = &mut f.c;
            own(cx, c, &|c| c.i32_const(16));
            c.local_get(VALUE);
            c.load(PTR, 8);
            c.local_set(data);
            young(c, data);
            c.if_(None);
            lift(cx, c, data, data, buffer_bytes);
            c.local_get(new);
            settled(c, data);
            c.store(PTR, 8);
            c.end();
            if !flat(cx.prog, elem) {
                each_slot(&mut f, data, |c, at| move_field(cx, c, at, 0, elem));
            }
        }
        _ => by_shape(cx, &mut f.c, &base, |cx, c, size, fields| {
            own(cx, c, &|c| c.i32_const(size));
            for (offset, t) in fields {
                move_field(cx, c, new, *offset, t);
            }
        }),
    }
    young(&mut f.c, VALUE);
    f.c.if_(Some(PTR));
    settled(&mut f.c, new);
    f.c.else_();
    f.c.local_get(VALUE);
    f.c.end();
    f.done()
}

/// `wipe(from)`: write over the heap from `from` to its end.
pub fn wipe(cx: &mut Ctx) -> Func {
    let fill = cx.collect.fill.unwrap_or(0);
    let mut f = Fb::new(&[PTR], &[]);
    let c = &mut f.c;
    c.block(None);
    c.loop_(None);
    c.global_get(global::HEAP);
    c.local_get(0);
    c.op(I32_GT_U);
    c.op(I32_EQZ);
    c.br_if(1);
    c.local_get(0);
    c.i64_const(i64::from_le_bytes([fill; 8]));
    c.store(Val::I64, 0);
    c.local_get(0);
    c.i32_const(8);
    c.op(I32_ADD);
    c.local_set(0);
    c.br(0);
    c.end();
    c.end();
    f.done()
}
