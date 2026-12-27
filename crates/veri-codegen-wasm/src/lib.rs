//! WebAssembly code generation from the typed AST.
//!
//! The output is a `.wasm` module and a small Node.js runner (`.mjs`) that
//! hosts it. The module does the computing; it imports from the runner
//! only output, input, traps, float formatting and the functions on text
//! from outside (runner.mjs). Values are laid out as layout.rs describes.
//!
//! Like the C backend, every Veri function becomes two functions: a body,
//! and a wrapper that counts call depth, checks `requires`, saves
//! `old(...)` values, calls the body and checks `ensures`. Evaluation order
//! is the interpreter's left-to-right order, and every trap prints the
//! interpreter's message.

mod calls;
mod data;
mod derived;
pub mod encode;
mod exprs;
mod func;
mod layout;
mod places;
mod runtime;
mod stmts;
mod tasks;
mod text;
mod values;

use data::Data;
use encode::{Func, Import, Module, Sig, Val};
use runtime::Rt;
use std::collections::{BTreeSet, HashMap};
use veri_ast::tast::*;
use veri_diagnostics::{Sources, Span};

/// The runner script, with `__HOST__`, `__WASM__` and `__RUNNER__` to
/// fill in (see [`runner`]).
pub const RUNNER: &str = include_str!("runner.mjs");

/// Functions the module imports from the runner, by index.
pub(crate) mod host {
    pub const PRINT: u32 = 0;
    pub const TRAP: u32 = 1;
    pub const OOM: u32 = 2;
    pub const F64_TEXT: u32 = 3;
    pub const F64_REM: u32 = 4;
    pub const READ_LINE: u32 = 5;
    pub const ESCAPE_HTML: u32 = 6;
    pub const QUOTE: u32 = 7;
    pub const CHECK_PATH: u32 = 8;
    pub const PARSE_I64: u32 = 9;
    pub const RANDOM: u32 = 10;
    pub const NOW: u32 = 11;
    pub const PROGRAM_ARGS: u32 = 12;
    pub const READ_FILE: u32 = 13;
    pub const WRITE_FILE: u32 = 14;
    pub const RUN_PROGRAM: u32 = 15;
    pub const EPRINT: u32 = 16;
    pub const EXIT: u32 = 17;
    pub const EXCHANGE: u32 = 18;
    pub const COUNT: u32 = 19;
}

/// Mutable globals, by index.
pub(crate) mod global {
    /// The next free heap address.
    pub const HEAP: u32 = 0;
    /// Calls in progress.
    pub const DEPTH: u32 = 1;
    /// Loop iterations started and calls made (for `steps`).
    pub const STEPS: u32 = 2;
    /// Above 0 while a contract is checked: steps are not counted.
    pub const SPEC: u32 = 3;
    /// Locks the running task holds.
    pub const HELD: u32 = 4;
}

fn host_imports() -> Vec<Import> {
    use Val::*;
    let f = |name, params: &[Val], results: &[Val]| Import {
        module: "veri",
        name,
        sig: Sig::new(params, results),
    };
    vec![
        f("print", &[I32], &[]),
        f("trap", &[I32, I32], &[]),
        f("oom", &[], &[]),
        f("f64_text", &[F64], &[I32]),
        f("f64_rem", &[F64, F64], &[F64]),
        f("read_line", &[], &[I32]),
        f("escape_html", &[I32], &[I32]),
        f("quote", &[I32, I32], &[I32]),
        f("check_path", &[I32], &[I32]),
        f("parse_i64", &[I32, I32], &[I32]),
        f("random", &[I64, I64], &[I64]),
        f("now", &[], &[I64]),
        // Files, programs and the command line: each gives the whole
        // value (an array, or a Result), built in memory by the host.
        f("program_args", &[], &[I32]),
        f("read_file", &[I32], &[I32]),
        f("write_file", &[I32, I32], &[I32]),
        f("run_program", &[I32, I32, I32], &[I32]),
        // `eprint(text)`; `exit(code, location)` checks the code and ends
        // the program.
        f("eprint", &[I32], &[]),
        f("exit", &[I64, I32], &[]),
        // The network: a Result, as `read_file` gives.
        f("exchange", &[I32, I32], &[I32]),
    ]
}

