//! Numeric instructions on AArch64. Comparisons of floats use conditions
//! that are false when either operand is NaN, as WebAssembly requires
//! (`mi` for less than, `ls` for at most). Division never traps here: the
//! code generator checks for zero and overflow before it divides.

use super::{load, store};
use crate::asm::Asm;
use veree_codegen_wasm::encode::Val;
use veree_codegen_wasm::encode::Val::{F64, I32, I64};
use veree_codegen_wasm::encode::op::*;

/// Operands at `x` (and `y`) into scratch registers 9 (and 10) of type
/// `v`, the instructions, then register 9, of type `out`, to `to`.
struct Step<'a> {
    a: &'a mut Asm,
    x: u64,
    y: Option<u64>,
    to: u64,
}

impl Step<'_> {
    fn binary(&mut self, v: Val, out: Val, ops: &[&str]) {
        load(self.a, v, self.x, 9);
        load(self.a, v, self.y.expect("a binary operation"), 10);
        for op in ops {
            self.a.ins(op);
        }
        store(self.a, out, self.to, 9);
    }

    fn unary(&mut self, v: Val, out: Val, ops: &[&str]) {
        load(self.a, v, self.x, 9);
        for op in ops {
            self.a.ins(op);
        }
        store(self.a, out, self.to, 9);
    }
}

pub(super) fn num(a: &mut Asm, op: u8, x: u64, y: Option<u64>, to: u64) {
    let t = &mut Step { a, x, y, to };
    let cmp32 = |t: &mut Step, cond: &str| {
        t.binary(I32, I32, &["cmp w9, w10", &format!("cset w9, {cond}")]);
    };
    let cmp64 = |t: &mut Step, cond: &str| {
        t.binary(I64, I32, &["cmp x9, x10", &format!("cset w9, {cond}")]);
    };
    let fcmp = |t: &mut Step, cond: &str| {
        t.binary(F64, I32, &["fcmp d0, d1", &format!("cset w9, {cond}")]);
    };
    match op {
        I32_EQZ => t.unary(I32, I32, &["cmp w9, #0", "cset w9, eq"]),
        I32_EQ => cmp32(t, "eq"),
        I32_NE => cmp32(t, "ne"),
        I32_LT_S => cmp32(t, "lt"),
        I32_GT_S => cmp32(t, "gt"),
        I32_GT_U => cmp32(t, "hi"),
        I32_LE_S => cmp32(t, "le"),
        I32_GE_S => cmp32(t, "ge"),
        I64_EQZ => t.unary(I64, I32, &["cmp x9, #0", "cset w9, eq"]),
        I64_EQ => cmp64(t, "eq"),
        I64_NE => cmp64(t, "ne"),
        I64_LT_S => cmp64(t, "lt"),
        I64_GT_S => cmp64(t, "gt"),
        I64_LE_S => cmp64(t, "le"),
        I64_GE_S => cmp64(t, "ge"),
        F64_EQ => fcmp(t, "eq"),
        F64_NE => fcmp(t, "ne"),
        F64_LT => fcmp(t, "mi"),
        F64_GT => fcmp(t, "gt"),
        F64_LE => fcmp(t, "ls"),
        F64_GE => fcmp(t, "ge"),
        I32_ADD => t.binary(I32, I32, &["add w9, w9, w10"]),
        I32_SUB => t.binary(I32, I32, &["sub w9, w9, w10"]),
        I32_MUL => t.binary(I32, I32, &["mul w9, w9, w10"]),
        I32_DIV_S => t.binary(I32, I32, &["sdiv w9, w9, w10"]),
        I32_REM_S => t.binary(I32, I32, &["sdiv w11, w9, w10", "msub w9, w11, w10, w9"]),
        I32_AND => t.binary(I32, I32, &["and w9, w9, w10"]),
        I32_OR => t.binary(I32, I32, &["orr w9, w9, w10"]),
        I32_XOR => t.binary(I32, I32, &["eor w9, w9, w10"]),
        I32_SHR_S => t.binary(I32, I32, &["asr w9, w9, w10"]),
        I32_SHL => t.binary(I32, I32, &["lsl w9, w9, w10"]),
        I32_SHR_U => t.binary(I32, I32, &["lsr w9, w9, w10"]),
        I64_ADD => t.binary(I64, I64, &["add x9, x9, x10"]),
        I64_SUB => t.binary(I64, I64, &["sub x9, x9, x10"]),
        I64_MUL => t.binary(I64, I64, &["mul x9, x9, x10"]),
        I64_DIV_S => t.binary(I64, I64, &["sdiv x9, x9, x10"]),
        I64_DIV_U => t.binary(I64, I64, &["udiv x9, x9, x10"]),
        I64_REM_S => t.binary(I64, I64, &["sdiv x11, x9, x10", "msub x9, x11, x10, x9"]),
        I64_REM_U => t.binary(I64, I64, &["udiv x11, x9, x10", "msub x9, x11, x10, x9"]),
        I64_AND => t.binary(I64, I64, &["and x9, x9, x10"]),
        I64_OR => t.binary(I64, I64, &["orr x9, x9, x10"]),
        I64_SHL => t.binary(I64, I64, &["lsl x9, x9, x10"]),
        I64_SHR_S => t.binary(I64, I64, &["asr x9, x9, x10"]),
        I64_SHR_U => t.binary(I64, I64, &["lsr x9, x9, x10"]),
        // AArch64 counts bits only in a vector register.
        I32_POPCNT => t.unary(
            I32,
            I32,
            &[
                "fmov s0, w9",
                "cnt v0.8b, v0.8b",
                "addv b0, v0.8b",
                "fmov w9, s0",
            ],
        ),
        I64_POPCNT => t.unary(
            I64,
            I64,
            &[
                "fmov d0, x9",
                "cnt v0.8b, v0.8b",
                "addv b0, v0.8b",
                "fmov w9, s0",
            ],
        ),
        I64_XOR => t.binary(I64, I64, &["eor x9, x9, x10"]),
        F64_ABS => t.unary(F64, F64, &["fabs d0, d0"]),
        F64_NEG => t.unary(F64, F64, &["fneg d0, d0"]),
        F64_ADD => t.binary(F64, F64, &["fadd d0, d0, d1"]),
        F64_SUB => t.binary(F64, F64, &["fsub d0, d0, d1"]),
        F64_MUL => t.binary(F64, F64, &["fmul d0, d0, d1"]),
        F64_DIV => t.binary(F64, F64, &["fdiv d0, d0, d1"]),
        // The low 4 bytes of an i64 slot are already the wrapped i32.
        I32_WRAP_I64 => t.unary(I64, I64, &[]),
        I64_EXTEND_I32_S => t.unary(I32, I64, &["sxtw x9, w9"]),
        // Loading a w register clears the upper half.
        I64_EXTEND_I32_U => t.unary(I32, I64, &[]),
        F64_CONVERT_I32_S => t.unary(I32, F64, &["scvtf d0, w9"]),
        F64_CONVERT_I64_S => t.unary(I64, F64, &["scvtf d0, x9"]),
        _ => panic!("numeric opcode {op:#x} is not used by the WebAssembly backend"),
    }
}
