//! Numeric instructions in LLVM's language. Its float comparisons say
//! what WebAssembly's do: ordered ones (`oeq`, `olt`, ...) are false when
//! either operand is NaN, and `une` is true then. Where LLVM leaves a
//! result undefined and WebAssembly does not, the operands are made safe
//! first: shift counts are taken modulo the width, and a remainder by -1
//! is computed as one by 1 (both are 0). Division by zero and the one
//! overflowing division never get here: the code generator checks first.

use super::{get, put, value};
use crate::asm::Asm;
use veree_codegen_wasm::encode::Val::{self, F64, I32, I64};
use veree_codegen_wasm::encode::op::*;

/// Operands at `x` and `y`, the result at `to`.
struct Step<'a> {
    a: &'a mut Asm,
    x: u64,
    y: u64,
    to: u64,
}

impl Step<'_> {
    /// `op` on two values of type `v`, giving one of the same type.
    fn binary(&mut self, v: Val, op: &str) {
        let (x, y) = (get(self.a, v, self.x), get(self.a, v, self.y));
        let r = value(self.a);
        self.a.ins(&format!("{r} = {op} {} {x}, {y}", super::ty(v)));
        put(self.a, v, &r, self.to);
    }

    /// Comparison `cmp` (`icmp eq`, `fcmp olt`, ...) as an i32.
    fn compare(&mut self, v: Val, cmp: &str) {
        let (x, y) = (get(self.a, v, self.x), get(self.a, v, self.y));
        self.flag(&format!("{cmp} {} {x}, {y}", super::ty(v)));
    }

    fn flag(&mut self, test: &str) {
        let c = value(self.a);
        self.a.ins(&format!("{c} = {test}"));
        let r = value(self.a);
        self.a.ins(&format!("{r} = zext i1 {c} to i32"));
        put(self.a, I32, &r, self.to);
    }

    /// The conversion `how` (`sext i32`, ...) of the value at `x`.
    fn convert(&mut self, from: Val, to: Val, how: &str) {
        let x = get(self.a, from, self.x);
        let r = value(self.a);
        self.a.ins(&format!("{r} = {how} {x} to {}", super::ty(to)));
        put(self.a, to, &r, self.to);
    }

    /// A shift: the count modulo the width.
    fn shift(&mut self, v: Val, op: &str) {
        let (t, mask) = (super::ty(v), if v == I32 { 31 } else { 63 });
        let (x, y) = (get(self.a, v, self.x), get(self.a, v, self.y));
        let n = value(self.a);
        self.a.ins(&format!("{n} = and {t} {y}, {mask}"));
        let r = value(self.a);
        self.a.ins(&format!("{r} = {op} {t} {x}, {n}"));
        put(self.a, v, &r, self.to);
    }

    fn count_ones(&mut self, v: Val) {
        let (t, x) = (super::ty(v), get(self.a, v, self.x));
        let r = value(self.a);
        self.a
            .ins(&format!("{r} = call {t} @llvm.ctpop.{t}({t} {x})"));
        put(self.a, v, &r, self.to);
    }

    /// A signed remainder: by -1 as by 1.
    fn rem(&mut self, v: Val) {
        let t = super::ty(v);
        let (x, y) = (get(self.a, v, self.x), get(self.a, v, self.y));
        let minus = value(self.a);
        self.a.ins(&format!("{minus} = icmp eq {t} {y}, -1"));
        let d = value(self.a);
        self.a
            .ins(&format!("{d} = select i1 {minus}, {t} 1, {t} {y}"));
        let r = value(self.a);
        self.a.ins(&format!("{r} = srem {t} {x}, {d}"));
        put(self.a, v, &r, self.to);
    }
}