/// Generate a WebAssembly module from a checked program that has a `main`.
pub fn generate(prog: &TProgram, file: &Sources) -> Vec<u8> {
    generate_proved(prog, file, &BTreeSet::new())
}

/// Like [`generate`], leaving out the runtime checks in `proved` (which
/// `veri prove` showed can never fail) wherever that has no visible effect.
pub fn generate_proved(prog: &TProgram, file: &Sources, proved: &BTreeSet<Check>) -> Vec<u8> {
    module(prog, file, proved).encode()
}

/// The module [`generate_proved`] encodes, for a backend that translates
/// it further (the native backend compiles it to machine code). Host
/// imports are in module "veri", in the order of [`host_imports`]; exports
/// are `alloc` and, with a `main`, `main`.
pub fn module(prog: &TProgram, file: &Sources, proved: &BTreeSet<Check>) -> Module {
    let erased = veri_ast::erase::erasable(prog, proved);
    let mut cx = Ctx {
        prog,
        file,
        erased: &erased,
        steps: prog
            .exprs
            .iter()
            .any(|e| matches!(e.kind, TExprKind::Steps)),
        data: Data::default(),
        rt: Rt::default(),
        user: vec![None; prog.fns.len()],
        funcs: Vec::new(),
        derived: HashMap::new(),
        queue: Vec::new(),
    };
    runtime::build(&mut cx);
    let laws: Vec<usize> = prog.not_compiled();
    for i in (0..prog.fns.len()).filter(|i| !laws.contains(i)) {
        cx.user[i] = Some((cx.reserve(), cx.reserve()));
    }
    for i in 0..prog.fns.len() {
        if let Some((wrapper, body)) = cx.user[i] {
            let id = FnId(i as u32);
            let f = calls::body_fn(&mut cx, id);
            cx.define(body, f);
            let f = calls::wrapper_fn(&mut cx, id);
            cx.define(wrapper, f);
        }
    }
    while let Some((kind, ty, index)) = cx.queue.pop() {
        let f = derived::build(&mut cx, kind, &ty);
        cx.define(index, f);
    }
    let entry = prog.main.map(|main| {
        let index = cx.reserve();
        let f = calls::entry_fn(&mut cx, main);
        cx.define(index, f);
        index
    });
    cx.finish(entry)
}

/// What every module starts with, for a code generator that writes the
/// rest itself (selfhost/wasm): the runtime's functions, which come right
/// after the host imports, the data segment they need (from
/// `data::BASE`), and the index of each helper by name, in the order they
/// are defined. None of it depends on the program.
pub struct Prefix {
    pub funcs: Vec<Func>,
    pub data: Vec<u8>,
    pub helpers: Vec<(&'static str, u32)>,
}

pub fn runtime_prefix() -> Prefix {
    let prog = TProgram::default();
    let sources = Sources::default();
    let erased = BTreeSet::new();
    let mut cx = Ctx {
        prog: &prog,
        file: &sources,
        erased: &erased,
        steps: false,
        data: Data::default(),
        rt: Rt::default(),
        user: Vec::new(),
        funcs: Vec::new(),
        derived: HashMap::new(),
        queue: Vec::new(),
    };
    runtime::build(&mut cx);
    let rt = &cx.rt;
    let mut helpers = vec![
        ("alloc", rt.alloc),
        ("copy", rt.copy),
        ("cat", rt.cat),
        ("i64_text", rt.i64_text),
        ("str_eq", rt.str_eq),
        ("ct_eq", rt.ct_eq),
        ("enter", rt.enter),
    ];
    let names = ["add", "sub", "mul", "div", "rem"];
    for (i, n) in names.iter().enumerate() {
        helpers.push((n, rt.arith_i64[i]));
    }
    let names32 = ["add32", "sub32", "mul32", "div32", "rem32"];
    for (i, n) in names32.iter().enumerate() {
        helpers.push((n, rt.arith_i32[i]));
    }
    helpers.extend([
        ("neg", rt.neg_i64),
        ("neg32", rt.neg_i32),
        ("index", rt.index),
        ("slice_check", rt.slice_check),
        ("boundary", rt.boundary),
        ("str_slice", rt.str_slice),
        ("join", rt.join),
        ("new_array", rt.new_array),
        ("push_slot", rt.push_slot),
        ("pop_slot", rt.pop_slot),
        ("shift_slot", rt.shift_slot),
        ("byte_index", rt.byte_index),
        ("decreases", rt.decreases),
    ]);
    Prefix {
        funcs: cx
            .funcs
            .into_iter()
            .map(|f| f.expect("every helper is defined"))
            .collect(),
        data: cx.data.bytes,
        helpers,
    }
}

/// The runner script for a module saved as `wasm_name`, itself saved as
/// `runner_name` in the same folder.
pub fn runner(wasm_name: &str, runner_name: &str) -> String {
    RUNNER
        .replace("__HOST__", veri_codegen_js::HOST)
        .replace("__WASM__", wasm_name)
        .replace("__RUNNER__", runner_name)
}

/// Functions made per type on first use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Derived {
    /// `eq(a, b) -> i32`: structural equality.
    Eq,
    /// `clone(a) -> a`: a deep copy.
    Clone,
}

