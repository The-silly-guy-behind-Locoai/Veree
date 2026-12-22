//! One WebAssembly function as AArch64 code.
//!
//! The operand stack lives in the frame: its height at every instruction
//! is known (the module is valid), so stack slot k is the fixed place
//! `sp + 8 * (locals + k)`, and local i is `sp + 8 * i`. Each instruction
//! loads its operands into scratch registers, computes, and stores its
//! result, so no register allocation is needed and every value survives
//! calls. An i32 is kept in the low 4 bytes of its slot.
//!
//! Calling convention between generated functions: x0 points at the
//! arguments in the caller's stack slots, which the callee copies into
//! its locals; the result comes back in x0 or d0. Imports are C functions
//! called with the platform's convention. x28 holds the base of linear
//! memory and x27 the address of the globals, both callee-saved in C.

use crate::asm::Asm;
use crate::decode::Instr;
use veri_codegen_wasm::encode::{Sig, Val};

mod flow;

/// What the translation of one function needs to know about the module.
pub struct ModuleInfo<'a> {
    /// Imported functions: C symbol and type.
    pub imports: Vec<(String, Sig)>,
    /// Types of the defined functions, by index after the imports.
    pub sigs: Vec<&'a Sig>,
}

struct Frame {
    /// The stack height when the construct started (after an `if`'s
    /// condition was popped).
    entry: usize,
    result: Option<Val>,
    /// A loop's branch target is its start; others branch to their end.
    start: Option<String>,
    end: String,
    /// An `if`'s label for its `else` part, while it has none yet.
    else_label: Option<String>,
    /// The construct began in reachable code.
    live: bool,
}

pub struct FnTrans<'a, 'b> {
    pub a: &'a mut Asm,
    info: &'a ModuleInfo<'b>,
    /// This function's index in the module's function index space.
    index: u32,
    locals: usize,
    depth: usize,
    max_depth: usize,
    live: bool,
    frames: Vec<Frame>,
    labels: u32,
}

/// The label of defined function `index` (in the function index space).
pub fn fn_label(a: &Asm, index: u32) -> String {
    a.local(&format!("f{index}"))
}

/// Translate function `index` with type `sig`, extra locals `locals` and
/// body `code`, appending it to `a`.
pub fn translate(
    a: &mut Asm,
    info: &ModuleInfo,
    index: u32,
    sig: &Sig,
    locals: &[Val],
    code: &[Instr],
) {
    // The body is written first, to learn the frame size.
    let mut body = Asm::new(a.os);
    let total = sig.params.len() + locals.len();
    let mut t = FnTrans {
        a: &mut body,
        info,
        index,
        locals: total,
        depth: 0,
        max_depth: 0,
        live: true,
        frames: Vec::new(),
        labels: 0,
    };
    for ins in code {
        t.instr(*ins);
    }
    if t.live {
        t.load_result(sig.results.first().copied());
    }
    let max_depth = t.max_depth;
    let frame = (8 * (total + max_depth + 1) as u64).div_ceil(16) * 16;
    let name = fn_label(a, index);
    a.ins(".p2align 2");
    a.label(&name);
    a.ins("stp x29, x30, [sp, #-16]!");
    a.ins("mov x29, sp");
    if frame < 4096 {
        a.ins(&format!("sub sp, sp, #{frame}"));
    } else {
        a.mov_imm("x16", frame);
        a.ins("sub sp, sp, x16");
    }
    for i in 0..sig.params.len() as u64 {
        a.mem("ldr", "x10", "x0", 8 * i, 8);
        a.mem("str", "x10", "sp", 8 * i, 8);
    }
    for i in sig.params.len()..total {
        a.mem("str", "xzr", "sp", 8 * i as u64, 8);
    }
    a.text.push_str(&body.text);
    a.label(&a.local(&format!("f{index}_ret")));
    a.ins("mov sp, x29");
    a.ins("ldp x29, x30, [sp], #16");
    a.ins("ret");
}

impl FnTrans<'_, '_> {
    fn new_label(&mut self) -> String {
        self.labels += 1;
        self.a.local(&format!("f{}_{}", self.index, self.labels))
    }

    fn slot(&self, k: usize) -> u64 {
        8 * (self.locals + k) as u64
    }

