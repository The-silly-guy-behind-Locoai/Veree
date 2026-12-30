//! Strings: joining, decimal text, equality and slices.

use super::memory::{count_loop, slot_addr};
use super::{Fb, Part, Rt, trap};
use crate::Ctx;
use crate::encode::op::*;
use crate::encode::{Code, Func, Val};
use Val::{I32, I64};

/// `cat(a, b) -> s`: two strings joined.
pub(super) fn cat(rt: &Rt) -> Func {
    let mut f = Fb::new(&[I32, I32], &[I32]);
    let (la, lb, r) = (f.local(I32), f.local(I32), f.local(I32));
    let c = &mut f.c;
    c.local_get(0);
    c.load(I32, 0);
    c.local_set(la);
    c.local_get(1);
    c.load(I32, 0);
    c.local_set(lb);
    c.local_get(la);
    c.local_get(lb);
    c.op(I32_ADD);
    c.i32_const(4);
    c.op(I32_ADD);
    c.call(rt.alloc);
    c.local_tee(r);
    c.local_get(la);
    c.local_get(lb);
    c.op(I32_ADD);
    c.store(I32, 0);
    // r + 4 <- a's bytes; r + 4 + la <- b's bytes.
    c.local_get(r);
    c.i32_const(4);
    c.op(I32_ADD);
    c.local_get(0);
    c.i32_const(4);
    c.op(I32_ADD);
    c.local_get(la);
    c.memory_copy();
    c.local_get(r);
    c.i32_const(4);
    c.op(I32_ADD);
    c.local_get(la);
    c.op(I32_ADD);
    c.local_get(1);
    c.i32_const(4);
    c.op(I32_ADD);
    c.local_get(lb);
    c.memory_copy();
    c.local_get(r);
    f.done()
}

/// `i64_text(v) -> s`: `v` in decimal.
pub(super) fn i64_text(rt: &Rt) -> Func {
    let mut f = Fb::new(&[I64], &[I32]);
    let (neg, m, n, r, i, t) = (
        f.local(I32),
        f.local(I64),
        f.local(I32),
        f.local(I32),
        f.local(I32),
        f.local(I64),
    );
    let c = &mut f.c;
    // neg = v < 0; m = |v| (unsigned, so i64::MIN works too).
    c.local_get(0);
    c.i64_const(0);
    c.op(I64_LT_S);
    c.local_tee(neg);
    c.if_(Some(I64));
    c.i64_const(0);
    c.local_get(0);
    c.op(I64_SUB);
    c.else_();
    c.local_get(0);
    c.end();
    c.local_tee(m);
    c.local_set(t);
    // n = number of digits.
    c.loop_(None);
    c.local_get(n);
    c.i32_const(1);
    c.op(I32_ADD);
    c.local_set(n);
    c.local_get(t);
    c.i64_const(10);
    c.op(I64_DIV_U);
    c.local_tee(t);
    c.i64_const(0);
    c.op(I64_NE);
    c.br_if(0);
    c.end();
    c.local_get(n);
    c.local_get(neg);
    c.op(I32_ADD);
    c.local_set(n);
    c.local_get(n);
    c.i32_const(4);
    c.op(I32_ADD);
    c.call(rt.alloc);
    c.local_tee(r);
    c.local_get(n);
    c.store(I32, 0);
    // Digits from the end.
    c.local_get(r);
    c.i32_const(4);
    c.op(I32_ADD);
    c.local_get(n);
    c.op(I32_ADD);
    c.local_set(i);
    c.local_get(m);
    c.local_set(t);
    c.loop_(None);
    c.local_get(i);
    c.i32_const(1);
    c.op(I32_SUB);
    c.local_tee(i);
    c.local_get(t);
    c.i64_const(10);
    c.op(I64_REM_U);
    c.op(I32_WRAP_I64);
    c.i32_const(48);
    c.op(I32_ADD);
    c.store8(0);
    c.local_get(t);
    c.i64_const(10);
    c.op(I64_DIV_U);
    c.local_tee(t);
    c.i64_const(0);
    c.op(I64_NE);
    c.br_if(0);
    c.end();
    c.local_get(neg);
    c.if_(None);
    c.local_get(r);
    c.i32_const(45);
    c.store8(4);
    c.end();
    c.local_get(r);
    f.done()
}

/// `str_eq(a, b) -> bool`.
pub(super) fn str_eq() -> Func {
    let mut f = Fb::new(&[I32, I32], &[I32]);
    let (n, i) = (f.local(I32), f.local(I32));
    let c = &mut f.c;
    c.local_get(0);
    c.load(I32, 0);
    c.local_tee(n);
    c.local_get(1);
    c.load(I32, 0);
    c.op(I32_NE);
    c.if_(None);
    c.i32_const(0);
    c.op(RETURN);
    c.end();
    count_loop(c, i, n, |c| {
        c.local_get(0);
        c.local_get(i);
        c.op(I32_ADD);
        c.load8_u(4);
        c.local_get(1);
        c.local_get(i);
        c.op(I32_ADD);
        c.load8_u(4);
        c.op(I32_NE);
        c.if_(None);
        c.i32_const(0);
        c.op(RETURN);
        c.end();
    });
    c.i32_const(1);
    f.done()
}

