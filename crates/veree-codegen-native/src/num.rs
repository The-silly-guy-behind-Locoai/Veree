//! The numeric instructions the WebAssembly backend uses, by how many
//! operands they take; each instruction set writes them (arm/num.rs,
//! x86/num.rs).

use veree_codegen_wasm::encode::op::*;

/// How many operands numeric instruction `op` takes.
pub fn arity(op: u8) -> usize {
    match op {
        I32_EQZ | I64_EQZ | F64_ABS | F64_NEG | I32_WRAP_I64 | I64_EXTEND_I32_S
        | I64_EXTEND_I32_U | I32_POPCNT | I64_POPCNT | F64_CONVERT_I32_S | F64_CONVERT_I64_S => 1,
        _ => 2,
    }
}