    fn push(&mut self) -> usize {
        self.depth += 1;
        self.max_depth = self.max_depth.max(self.depth);
        self.depth - 1
    }

    fn pop(&mut self) -> usize {
        self.depth -= 1;
        self.depth
    }

    /// Load stack slot `k` as a value of type `v` into scratch register n
    /// (w/x n, or d n-9 for floats).
    fn load(&mut self, v: Val, k: usize, n: u32) {
        let off = self.slot(k);
        match v {
            Val::I32 => self.a.mem("ldr", &format!("w{n}"), "sp", off, 4),
            Val::I64 => self.a.mem("ldr", &format!("x{n}"), "sp", off, 8),
            Val::F64 => self.a.mem("ldr", &format!("d{}", n - 9), "sp", off, 8),
        }
    }

    fn store(&mut self, v: Val, k: usize, n: u32) {
        let off = self.slot(k);
        match v {
            Val::I32 => self.a.mem("str", &format!("w{n}"), "sp", off, 4),
            Val::I64 => self.a.mem("str", &format!("x{n}"), "sp", off, 8),
            Val::F64 => self.a.mem("str", &format!("d{}", n - 9), "sp", off, 8),
        }
    }

    /// Copy 8 bytes between frame places (byte offsets from sp).
    fn copy(&mut self, from: u64, to: u64) {
        if from != to {
            self.a.mem("ldr", "x9", "sp", from, 8);
            self.a.mem("str", "x9", "sp", to, 8);
        }
    }

    /// Put the value on top of the stack in x0 or d0, for returning.
    fn load_result(&mut self, result: Option<Val>) {
        match result {
            Some(Val::F64) => self.a.mem("ldr", "d0", "sp", self.slot(self.depth - 1), 8),
            Some(_) => self.a.mem("ldr", "x0", "sp", self.slot(self.depth - 1), 8),
            None => {}
        }
    }

    fn open(&mut self, result: Option<Val>, start: Option<String>, else_label: Option<String>) {
        let end = self.new_label();
        self.frames.push(Frame {
            entry: self.depth,
            result,
            start,
            end,
            else_label,
            live: self.live,
        });
    }

    /// Branch to the target `n` frames out: move a block's result into
    /// place, then jump.
    fn branch(&mut self, n: u32) {
        let Some(i) = self.frames.len().checked_sub(n as usize + 1) else {
            // The function's own block: return.
            let result = self.info_result();
            self.load_result(result);
            let ret = self.a.local(&format!("f{}_ret", self.index));
            self.a.ins(&format!("b {ret}"));
            return;
        };
        let f = &self.frames[i];
        if let Some(start) = &f.start {
            let start = start.clone();
            self.a.ins(&format!("b {start}"));
            return;
        }
        let (entry, has_result, end) = (f.entry, f.result.is_some(), f.end.clone());
        if has_result {
            self.copy(self.slot(self.depth - 1), self.slot(entry));
        }
        self.a.ins(&format!("b {end}"));
    }

    fn info_result(&self) -> Option<Val> {
        let defined = self.index as usize - self.info.imports.len();
        self.info.sigs[defined].results.first().copied()
    }