/// `ct_eq(pa, na, pb, nb) -> bool`: every byte is read, with no early exit.
pub(super) fn ct_eq() -> Func {
    let mut f = Fb::new(&[I32, I32, I32, I32], &[I32]);
    let (d, i) = (f.local(I32), f.local(I32));
    let c = &mut f.c;
    c.local_get(1);
    c.local_get(3);
    c.op(I32_NE);
    c.if_(None);
    c.i32_const(0);
    c.op(RETURN);
    c.end();
    count_loop(c, i, 1, |c| {
        c.local_get(d);
        c.local_get(0);
        c.local_get(i);
        c.op(I32_ADD);
        c.load8_u(0);
        c.local_get(2);
        c.local_get(i);
        c.op(I32_ADD);
        c.load8_u(0);
        c.op(I32_XOR);
        c.op(I32_OR);
        c.local_set(d);
    });
    c.local_get(d);
    c.op(I32_EQZ);
    f.done()
}

/// `boundary(s, i) -> bool`: byte offset `i` of `s` starts a character
/// (or is the end).
pub(super) fn boundary() -> Func {
    let mut f = Fb::new(&[I32, I64], &[I32]);
    let c = &mut f.c;
    c.local_get(1);
    c.op(I64_EQZ);
    c.local_get(1);
    c.local_get(0);
    c.load(I32, 0);
    c.op(I64_EXTEND_I32_U);
    c.op(I64_EQ);
    c.op(I32_OR);
    c.if_(Some(I32));
    c.i32_const(1);
    c.else_();
    c.local_get(0);
    c.local_get(1);
    c.op(I32_WRAP_I64);
    c.op(I32_ADD);
    c.load8_u(4);
    c.i32_const(0xC0);
    c.op(I32_AND);
    c.i32_const(0x80);
    c.op(I32_NE);
    c.end();
    f.done()
}

/// `str_slice(s, lo, hi, loc) -> s[lo..hi]`.
pub(super) fn str_slice(cx: &mut Ctx, rt: &Rt) -> Func {
    let what = cx.str("a string");
    let (a, dots, b) = (
        cx.str("slice "),
        cx.str(".."),
        cx.str(" of a string does not fall on character boundaries"),
    );
    let mut f = Fb::new(&[I32, I64, I64, I32], &[I32]);
    let (n, r) = (f.local(I32), f.local(I32));
    let c = &mut f.c;
    c.local_get(1);
    c.local_get(2);
    c.local_get(0);
    c.load(I32, 0);
    c.op(I64_EXTEND_I32_U);
    c.i32_const(what);
    c.local_get(3);
    c.call(rt.slice_check);
    c.local_get(0);
    c.local_get(1);
    c.call(rt.boundary);
    c.local_get(0);
    c.local_get(2);
    c.call(rt.boundary);
    c.op(I32_AND);
    c.op(I32_EQZ);
    c.if_(None);
    let parts = [
        Part::Text(a),
        Part::Int(1),
        Part::Text(dots),
        Part::Int(2),
        Part::Text(b),
    ];
    trap(c, rt, 3, &parts);
    c.end();
    c.local_get(2);
    c.local_get(1);
    c.op(I64_SUB);
    c.op(I32_WRAP_I64);
    c.local_tee(n);
    c.i32_const(4);
    c.op(I32_ADD);
    c.call(rt.alloc);
    c.local_tee(r);
    c.local_get(n);
    c.store(I32, 0);
    c.local_get(r);
    c.i32_const(4);
    c.op(I32_ADD);
    c.local_get(0);
    c.i32_const(4);
    c.op(I32_ADD);
    c.local_get(1);
    c.op(I32_WRAP_I64);
    c.op(I32_ADD);
    c.local_get(n);
    c.memory_copy();
    c.local_get(r);
    f.done()
}