pub(super) fn num(a: &mut Asm, op: u8, x: u64, y: Option<u64>, to: u64) {
    let t = &mut Step {
        a,
        x,
        y: y.unwrap_or(x),
        to,
    };
    match op {
        I32_EQZ | I64_EQZ => {
            let v = if op == I32_EQZ { I32 } else { I64 };
            let x = get(t.a, v, t.x);
            t.flag(&format!("icmp eq {} {x}, 0", super::ty(v)));
        }
        I32_EQ => t.compare(I32, "icmp eq"),
        I32_NE => t.compare(I32, "icmp ne"),
        I32_LT_S => t.compare(I32, "icmp slt"),
        I32_GT_S => t.compare(I32, "icmp sgt"),
        I32_GT_U => t.compare(I32, "icmp ugt"),
        I32_LE_S => t.compare(I32, "icmp sle"),
        I32_GE_S => t.compare(I32, "icmp sge"),
        I64_EQ => t.compare(I64, "icmp eq"),
        I64_NE => t.compare(I64, "icmp ne"),
        I64_LT_S => t.compare(I64, "icmp slt"),
        I64_GT_S => t.compare(I64, "icmp sgt"),
        I64_LE_S => t.compare(I64, "icmp sle"),
        I64_GE_S => t.compare(I64, "icmp sge"),
        F64_EQ => t.compare(F64, "fcmp oeq"),
        F64_NE => t.compare(F64, "fcmp une"),
        F64_LT => t.compare(F64, "fcmp olt"),
        F64_GT => t.compare(F64, "fcmp ogt"),
        F64_LE => t.compare(F64, "fcmp ole"),
        F64_GE => t.compare(F64, "fcmp oge"),
        I32_ADD => t.binary(I32, "add"),
        I32_SUB => t.binary(I32, "sub"),
        I32_MUL => t.binary(I32, "mul"),
        I32_DIV_S => t.binary(I32, "sdiv"),
        I32_REM_S => t.rem(I32),
        I32_AND => t.binary(I32, "and"),
        I32_OR => t.binary(I32, "or"),
        I32_XOR => t.binary(I32, "xor"),
        I32_SHL => t.shift(I32, "shl"),
        I32_SHR_S => t.shift(I32, "ashr"),
        I32_SHR_U => t.shift(I32, "lshr"),
        I64_SHL => t.shift(I64, "shl"),
        I64_SHR_S => t.shift(I64, "ashr"),
        I64_SHR_U => t.shift(I64, "lshr"),
        I64_OR => t.binary(I64, "or"),
        I32_POPCNT => t.count_ones(I32),
        I64_POPCNT => t.count_ones(I64),
        I64_ADD => t.binary(I64, "add"),
        I64_SUB => t.binary(I64, "sub"),
        I64_MUL => t.binary(I64, "mul"),
        I64_DIV_S => t.binary(I64, "sdiv"),
        I64_DIV_U => t.binary(I64, "udiv"),
        I64_REM_S => t.rem(I64),
        I64_REM_U => t.binary(I64, "urem"),
        I64_AND => t.binary(I64, "and"),
        I64_XOR => t.binary(I64, "xor"),
        F64_ABS => {
            let x = get(t.a, F64, t.x);
            let r = value(t.a);
            t.a.ins(&format!("{r} = call double @llvm.fabs.f64(double {x})"));
            put(t.a, F64, &r, t.to);
        }
        F64_NEG => {
            let x = get(t.a, F64, t.x);
            let r = value(t.a);
            t.a.ins(&format!("{r} = fneg double {x}"));
            put(t.a, F64, &r, t.to);
        }
        F64_ADD => t.binary(F64, "fadd"),
        F64_SUB => t.binary(F64, "fsub"),
        F64_MUL => t.binary(F64, "fmul"),
        F64_DIV => t.binary(F64, "fdiv"),
        I32_WRAP_I64 => t.convert(I64, I32, "trunc i64"),
        I64_EXTEND_I32_S => t.convert(I32, I64, "sext i32"),
        I64_EXTEND_I32_U => t.convert(I32, I64, "zext i32"),
        F64_CONVERT_I32_S => t.convert(I32, F64, "sitofp i32"),
        F64_CONVERT_I64_S => t.convert(I64, F64, "sitofp i64"),
        _ => panic!("numeric opcode {op:#x} is not used by the WebAssembly backend"),
    }
}
