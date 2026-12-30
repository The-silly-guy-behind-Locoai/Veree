//! How much of the stack each function takes in native code, for
//! `ensures stack <= N`. Every frame has a fixed size, the same on
//! AArch64 and x86-64 (func.rs), and each call saves 16 bytes more (the
//! caller's frame and the return address), so a call takes its frame and
//! the most that anything it calls takes. A check that fails ends the
//! program, so what reporting it takes does not count.

use crate::asm::{Asm, Os};
use crate::decode::{self, Instr};
use crate::func::{self, ModuleInfo};
use crate::isa::Arch;
use std::collections::{BTreeMap, BTreeSet};
use veree_ast::tast::{FnId, TProgram};
use veree_diagnostics::Sources;

/// What a call saves besides its frame.
const CALL: u64 = 16;

/// The bytes a call takes, or why they have no bound.
type Need = Result<u64, String>;

/// One function of the module: its frame, and what it calls.
struct Node {
    frame: u64,
    calls: Vec<u32>,
    grows: bool,
}

/// For each function with `ensures stack <= N` that takes more, or whose
/// need has no bound: the bytes it takes, or why there is no bound.
pub fn over_limit(prog: &TProgram, file: &Sources) -> Vec<(FnId, Need)> {
    if prog.fns.iter().all(|f| f.stack.is_none()) {
        return Vec::new();
    }
    let module = veree_codegen_wasm::module(prog, file, &BTreeSet::new());
    let info = ModuleInfo {
        imports: module
            .imports
            .iter()
            .map(|i| (i.name.to_string(), i.sig.clone()))
            .collect(),
        sigs: module.funcs.iter().map(|f| &f.sig).collect(),
    };
    let first = module.imports.len() as u32;
    let nodes: Vec<Node> = module
        .funcs
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let code = decode::decode(&f.code.bytes);
            let index = first + i as u32;
            let mut a = Asm::new(Os::Linux);
            let isa = Arch::Arm64.isa();
            let frame = func::translate(&mut a, isa, &info, index, &f.sig, &f.locals, &code);
            Node {
                frame,
                calls: returning(&code, &info),
                grows: code.contains(&Instr::MemoryGrow),
            }
        })
        .collect();
    let mut walk = Walk {
        info: &info,
        nodes: &nodes,
        done: BTreeMap::new(),
        open: BTreeSet::new(),
    };
    let mut out = Vec::new();
    for (i, f) in prog.fns.iter().enumerate() {
        let (Some((limit, _)), Some(w)) = (f.stack, module.wrappers[i]) else {
            continue;
        };
        let need = walk.need(w);
        if !matches!(&need, Ok(n) if *n <= limit as u64) {
            out.push((FnId(i as u32), need));
        }
    }
    out
}

/// The functions `code` calls, but not on the way to a trap, as where the
/// text of its message is built.
fn returning(code: &[Instr], info: &ModuleInfo) -> Vec<u32> {
    let mut out = Vec::new();
    let mut doomed = false;
    for i in code.iter().rev() {
        match i {
            Instr::Unreachable => doomed = true,
            Instr::Call(f) if ends(*f, info) => doomed = true,
            Instr::Call(f) if !doomed => out.push(*f),
            Instr::Block(_)
            | Instr::Loop(_)
            | Instr::If(_)
            | Instr::Else
            | Instr::End
            | Instr::Br(_)
            | Instr::BrIf(_)
            | Instr::Return => doomed = false,
            _ => {}
        }
    }
    out
}

/// Whether import `f` reports an error and ends the program.
fn ends(f: u32, info: &ModuleInfo) -> bool {
    info.imports
        .get(f as usize)
        .is_some_and(|(name, _)| name == "trap" || name == "oom")
}

struct Walk<'a> {
    info: &'a ModuleInfo<'a>,
    nodes: &'a [Node],
    done: BTreeMap<u32, Need>,
    /// The functions on the path to this one.
    open: BTreeSet<u32>,
}

impl Walk<'_> {
    fn need(&mut self, f: u32) -> Need {
        let imports = self.info.imports.len() as u32;
        if f < imports {
            return Err("it runs code of the system, such as input or output".into());
        }
        if let Some(n) = self.done.get(&f) {
            return n.clone();
        }
        if !self.open.insert(f) {
            return Err("it calls itself, or something it calls does".into());
        }
        let node = &self.nodes[(f - imports) as usize];
        let mut need: Need = Ok(0);
        if node.grows {
            need = Err("it needs new memory, which the system gives".into());
        }
        for &g in &node.calls {
            if let Ok(most) = need {
                need = self.need(g).map(|n| n.max(most));
            }
        }
        self.open.remove(&f);
        let need = need.map(|n| n + node.frame + CALL);
        self.done.insert(f, need.clone());
        need
    }
}
