//! Control flow, calls and memory addresses of one function's
//! translation: unreachable code, `else` and `end`, calls of generated
//! functions and of the host's C functions.

use super::{FnTrans, Frame, fn_label};
use crate::decode::Instr;
use veri_codegen_wasm::encode::Val;

impl FnTrans<'_, '_> {
    /// Put the memory address in stack slot `k` (an i32) in x9.
    pub(super) fn address(&mut self, k: usize) {
        self.load(Val::I32, k, 9);
        self.a.ins("add x9, x28, x9");
    }

    /// In unreachable code only the nesting matters.
    pub(super) fn dead(&mut self, ins: Instr) {
        match ins {
            Instr::Block(r) | Instr::Loop(r) | Instr::If(r) => {
                self.frames.push(Frame {
                    entry: self.depth,
                    result: r,
                    start: None,
                    end: String::new(),
                    else_label: None,
                    live: false,
                });
            }
            Instr::Else => {
                if self.frames.last().is_some_and(|f| f.live) {
                    self.else_();
                }
            }
            Instr::End => {
                if self.frames.last().is_some_and(|f| f.live) {
                    self.end();
                } else {
                    self.frames.pop();
                }
            }
            _ => {}
        }
    }

    pub(super) fn else_(&mut self) {
        let f = self.frames.last_mut().expect("else inside an if");
        let else_label = f.else_label.take().expect("an if has one else");
        let (end, entry) = (f.end.clone(), f.entry);
        if self.live {
            self.a.ins(&format!("b {end}"));
        }
        self.a.label(&else_label);
        self.depth = entry;
        self.live = true;
    }

    pub(super) fn end(&mut self) {
        let f = self.frames.pop().expect("end of a construct");
        if let Some(else_label) = f.else_label {
            self.a.label(&else_label);
        }
        self.a.label(&f.end);
        self.depth = f.entry;
        if f.result.is_some() {
            self.push();
        }
        self.live = true;
    }

    /// A call to a defined function or an import.
    pub(super) fn call(&mut self, f: u32) {
        let imports = self.info.imports.len();
        if (f as usize) < imports {
            let (name, sig) = &self.info.imports[f as usize];
            let (name, params, result) = (
                name.clone(),
                sig.params.clone(),
                sig.results.first().copied(),
            );
            self.host(&name, &params, result);
            return;
        }
        let sig = self.info.sigs[f as usize - imports];
        let (n, result) = (sig.params.len(), sig.results.first().copied());
        self.depth -= n;
        let args = self.slot(self.depth);
        self.a.sp_addr("x0", args);
        let label = fn_label(self.a, f);
        self.a.ins(&format!("bl {label}"));
        self.store_result(result);
    }

    /// A call to C function `name` with the platform's convention.
    pub fn host(&mut self, name: &str, params: &[Val], result: Option<Val>) {
        self.depth -= params.len();
        let (mut ints, mut floats) = (0, 0);
        for (i, v) in params.iter().enumerate() {
            let off = self.slot(self.depth + i);
            match v {
                Val::F64 => {
                    self.a.mem("ldr", &format!("d{floats}"), "sp", off, 8);
                    floats += 1;
                }
                Val::I32 => {
                    self.a.mem("ldr", &format!("w{ints}"), "sp", off, 4);
                    ints += 1;
                }
                Val::I64 => {
                    self.a.mem("ldr", &format!("x{ints}"), "sp", off, 8);
                    ints += 1;
                }
            }
        }
        let sym = self.a.sym(name);
        self.a.ins(&format!("bl {sym}"));
        self.store_result(result);
    }

    pub(super) fn store_result(&mut self, result: Option<Val>) {
        let Some(v) = result else {
            return;
        };
        let k = self.push();
        let off = self.slot(k);
        match v {
            Val::F64 => self.a.mem("str", "d0", "sp", off, 8),
            Val::I32 => self.a.mem("str", "w0", "sp", off, 4),
            Val::I64 => self.a.mem("str", "x0", "sp", off, 8),
        }
    }
}
