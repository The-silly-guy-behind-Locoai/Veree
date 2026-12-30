//! One WebAssembly function as machine code, for the instruction set
//! `isa` (isa.rs).
//!
//! The operand stack lives in the frame: its height at every instruction
//! is known (the module is valid), so stack slot k is the fixed place
//! `sp + 8 * (locals + k)`, and local i is `sp + 8 * i`. Each instruction
//! loads its operands into scratch registers, computes, and stores its
//! result, so no register allocation is needed and every value survives
//! calls. An i32 is kept in the low 4 bytes of its slot.
//!
//! Calling convention between generated functions: a register points at
//! the arguments in the caller's stack slots, which the callee copies
//! into its locals; the result comes back in the integer or float result
//! register. Imports are C functions called with the platform's
//! convention. Two callee-saved registers hold the base of linear memory
//! and the address of the globals.

use crate::asm::Asm;
use crate::decode::Instr;
use crate::isa::Isa;
use veree_codegen_wasm::encode::{Sig, Val};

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
    isa: &'a dyn Isa,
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
/// body `code`, appending it to `a`; gives the size of its frame.
pub fn translate(
    a: &mut Asm,
    isa: &dyn Isa,
    info: &ModuleInfo,
    index: u32,
    sig: &Sig,
    locals: &[Val],
    code: &[Instr],
) -> u64 {
    // The body is written first, to learn the frame size.
    let mut body = Asm::new(a.os);
    let total = sig.params.len() + locals.len();
    let mut t = FnTrans {
        a: &mut body,
        isa,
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
    isa.start(a, &name, sig.params.len());
    isa.prologue(a, frame, sig.params.len(), total);
    a.text.push_str(&body.text);
    let ret = a.local(&format!("f{index}_ret"));
    isa.label(a, &ret);
    isa.epilogue(a);
    frame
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

    /// Copy 8 bytes between frame places (byte offsets from sp).
    fn copy(&mut self, from: u64, to: u64) {
        if from != to {
            self.isa.copy(self.a, from, to);
        }
    }

    /// Put the value on top of the stack in the result register.
    fn load_result(&mut self, result: Option<Val>) {
        if let Some(v) = result {
            let at = self.slot(self.depth - 1);
            self.isa.load_result(self.a, v, at);
        }
    }

    fn jump(&mut self, label: &str) {
        self.isa.jump(self.a, label);
    }

    fn label(&mut self, name: &str) {
        self.isa.label(self.a, name);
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
            self.jump(&ret);
            return;
        };
        let f = &self.frames[i];
        if let Some(start) = &f.start {
            let start = start.clone();
            self.jump(&start);
            return;
        }
        let (entry, has_result, end) = (f.entry, f.result.is_some(), f.end.clone());
        if has_result {
            self.copy(self.slot(self.depth - 1), self.slot(entry));
        }
        self.jump(&end);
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
                self.isa.trap(self.a);
                self.live = false;
            }
            Instr::Return => {
                let result = self.info_result();
                self.load_result(result);
                let ret = self.a.local(&format!("f{}_ret", self.index));
                self.jump(&ret);
                self.live = false;
            }
            Instr::Drop => {
                self.pop();
            }
            Instr::Block(r) => self.open(r, None, None),
            Instr::Loop(r) => {
                let start = self.new_label();
                self.label(&start);
                self.open(r, Some(start), None);
            }
            Instr::If(r) => {
                let k = self.pop();
                let else_label = self.new_label();
                self.isa.jump_if_zero(self.a, self.slot(k), &else_label);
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
                let skip = self.new_label();
                self.isa.jump_if_zero(self.a, self.slot(k), &skip);
                self.branch(n);
                self.label(&skip);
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
                self.isa.global_get(self.a, i, self.slot(k));
            }
            Instr::GlobalSet(i) => {
                let k = self.pop();
                self.isa.global_set(self.a, i, self.slot(k));
            }
            Instr::Load(v, off) => {
                let k = self.slot(self.depth - 1);
                self.isa.load(self.a, Some(v), k, off, k);
            }
            Instr::Load8U(off) => {
                let k = self.slot(self.depth - 1);
                self.isa.load(self.a, None, k, off, k);
            }
            Instr::Store(v, off) => {
                let value = self.pop();
                let at = self.pop();
                self.isa
                    .store(self.a, Some(v), self.slot(at), off, self.slot(value));
            }
            Instr::Store8(off) => {
                let value = self.pop();
                let at = self.pop();
                self.isa
                    .store(self.a, None, self.slot(at), off, self.slot(value));
            }
            Instr::MemorySize => self.host("veree_host_memory_size", &[], Some(Val::I32)),
            Instr::MemoryGrow => self.host("veree_host_memory_grow", &[Val::I32], Some(Val::I32)),
            Instr::MemoryCopy => {
                self.host("veree_host_memory_copy", &[Val::I32; 3], None);
            }
            Instr::I32Const(v) => {
                let k = self.push();
                self.isa
                    .constant(self.a, Val::I32, u64::from(v as u32), self.slot(k));
            }
            Instr::I64Const(v) => {
                let k = self.push();
                self.isa.constant(self.a, Val::I64, v as u64, self.slot(k));
            }
            Instr::F64Const(bits) => {
                let k = self.push();
                self.isa.constant(self.a, Val::F64, bits, self.slot(k));
            }
            Instr::Num(op) => {
                let y = if crate::num::arity(op) == 2 {
                    let k = self.pop();
                    Some(self.slot(k))
                } else {
                    None
                };
                let k = self.pop();
                let x = self.slot(k);
                let k = self.push();
                let to = self.slot(k);
                self.isa.num(self.a, op, x, y, to);
            }
        }
    }
}
