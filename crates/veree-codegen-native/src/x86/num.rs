//! Numeric instructions on x86-64. Comparisons of floats are false when
//! either operand is NaN, as WebAssembly requires: `ucomisd` sets the
//! parity flag then, which `==` and `!=` test, and `<`, `<=` compare the
//! operands the other way round so that unordered reads as false. The
//! code generator checks for zero and overflow before it divides; a
//! remainder by -1 is computed as one by 1 (both are 0), which `idiv`
//! does not trap on.

use super::{d, q};
use crate::asm::Asm;
use veree_codegen_wasm::encode::op::*;

pub(super) fn num(a: &mut Asm, op: u8, x: u64, y: Option<u64>, to: u64) {
    let y = y.unwrap_or(x);
    let (dx, dy, dt) = (d(x), d(y), d(to));
    let (qx, qy, qt) = (q(x), q(y), q(to));
    let flag = |a: &mut Asm, set: &[&str]| {
        for s in set {
            a.ins(s);
        }
        a.ins("movzx eax, al");
        a.ins(&format!("mov {dt}, eax"));
    };
    let cmp32 = |a: &mut Asm, cc: &str| {
        a.ins(&format!("mov eax, {dx}"));
        a.ins(&format!("cmp eax, {dy}"));
        flag(a, &[&format!("set{cc} al")]);
    };
    let cmp64 = |a: &mut Asm, cc: &str| {
        a.ins(&format!("mov rax, {qx}"));
        a.ins(&format!("cmp rax, {qy}"));
        flag(a, &[&format!("set{cc} al")]);
    };
    // `ucomisd` of first and second, then the flags into al.
    let fcmp = |a: &mut Asm, first: &str, second: &str, set: &[&str]| {
        a.ins(&format!("movsd xmm0, {first}"));
        a.ins(&format!("ucomisd xmm0, {second}"));
        flag(a, set);
    };
    let op32 = |a: &mut Asm, ins: &str| {
        a.ins(&format!("mov eax, {dx}"));
        a.ins(&format!("{ins} eax, {dy}"));
        a.ins(&format!("mov {dt}, eax"));
    };
    let op64 = |a: &mut Asm, ins: &str| {
        a.ins(&format!("mov rax, {qx}"));
        a.ins(&format!("{ins} rax, {qy}"));
        a.ins(&format!("mov {qt}, rax"));
    };
    let fop = |a: &mut Asm, ins: &str| {
        a.ins(&format!("movsd xmm0, {qx}"));
        a.ins(&format!("{ins} xmm0, {qy}"));
        a.ins(&format!("movsd {qt}, xmm0"));
    };
    // Division: `signed`, and the register the result is in.
    let div32 = |a: &mut Asm, signed: bool, result: &str, rem: bool| {
        a.ins(&format!("mov eax, {dx}"));
        a.ins(&format!("mov ecx, {dy}"));
        if rem && signed {
            a.ins("mov edx, 1");
            a.ins("cmp ecx, -1");
            a.ins("cmove ecx, edx");
        }
        if signed {
            a.ins("cdq");
            a.ins("idiv ecx");
        } else {
            a.ins("xor edx, edx");
            a.ins("div ecx");
        }
        a.ins(&format!("mov {dt}, {result}"));
    };
    let div64 = |a: &mut Asm, signed: bool, result: &str, rem: bool| {
        a.ins(&format!("mov rax, {qx}"));
        a.ins(&format!("mov rcx, {qy}"));
        if rem && signed {
            a.ins("mov edx, 1");
            a.ins("cmp rcx, -1");
            a.ins("cmove rcx, rdx");
        }
        if signed {
            a.ins("cqo");
            a.ins("idiv rcx");
        } else {
            a.ins("xor edx, edx");
            a.ins("div rcx");
        }
        a.ins(&format!("mov {qt}, {result}"));
    };
    let shift32 = |a: &mut Asm, ins: &str| {
        a.ins(&format!("mov eax, {dx}"));
        a.ins(&format!("mov ecx, {dy}"));
        a.ins(&format!("{ins} eax, cl"));
        a.ins(&format!("mov {dt}, eax"));
    };
    let shift64 = |a: &mut Asm, ins: &str| {
        a.ins(&format!("mov rax, {qx}"));
        a.ins(&format!("mov rcx, {qy}"));
        a.ins(&format!("{ins} rax, cl"));
        a.ins(&format!("mov {qt}, rax"));
    };
    match op {
        I32_EQZ => {
            a.ins(&format!("cmp {dx}, 0"));
            flag(a, &["sete al"]);
        }
        I64_EQZ => {
            a.ins(&format!("cmp {qx}, 0"));
            flag(a, &["sete al"]);
        }
        I32_EQ => cmp32(a, "e"),
        I32_NE => cmp32(a, "ne"),
        I32_LT_S => cmp32(a, "l"),
        I32_GT_S => cmp32(a, "g"),
        I32_GT_U => cmp32(a, "a"),
        I32_LE_S => cmp32(a, "le"),
        I32_GE_S => cmp32(a, "ge"),
        I64_EQ => cmp64(a, "e"),
        I64_NE => cmp64(a, "ne"),
        I64_LT_S => cmp64(a, "l"),
        I64_GT_S => cmp64(a, "g"),
        I64_LE_S => cmp64(a, "le"),
        I64_GE_S => cmp64(a, "ge"),
        F64_EQ => fcmp(a, &qx, &qy, &["sete al", "setnp cl", "and al, cl"]),
        F64_NE => fcmp(a, &qx, &qy, &["setne al", "setp cl", "or al, cl"]),
        F64_LT => fcmp(a, &qy, &qx, &["seta al"]),
        F64_GT => fcmp(a, &qx, &qy, &["seta al"]),
        F64_LE => fcmp(a, &qy, &qx, &["setae al"]),
        F64_GE => fcmp(a, &qx, &qy, &["setae al"]),
        I32_ADD => op32(a, "add"),
        I32_SUB => op32(a, "sub"),
        I32_MUL => op32(a, "imul"),
        I32_DIV_S => div32(a, true, "eax", false),
        I32_REM_S => div32(a, true, "edx", true),
        I32_AND => op32(a, "and"),
        I32_OR => op32(a, "or"),
        I32_XOR => op32(a, "xor"),
        I32_SHR_S => shift32(a, "sar"),
        I32_SHL => shift32(a, "shl"),
        I32_SHR_U => shift32(a, "shr"),
        I64_ADD => op64(a, "add"),
        I64_SUB => op64(a, "sub"),
        I64_MUL => op64(a, "imul"),
        I64_DIV_S => div64(a, true, "rax", false),
        I64_DIV_U => div64(a, false, "rax", false),
        I64_REM_S => div64(a, true, "rdx", true),
        I64_REM_U => div64(a, false, "rdx", true),
        I64_AND => op64(a, "and"),
        I64_XOR => op64(a, "xor"),
        I64_OR => op64(a, "or"),
        I64_SHL => shift64(a, "shl"),
        I64_SHR_S => shift64(a, "sar"),
        I64_SHR_U => shift64(a, "shr"),
        I32_POPCNT => {
            a.ins(&format!("popcnt eax, {dx}"));
            a.ins(&format!("mov {dt}, eax"));
        }
        I64_POPCNT => {
            a.ins(&format!("popcnt rax, {qx}"));
            a.ins(&format!("mov {qt}, rax"));
        }
        F64_ABS | F64_NEG => {
            let ins = if op == F64_ABS { "btr" } else { "btc" };
            a.ins(&format!("mov rax, {qx}"));
            a.ins(&format!("{ins} rax, 63"));
            a.ins(&format!("mov {qt}, rax"));
        }
        F64_ADD => fop(a, "addsd"),
        F64_SUB => fop(a, "subsd"),
        F64_MUL => fop(a, "mulsd"),
        F64_DIV => fop(a, "divsd"),
        I32_WRAP_I64 => {
            if x != to {
                a.ins(&format!("mov eax, {dx}"));
                a.ins(&format!("mov {dt}, eax"));
            }
        }
        I64_EXTEND_I32_S => {
            a.ins(&format!("movsxd rax, {dx}"));
            a.ins(&format!("mov {qt}, rax"));
        }
        I64_EXTEND_I32_U => {
            a.ins(&format!("mov eax, {dx}"));
            a.ins(&format!("mov {qt}, rax"));
        }
        F64_CONVERT_I32_S => {
            a.ins(&format!("cvtsi2sd xmm0, {dx}"));
            a.ins(&format!("movsd {qt}, xmm0"));
        }
        F64_CONVERT_I64_S => {
            a.ins(&format!("cvtsi2sd xmm0, {qx}"));
            a.ins(&format!("movsd {qt}, xmm0"));
        }
        _ => panic!("numeric opcode {op:#x} is not used by the WebAssembly backend"),
    }
}