/// Code generation state for the whole module.
pub(crate) struct Ctx<'a> {
    pub prog: &'a TProgram,
    pub file: &'a Sources,
    /// The checks left out (proved).
    pub erased: &'a BTreeSet<Check>,
    /// The program reads `steps` somewhere, so steps are counted.
    pub steps: bool,
    pub data: Data,
    pub rt: Rt,
    /// The wrapper and body of each Veri function (`None` for laws).
    pub user: Vec<Option<(u32, u32)>>,
    /// Defined functions, by index after the imports.
    funcs: Vec<Option<Func>>,
    derived: HashMap<(Derived, Ty), u32>,
    queue: Vec<(Derived, Ty, u32)>,
}

impl Ctx<'_> {
    /// A new function index, defined later.
    pub fn reserve(&mut self) -> u32 {
        self.funcs.push(None);
        host::COUNT + self.funcs.len() as u32 - 1
    }

    pub fn define(&mut self, index: u32, f: Func) {
        self.funcs[(index - host::COUNT) as usize] = Some(f);
    }

    /// The index of the `kind` function for `ty`, made on first use.
    pub fn derived(&mut self, kind: Derived, ty: &Ty) -> u32 {
        if let Some(&i) = self.derived.get(&(kind, ty.clone())) {
            return i;
        }
        let i = self.reserve();
        self.derived.insert((kind, ty.clone()), i);
        self.queue.push((kind, ty.clone(), i));
        i
    }

    /// The source location of a span, as a constant string.
    pub fn loc(&mut self, span: Span) -> i32 {
        let text = self.file.location(span.start);
        self.data.intern(&text) as i32
    }

    /// A constant string.
    pub fn str(&mut self, s: &str) -> i32 {
        self.data.intern(s) as i32
    }

    pub fn keeps(&self, c: Check) -> bool {
        !self.erased.contains(&c)
    }

    fn finish(self, entry: Option<u32>) -> Module {
        let heap = self.data.end();
        let mut exports = vec![("alloc".to_string(), self.rt.alloc)];
        if let Some(e) = entry {
            exports.push(("main".to_string(), e));
        }
        Module {
            imports: host_imports(),
            funcs: self
                .funcs
                .into_iter()
                .map(|f| f.expect("every reserved function is defined"))
                .collect(),
            globals: vec![
                (Val::I32, i64::from(heap)),
                (Val::I32, 0),
                (Val::I64, 0),
                (Val::I32, 0),
                (Val::I32, 0),
            ],
            exports,
            pages: heap / 65536 + 1,
            data: self.data.bytes,
            data_base: data::BASE,
        }
    }
}
