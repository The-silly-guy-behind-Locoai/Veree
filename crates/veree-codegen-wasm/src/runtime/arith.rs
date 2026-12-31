//! Checked arithmetic, bounds checks and `decreases`, with the C
//! runtime's trap messages.

use super::{Fb, Part, Rt, trap};
use crate::encode::op::*;
use crate::encode::{Code, Func, Val};
use crate::{Ctx, host};
use Val::{I32, I64};

/// Trap at the location in local `loc` with a constant message.
pub(super) fn trap_const(c: &mut Code, loc: u32, msg: i32) {
    c.local_get(loc);
    c.i32_const(msg);
    c.call(host::TRAP);
    c.op(UNREACHABLE);
}

/// If the i32 condition on the stack holds, trap with `msg`.
pub(super) fn trap_if(c: &mut Code, loc: u32, msg: i32) {
    c.if_(None);
    trap_const(c, loc, msg);
    c.end();
}

/// Checked arithmetic `op(a, b, loc)`, `op` being `+ - * / %` by index.
pub(super) fn arith(cx: &mut Ctx, v: Val, op: usize) -> Func {
    let sym = ["+", "-", "*", "/", "%"][op];
    let name = if v == I64 { "i64" } else { "i32" };
    let overflow = cx.str(&format!("integer overflow in `{sym}` ({name})"));
    let by_zero = cx.str("division by zero");
    let mut f = Fb::new(&[v, v, I32], &[v]);
    let r = f.local(I64);
    let c = &mut f.c;
    if op >= 3 {
        // Division and remainder: zero, then the one overflowing case.
        c.local_get(1);
        if v == I64 {
            c.op(I64_EQZ);
        } else {
            c.op(I32_EQZ);
        }
        trap_if(c, 2, by_zero);
        c.local_get(0);
        if v == I64 {
            c.i64_const(i64::MIN);
            c.op(I64_EQ);
        } else {
            c.i32_const(i32::MIN);
            c.op(I32_EQ);
        }
        c.local_get(1);
        if v == I64 {
            c.i64_const(-1);
            c.op(I64_EQ);
        } else {
            c.i32_const(-1);
            c.op(I32_EQ);
        }
        c.op(I32_AND);
        trap_if(c, 2, overflow);
        c.local_get(0);
        c.local_get(1);
        c.op(match (v, op) {
            (I64, 3) => I64_DIV_S,
            (I64, _) => I64_REM_S,
            (_, 3) => I32_DIV_S,
            _ => I32_REM_S,
        });
        return f.done();
    }
    if v == I32 {
        // Exact in i64, then checked against the i32 range.
        c.local_get(0);
        c.op(I64_EXTEND_I32_S);
        c.local_get(1);
        c.op(I64_EXTEND_I32_S);
        c.op([I64_ADD, I64_SUB, I64_MUL][op]);
        c.local_tee(r);
        c.i64_const(i64::from(i32::MIN));
        c.op(I64_LT_S);
        c.local_get(r);
        c.i64_const(i64::from(i32::MAX));
        c.op(I64_GT_S);
        c.op(I32_OR);
        trap_if(c, 2, overflow);
        c.local_get(r);
        c.op(I32_WRAP_I64);
        return f.done();
    }
    match op {
        0 | 1 => {
            c.local_get(0);
            c.local_get(1);
            c.op(if op == 0 { I64_ADD } else { I64_SUB });
            c.local_set(r);
            // Overflow: the sign of the result is wrong.
            c.local_get(0);
            c.local_get(if op == 0 { r } else { 1 });
            c.op(I64_XOR);
            c.local_get(if op == 0 { 1 } else { 0 });
            c.local_get(r);
            c.op(I64_XOR);
            c.op(I64_AND);
            c.i64_const(0);
            c.op(I64_LT_S);
            trap_if(c, 2, overflow);
            c.local_get(r);
        }
        _ => {
            // a == -1: only b == MIN overflows. a == 0: 0. Otherwise the
            // product divided by a must give b back.
            c.local_get(0);
            c.i64_const(-1);
            c.op(I64_EQ);
            c.if_(None);
            c.local_get(1);
            c.i64_const(i64::MIN);
            c.op(I64_EQ);
            trap_if(c, 2, overflow);
            c.i64_const(0);
            c.local_get(1);
            c.op(I64_SUB);
            c.op(RETURN);
            c.end();
            c.local_get(0);
            c.op(I64_EQZ);
            c.if_(None);
            c.i64_const(0);
            c.op(RETURN);
            c.end();
            c.local_get(0);
            c.local_get(1);
            c.op(I64_MUL);
            c.local_tee(r);
            c.local_get(0);
            c.op(I64_DIV_S);
            c.local_get(1);
            c.op(I64_NE);
            trap_if(c, 2, overflow);
            c.local_get(r);
        }
    }
    f.done()
}

/// Checked `-a`.
pub(super) fn neg(cx: &mut Ctx, v: Val) -> Func {
    let name = if v == I64 { "i64" } else { "i32" };
    let overflow = cx.str(&format!("integer overflow in `-` ({name})"));
    let mut f = Fb::new(&[v, I32], &[v]);
    let c = &mut f.c;
    c.local_get(0);
    if v == I64 {
        c.i64_const(i64::MIN);
        c.op(I64_EQ);
    } else {
        c.i32_const(i32::MIN);
        c.op(I32_EQ);
    }
    trap_if(c, 1, overflow);
    if v == I64 {
        c.i64_const(0);
        c.local_get(0);
        c.op(I64_SUB);
    } else {
        c.i32_const(0);
        c.local_get(0);
        c.op(I32_SUB);
    }
    f.done()
}

