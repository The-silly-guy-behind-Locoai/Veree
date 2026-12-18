//! Memory: the heap allocator, boxes, arrays and call depth.

use super::{Fb, Rt};
use crate::encode::op::*;
use crate::encode::{Code, Func, Val};
use crate::{Ctx, global, host};
use Val::I32;

/// `alloc(n) -> p`: `n` bytes, 8-aligned, from the heap, growing memory
/// as needed. Fresh memory is zero.
pub(super) fn alloc() -> Func {
    let mut f = Fb::new(&[I32], &[I32]);
    let (p, end) = (f.local(I32), f.local(I32));
    let c = &mut f.c;
    c.global_get(global::HEAP);
    c.local_tee(p);
    c.local_get(0);
    c.op(I32_ADD);
    c.i32_const(7);
    c.op(I32_ADD);
    c.i32_const(-8);
    c.op(I32_AND);
    c.local_tee(end);
    c.memory_size();
    c.i32_const(16);
    c.op(I32_SHL);
    c.op(I32_GT_U);
    c.if_(None);
    c.local_get(end);
    c.memory_size();
    c.i32_const(16);
    c.op(I32_SHL);
    c.op(I32_SUB);
    c.i32_const(16);
    c.op(I32_SHR_U);
    c.i32_const(1);
    c.op(I32_ADD);
    c.memory_grow();
    c.i32_const(-1);
    c.op(I32_EQ);
    c.if_(None);
    c.call(host::OOM);
    c.op(UNREACHABLE);
    c.end();
    c.end();
    c.local_get(end);
    c.global_set(global::HEAP);
    c.local_get(p);
    f.done()
}

/// `copy(p, n) -> q`: a copy of `n` bytes at `p`.
pub(super) fn copy(rt: &Rt) -> Func {
    let mut f = Fb::new(&[I32, I32], &[I32]);
    let r = f.local(I32);
    let c = &mut f.c;
    c.local_get(1);
    c.call(rt.alloc);
    c.local_tee(r);
    c.local_get(0);
    c.local_get(1);
    c.memory_copy();
    c.local_get(r);
    f.done()
}

/// Emit `for i in 0..n` (i32 locals) around `body`.
pub(super) fn count_loop(c: &mut Code, i: u32, n: u32, body: impl FnOnce(&mut Code)) {
    c.i32_const(0);
    c.local_set(i);
    c.block(None);
    c.loop_(None);
    c.local_get(i);
    c.local_get(n);
    c.op(I32_GE_S);
    c.br_if(1);
    body(c);
    c.local_get(i);
    c.i32_const(1);
    c.op(I32_ADD);
    c.local_set(i);
    c.br(0);
    c.end();
    c.end();
}

/// `enter(site)`: count a call, trapping past 10000 nested calls.
pub(super) fn enter(cx: &mut Ctx) -> Func {
    let msg = cx.str("stack overflow: more than 10000 nested calls");
    let mut f = Fb::new(&[I32], &[]);
    let c = &mut f.c;
    c.global_get(global::DEPTH);
    c.i32_const(10000);
    c.op(I32_GE_S);
    c.if_(None);
    c.local_get(0);
    c.i32_const(msg);
    c.call(host::TRAP);
    c.op(UNREACHABLE);
    c.end();
    c.global_get(global::DEPTH);
    c.i32_const(1);
    c.op(I32_ADD);
    c.global_set(global::DEPTH);
    f.done()
}

/// Push `base + 8 * i` for i32 locals `base` (an address) and `i`.
pub(super) fn slot_addr(c: &mut Code, base: u32, i: u32) {
    c.local_get(base);
    c.local_get(i);
    c.i32_const(3);
    c.op(I32_SHL);
    c.op(I32_ADD);
}