/// `join(parts, sep) -> s`: the strings of array `parts` with `sep`
/// between them.
pub(super) fn join(rt: &Rt) -> Func {
    let mut f = Fb::new(&[I32, I32], &[I32]);
    let (n, data, total, i, r, pos, s) = (
        f.local(I32),
        f.local(I32),
        f.local(I32),
        f.local(I32),
        f.local(I32),
        f.local(I32),
        f.local(I32),
    );
    let c = &mut f.c;
    c.local_get(0);
    c.load(I32, 0);
    c.local_set(n);
    c.local_get(0);
    c.load(I32, 8);
    c.local_set(data);
    count_loop(c, i, n, |c| {
        c.local_get(total);
        slot_addr(c, data, i);
        c.load(I32, 0);
        c.load(I32, 0);
        c.op(I32_ADD);
        c.local_set(total);
    });
    c.local_get(n);
    c.i32_const(0);
    c.op(I32_GT_S);
    c.if_(None);
    c.local_get(total);
    c.local_get(n);
    c.i32_const(1);
    c.op(I32_SUB);
    c.local_get(1);
    c.load(I32, 0);
    c.op(I32_MUL);
    c.op(I32_ADD);
    c.local_set(total);
    c.end();
    c.local_get(total);
    c.i32_const(4);
    c.op(I32_ADD);
    c.call(rt.alloc);
    c.local_tee(r);
    c.local_get(total);
    c.store(I32, 0);
    c.local_get(r);
    c.i32_const(4);
    c.op(I32_ADD);
    c.local_set(pos);
    let append = |c: &mut Code, str_local: u32| {
        c.local_get(pos);
        c.local_get(str_local);
        c.i32_const(4);
        c.op(I32_ADD);
        c.local_get(str_local);
        c.load(I32, 0);
        c.memory_copy();
        c.local_get(pos);
        c.local_get(str_local);
        c.load(I32, 0);
        c.op(I32_ADD);
        c.local_set(pos);
    };
    count_loop(c, i, n, |c| {
        c.local_get(i);
        c.i32_const(0);
        c.op(I32_GT_S);
        c.if_(None);
        append(c, 1);
        c.end();
        slot_addr(c, data, i);
        c.load(I32, 0);
        c.local_set(s);
        append(c, s);
    });
    c.local_get(r);
    f.done()
}

/// `from_bytes(xs) -> s`: the string with the bytes in array `xs`, or 0 if
/// they are not valid UTF-8. `need` counts the bytes the character being
/// read still lacks, the next of which is in `lo..=hi`.
pub(super) fn from_bytes(rt: &Rt) -> Func {
    let mut f = Fb::new(&[I32], &[I32]);
    let (n, data, i, r, need) = (
        f.local(I32),
        f.local(I32),
        f.local(I32),
        f.local(I32),
        f.local(I32),
    );
    let (b, lo, hi) = (f.local(I64), f.local(I64), f.local(I64));
    let c = &mut f.c;
    let any_byte = |c: &mut Code| {
        c.i64_const(0x80);
        c.local_set(lo);
        c.i64_const(0xBF);
        c.local_set(hi);
    };
    let unless = |c: &mut Code, from: i64, to: i64| {
        c.local_get(b);
        c.i64_const(from);
        c.op(I64_LT_S);
        c.local_get(b);
        c.i64_const(to);
        c.op(I64_GT_S);
        c.op(I32_OR);
        c.if_(None);
        c.i32_const(0);
        c.op(RETURN);
        c.end();
    };
    // After the first byte `first`, the next one is at least or at most
    // `bound`.
    let after = |c: &mut Code, first: i64, limit: u32, bound: i64| {
        c.local_get(b);
        c.i64_const(first);
        c.op(I64_EQ);
        c.if_(None);
        c.i64_const(bound);
        c.local_set(limit);
        c.end();
    };
    c.local_get(0);
    c.load(I32, 0);
    c.local_set(n);
    c.local_get(0);
    c.load(I32, 8);
    c.local_set(data);
    c.local_get(n);
    c.i32_const(4);
    c.op(I32_ADD);
    c.call(rt.alloc);
    c.local_tee(r);
    c.local_get(n);
    c.store(I32, 0);
    any_byte(c);
    count_loop(c, i, n, |c| {
        slot_addr(c, data, i);
        c.load(I64, 0);
        c.local_set(b);
        c.local_get(need);
        c.if_(None);
        c.local_get(b);
        c.local_get(lo);
        c.op(I64_LT_S);
        c.local_get(b);
        c.local_get(hi);
        c.op(I64_GT_S);
        c.op(I32_OR);
        c.if_(None);
        c.i32_const(0);
        c.op(RETURN);
        c.end();
        any_byte(c);
        c.local_get(need);
        c.i32_const(1);
        c.op(I32_SUB);
        c.local_set(need);
        c.else_();
        unless(c, 0, 0xF4);
        c.local_get(b);
        c.i64_const(0x80);
        c.op(I64_GE_S);
        c.if_(None);
        unless(c, 0xC2, 0xF4);
        c.i32_const(1);
        c.local_get(b);
        c.i64_const(0xE0);
        c.op(I64_GE_S);
        c.op(I32_ADD);
        c.local_get(b);
        c.i64_const(0xF0);
        c.op(I64_GE_S);
        c.op(I32_ADD);
        c.local_set(need);
        after(c, 0xE0, lo, 0xA0);
        after(c, 0xED, hi, 0x9F);
        after(c, 0xF0, lo, 0x90);
        after(c, 0xF4, hi, 0x8F);
        c.end();
        c.end();
        c.local_get(r);
        c.local_get(i);
        c.op(I32_ADD);
        c.local_get(b);
        c.op(I32_WRAP_I64);
        c.store8(4);
    });
    c.local_get(need);
    c.if_(None);
    c.i32_const(0);
    c.op(RETURN);
    c.end();
    c.local_get(r);
    f.done()
}