/// `index(i, len, loc) -> i`: trap unless `0 <= i < len`.
pub(super) fn index(cx: &mut Ctx, rt: &Rt) -> Func {
    let (a, b) = (
        cx.str("index "),
        cx.str(" is out of bounds for an array of length "),
    );
    let mut f = Fb::new(&[I64, I64, I32], &[I64]);
    let c = &mut f.c;
    c.local_get(0);
    c.i64_const(0);
    c.op(I64_LT_S);
    c.local_get(0);
    c.local_get(1);
    c.op(I64_GE_S);
    c.op(I32_OR);
    c.if_(None);
    trap(
        c,
        rt,
        2,
        &[Part::Text(a), Part::Int(0), Part::Text(b), Part::Int(1)],
    );
    c.end();
    c.local_get(0);
    f.done()
}

/// `byte_index(i, len, loc) -> i`: trap unless `0 <= i < len`, for
/// `s.byte(i)`.
pub(super) fn byte_index(cx: &mut Ctx, rt: &Rt) -> Func {
    let (a, b) = (
        cx.str("byte "),
        cx.str(" is out of bounds for a string of length "),
    );
    let mut f = Fb::new(&[I64, I64, I32], &[I64]);
    let c = &mut f.c;
    c.local_get(0);
    c.i64_const(0);
    c.op(I64_LT_S);
    c.local_get(0);
    c.local_get(1);
    c.op(I64_GE_S);
    c.op(I32_OR);
    c.if_(None);
    trap(
        c,
        rt,
        2,
        &[Part::Text(a), Part::Int(0), Part::Text(b), Part::Int(1)],
    );
    c.end();
    c.local_get(0);
    f.done()
}

/// `shift_amount(n, width, loc) -> n`: trap unless `0 <= n < width`.
pub(super) fn shift_amount(cx: &mut Ctx, rt: &Rt) -> Func {
    let (a, b) = (cx.str("shift amount "), cx.str(" is out of range 0.."));
    let mut f = Fb::new(&[I64, I64, I32], &[I64]);
    let c = &mut f.c;
    c.local_get(0);
    c.i64_const(0);
    c.op(I64_LT_S);
    c.local_get(0);
    c.local_get(1);
    c.op(I64_GE_S);
    c.op(I32_OR);
    c.if_(None);
    trap(
        c,
        rt,
        2,
        &[Part::Text(a), Part::Int(0), Part::Text(b), Part::Int(1)],
    );
    c.end();
    c.local_get(0);
    f.done()
}

/// `slice_check(lo, hi, len, what, loc)`: trap unless `0 <= lo <= hi <= len`.
pub(super) fn slice_check(cx: &mut Ctx, rt: &Rt) -> Func {
    let (a, dots, b, c_) = (
        cx.str("slice "),
        cx.str(".."),
        cx.str(" is out of bounds for "),
        cx.str(" of length "),
    );
    let mut f = Fb::new(&[I64, I64, I64, I32, I32], &[]);
    let c = &mut f.c;
    c.local_get(0);
    c.i64_const(0);
    c.op(I64_LT_S);
    c.local_get(1);
    c.local_get(0);
    c.op(I64_LT_S);
    c.op(I32_OR);
    c.local_get(1);
    c.local_get(2);
    c.op(I64_GT_S);
    c.op(I32_OR);
    c.if_(None);
    let parts = [
        Part::Text(a),
        Part::Int(0),
        Part::Text(dots),
        Part::Int(1),
        Part::Text(b),
        Part::Str(3),
        Part::Text(c_),
        Part::Int(2),
    ];
    trap(c, rt, 4, &parts);
    c.end();
    f.done()
}

/// `decreases(now, has_prev, prev, loc, text)`: a measure must be at
/// least 0 and smaller than last iteration's.
pub(super) fn decreases(cx: &mut Ctx, rt: &Rt) -> Func {
    let (head, negative, close) = (
        cx.str("decreases failed: `"),
        cx.str("` is negative ("),
        cx.str(")"),
    );
    let (did_not, now_) = (cx.str("` did not decrease (was "), cx.str(", now "));
    let mut f = Fb::new(&[I64, I32, I64, I32, I32], &[]);
    let c = &mut f.c;
    c.local_get(0);
    c.i64_const(0);
    c.op(I64_LT_S);
    c.if_(None);
    let parts = [
        Part::Text(head),
        Part::Str(4),
        Part::Text(negative),
        Part::Int(0),
        Part::Text(close),
    ];
    trap(c, rt, 3, &parts);
    c.end();
    c.local_get(1);
    c.local_get(0);
    c.local_get(2);
    c.op(I64_GE_S);
    c.op(I32_AND);
    c.if_(None);
    let parts = [
        Part::Text(head),
        Part::Str(4),
        Part::Text(did_not),
        Part::Int(2),
        Part::Text(now_),
        Part::Int(0),
        Part::Text(close),
    ];
    trap(c, rt, 3, &parts);
    c.end();
    f.done()
}