    fn instr(&mut self, ins: Instr) {
        if !self.live {
            self.dead(ins);
            return;
        }
        match ins {
            Instr::Unreachable => {
                self.a.ins("brk #1");
                self.live = false;
            }
            Instr::Return => {
                let result = self.info_result();
                self.load_result(result);
                let ret = self.a.local(&format!("f{}_ret", self.index));
                self.a.ins(&format!("b {ret}"));
                self.live = false;
            }
            Instr::Drop => {
                self.pop();
            }
            Instr::Block(r) => self.open(r, None, None),
            Instr::Loop(r) => {
                let start = self.new_label();
                self.a.label(&start);
                self.open(r, Some(start), None);
            }
            Instr::If(r) => {
                let k = self.pop();
                self.load(Val::I32, k, 9);
                let else_label = self.new_label();
                self.a.ins(&format!("cbz w9, {else_label}"));
                self.open(r, None, Some(else_label));
            }
            Instr::Else => self.else_(),
            Instr::End => self.end(),
            Instr::Br(n) => {
                self.branch(n);
                self.live = false;
            }
            Instr::BrIf(n) => {
                let k = self.pop();
                self.load(Val::I32, k, 9);
                let skip = self.new_label();
                self.a.ins(&format!("cbz w9, {skip}"));
                self.branch(n);
                self.a.label(&skip);
            }
            Instr::Call(f) => self.call(f),
            Instr::LocalGet(i) => {
                let k = self.push();
                self.copy(8 * u64::from(i), self.slot(k));
            }
            Instr::LocalSet(i) => {
                let k = self.pop();
                self.copy(self.slot(k), 8 * u64::from(i));
            }
            Instr::LocalTee(i) => self.copy(self.slot(self.depth - 1), 8 * u64::from(i)),
            Instr::GlobalGet(i) => {
                let k = self.push();
                self.a.mem("ldr", "x9", "x27", 8 * u64::from(i), 8);
                self.a.mem("str", "x9", "sp", self.slot(k), 8);
            }
            Instr::GlobalSet(i) => {
                let k = self.pop();
                self.a.mem("ldr", "x9", "sp", self.slot(k), 8);
                self.a.mem("str", "x9", "x27", 8 * u64::from(i), 8);
            }
            Instr::Load(v, off) => {
                let k = self.depth - 1;
                self.address(k);
                let (reg, size) = match v {
                    Val::I32 => ("w10", 4),
                    Val::I64 => ("x10", 8),
                    Val::F64 => ("x10", 8),
                };
                self.a.mem("ldr", reg, "x9", u64::from(off), size);
                self.a.mem("str", reg, "sp", self.slot(k), size);
            }
            Instr::Store(v, off) => {
                let value = self.pop();
                let at = self.pop();
                self.address(at);
                let (reg, size) = match v {
                    Val::I32 => ("w10", 4),
                    _ => ("x10", 8),
                };
                self.a.mem("ldr", reg, "sp", self.slot(value), size);
                self.a.mem("str", reg, "x9", u64::from(off), size);
            }
            Instr::Load8U(off) => {
                let k = self.depth - 1;
                self.address(k);
                self.a.mem("ldrb", "w10", "x9", u64::from(off), 1);
                self.a.mem("str", "w10", "sp", self.slot(k), 4);
            }
            Instr::Store8(off) => {
                let value = self.pop();
                let at = self.pop();
                self.address(at);
                self.a.mem("ldr", "w10", "sp", self.slot(value), 4);
                self.a.mem("strb", "w10", "x9", u64::from(off), 1);
            }
            Instr::MemorySize => self.host("veri_host_memory_size", &[], Some(Val::I32)),
            Instr::MemoryGrow => self.host("veri_host_memory_grow", &[Val::I32], Some(Val::I32)),
            Instr::MemoryCopy => {
                self.host("veri_host_memory_copy", &[Val::I32; 3], None);
            }
            Instr::I32Const(v) => {
                let k = self.push();
                self.a.mov_imm("w9", u64::from(v as u32));
                self.store(Val::I32, k, 9);
            }
            Instr::I64Const(v) => {
                let k = self.push();
                self.a.mov_imm("x9", v as u64);
                self.store(Val::I64, k, 9);
            }
            Instr::F64Const(bits) => {
                let k = self.push();
                self.a.mov_imm("x9", bits);
                self.store(Val::I64, k, 9);
            }
            Instr::Num(op) => crate::num::num(self, op),
        }
    }

    /// Binary operation: pop two values of type `v`, run `ops` on the
    /// scratch registers (operands in 9 and 10, result in 9), push the
    /// result of type `out`.
    pub fn binary(&mut self, v: Val, out: Val, ops: &[&str]) {
        let b = self.pop();
        let a = self.pop();
        self.load(v, a, 9);
        self.load(v, b, 10);
        for op in ops {
            self.a.ins(op);
        }
        let k = self.push();
        self.store(out, k, 9);
    }

    /// Unary operation on the top of the stack (operand and result in 9).
    pub fn unary(&mut self, v: Val, out: Val, ops: &[&str]) {
        let k = self.depth - 1;
        self.load(v, k, 9);
        for op in ops {
            self.a.ins(op);
        }
        self.store(out, k, 9);
    }
}
