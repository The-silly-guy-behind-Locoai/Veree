//! What the translation of WebAssembly needs from a processor: moving
//! values between frame places, branches, calls and the numeric
//! instructions, each written for one instruction set (arm.rs, x86.rs), or
//! as LLVM's intermediate language (llvm.rs).
//!
//! Every place is a byte offset from the stack pointer, which stays put
//! in a function's body: the operand stack and the locals live in the
//! frame (func.rs). An i32 is kept in the low 4 bytes of its 8-byte slot.

use crate::asm::Asm;
use veree_codegen_wasm::encode::Val;

/// The processor native code is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    Arm64,
    X86_64,
}

impl Arch {
    /// The machine the compiler runs on, if native code can be made for it.
    pub fn host() -> Option<Arch> {
        if cfg!(target_arch = "aarch64") {
            Some(Arch::Arm64)
        } else if cfg!(target_arch = "x86_64") {
            Some(Arch::X86_64)
        } else {
            None
        }
    }

    /// The name `cc -arch` and `--arch` use.
    pub fn name(self) -> &'static str {
        match self {
            Arch::Arm64 => "arm64",
            Arch::X86_64 => "x86_64",
        }
    }

    pub(crate) fn isa(self) -> &'static dyn Isa {
        match self {
            Arch::Arm64 => &crate::arm::Arm,
            Arch::X86_64 => &crate::x86::X86,
        }
    }
}

pub(crate) trait Isa {
    /// Lines at the start of the file.
    fn header(&self, a: &mut Asm);
    /// The C function `name` the code calls, which the host defines.
    fn declare(&self, _a: &mut Asm, _name: &str, _params: &[Val], _result: Option<Val>) {}
    /// The start of generated function `name`, which takes `params`
    /// arguments.
    fn start(&self, a: &mut Asm, name: &str, _params: usize) {
        a.ins(".p2align 4");
        a.label(name);
    }
    /// A place branches jump to.
    fn label(&self, a: &mut Asm, name: &str) {
        a.label(name);
    }
    /// Enter a function with a frame of `frame` bytes: copy `params`
    /// arguments (8 bytes each, at the address in the argument register)
    /// into the first slots, and zero the slots up to `total`.
    fn prologue(&self, a: &mut Asm, frame: u64, params: usize, total: usize);
    /// Leave the function (after its return label).
    fn epilogue(&self, a: &mut Asm);
    /// Copy 8 bytes between frame places.
    fn copy(&self, a: &mut Asm, from: u64, to: u64);
    fn jump(&self, a: &mut Asm, label: &str);
    /// Jump when the i32 at `at` is zero.
    fn jump_if_zero(&self, a: &mut Asm, at: u64, label: &str);
    /// Stop the program (`unreachable`).
    fn trap(&self, a: &mut Asm);
    /// Put the value of type `v` at `at` in the result register.
    fn load_result(&self, a: &mut Asm, v: Val, at: u64);
    /// Store the result register, of type `v`, at `at`.
    fn store_result(&self, a: &mut Asm, v: Val, at: u64);
    fn global_get(&self, a: &mut Asm, index: u32, to: u64);
    fn global_set(&self, a: &mut Asm, index: u32, from: u64);
    /// The constant with these bits, of type `v`, at `to`.
    fn constant(&self, a: &mut Asm, v: Val, bits: u64, to: u64);
    /// Load a value of type `v` (`None`: one byte, zero-extended) from
    /// linear memory at the address in slot `at` plus `offset`, into `to`.
    fn load(&self, a: &mut Asm, v: Option<Val>, at: u64, offset: u32, to: u64);
    /// Store the value at `from` (`None`: its low byte) into linear memory.
    fn store(&self, a: &mut Asm, v: Option<Val>, at: u64, offset: u32, from: u64);
    /// Call generated function `label`, its `count` arguments in the slots
    /// from `args`; its result, if any, is of type `result`.
    fn call(&self, a: &mut Asm, label: &str, args: u64, count: usize, result: Option<Val>);
    /// Call C function `name` with the platform's convention.
    fn host(&self, a: &mut Asm, name: &str, args: &[(Val, u64)], result: Option<Val>);
    /// Numeric instruction `op` on the operands at `x` (and `y`), its
    /// result at `to`.
    fn num(&self, a: &mut Asm, op: u8, x: u64, y: Option<u64>, to: u64);
    /// A C-callable entry `name(mem, globals[, n])` into the function at
    /// `label`, which sets the registers the generated code relies on.
    fn entry(&self, a: &mut Asm, name: &str, label: &str, with_arg: bool);
    /// The module's data, initial globals and memory size, for the host.
    fn data(&self, a: &mut Asm, m: &veree_codegen_wasm::encode::Module) {
        crate::data(a, m);
    }
}