/// `new_array(n) -> a`: an array of `n` zeroed slots.
pub(super) fn new_array(rt: &Rt) -> Func {
    let mut f = Fb::new(&[I32], &[I32]);
    let h = f.local(I32);
    let c = &mut f.c;
    c.i32_const(16);
    c.call(rt.alloc);
    c.local_tee(h);
    c.local_get(0);
    c.store(I32, 0);
    c.local_get(h);
    c.local_get(0);
    c.store(I32, 4);
    c.local_get(h);
    c.local_get(0);
    c.i32_const(3);
    c.op(I32_SHL);
    c.call(rt.alloc);
    c.store(I32, 8);
    c.local_get(h);
    f.done()
}

/// `push_slot(a) -> addr`: grow `a` by one element (doubling its buffer
/// when full) and return the address of the new slot.
pub(super) fn push_slot(rt: &Rt) -> Func {
    let mut f = Fb::new(&[I32], &[I32]);
    let (len, cap, nd) = (f.local(I32), f.local(I32), f.local(I32));
    let c = &mut f.c;
    c.local_get(0);
    c.load(I32, 0);
    c.local_tee(len);
    c.local_get(0);
    c.load(I32, 4);
    c.op(I32_EQ);
    c.if_(None);
    c.local_get(len);
    c.i32_const(1);
    c.op(I32_SHL);
    c.i32_const(4);
    c.op(I32_ADD);
    c.local_set(cap);
    c.local_get(0);
    c.local_get(cap);
    c.store(I32, 4);
    c.local_get(cap);
    c.i32_const(3);
    c.op(I32_SHL);
    c.call(rt.alloc);
    c.local_tee(nd);
    c.local_get(0);
    c.load(I32, 8);
    c.local_get(len);
    c.i32_const(3);
    c.op(I32_SHL);
    c.memory_copy();
    c.local_get(0);
    c.local_get(nd);
    c.store(I32, 8);
    c.end();
    c.local_get(0);
    c.local_get(len);
    c.i32_const(1);
    c.op(I32_ADD);
    c.store(I32, 0);
    c.local_get(0);
    c.load(I32, 8);
    c.local_set(nd);
    slot_addr(c, nd, len);
    f.done()
}

/// `pop_slot(a) -> addr`: shrink `a` by one and return the address of the
/// removed slot, or 0 if `a` is empty.
pub(super) fn pop_slot() -> Func {
    let mut f = Fb::new(&[I32], &[I32]);
    let (len, data) = (f.local(I32), f.local(I32));
    let c = &mut f.c;
    c.local_get(0);
    c.load(I32, 0);
    c.local_tee(len);
    c.op(I32_EQZ);
    c.if_(None);
    c.i32_const(0);
    c.op(RETURN);
    c.end();
    c.local_get(0);
    c.local_get(len);
    c.i32_const(1);
    c.op(I32_SUB);
    c.local_tee(len);
    c.store(I32, 0);
    c.local_get(0);
    c.load(I32, 8);
    c.local_set(data);
    slot_addr(c, data, len);
    f.done()
}

/// `shift_slot(a) -> addr`: take the first slot of `a` out, moving the
/// rest down one; return the address of a copy of it, or 0 if `a` is
/// empty. A channel's `receive`.
pub(super) fn shift_slot(rt: &Rt) -> Func {
    let mut f = Fb::new(&[I32], &[I32]);
    let (len, data, first) = (f.local(I32), f.local(I32), f.local(I32));
    let c = &mut f.c;
    c.local_get(0);
    c.load(I32, 0);
    c.local_tee(len);
    c.op(I32_EQZ);
    c.if_(None);
    c.i32_const(0);
    c.op(RETURN);
    c.end();
    c.local_get(0);
    c.load(I32, 8);
    c.local_tee(data);
    c.i32_const(8);
    c.call(rt.copy);
    c.local_set(first);
    c.local_get(data);
    c.local_get(data);
    c.i32_const(8);
    c.op(I32_ADD);
    c.local_get(len);
    c.i32_const(1);
    c.op(I32_SUB);
    c.local_tee(len);
    c.i32_const(3);
    c.op(I32_SHL);
    c.memory_copy();
    c.local_get(0);
    c.local_get(len);
    c.store(I32, 0);
    c.local_get(first);
    f.done()
}
