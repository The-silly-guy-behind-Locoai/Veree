//! Control flow and calls of one function's
//! translation: unreachable code, `else` and `end`, calls of generated
//! functions and of the host's C functions.

use super::{FnTrans, Frame, fn_label};
use crate::decode::Instr;
use veree_codegen_wasm::encode::Val;

impl FnTrans<'_, '_> {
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
            self.jump(&end);
        }
        self.label(&else_label);
        self.depth = entry;
        self.live = true;
    }

    pub(super) fn end(&mut self) {
        let f = self.frames.pop().expect("end of a construct");
        if let Some(else_label) = f.else_label {
            self.label(&else_label);
        }
        self.label(&f.end);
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
        let label = fn_label(self.a, f);
        self.isa.call(self.a, &label, args, n, result);
        self.store_result(result);
    }

    /// A call to C function `name` with the platform's convention.
    pub fn host(&mut self, name: &str, params: &[Val], result: Option<Val>) {
        self.depth -= params.len();
        let args: Vec<(Val, u64)> = params
            .iter()
            .enumerate()
            .map(|(i, v)| (*v, self.slot(self.depth + i)))
            .collect();
        self.isa.host(self.a, name, &args, result);
        self.store_result(result);
    }

    pub(super) fn store_result(&mut self, result: Option<Val>) {
        let Some(v) = result else {
            return;
        };
        let k = self.push();
        let at = self.slot(k);
        self.isa.store_result(self.a, v, at);
    }
}
