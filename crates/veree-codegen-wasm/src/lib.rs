//! WebAssembly code generation from the typed AST.
//!
//! The output is a `.wasm` module and a small Node.js runner (`.mjs`) that
//! hosts it. The module does the computing; it imports from the runner
//! only output, input, traps, float formatting and the functions on text
//! from outside (runner.mjs). Values are laid out as layout.rs describes.
//!
//! Like the C backend, every Veree function becomes two functions: a body,
//! and a wrapper that counts call depth, checks `requires`, saves
//! `old(...)` values, calls the body and checks `ensures`. Evaluation order
//! is the interpreter's left-to-right order, and every trap prints the
//! interpreter's message.

mod bits;
mod calls;
mod data;
mod derived;
pub mod encode;
mod exprs;
mod func;
mod layout;
mod moving;
mod places;
mod regions;
mod runtime;
mod stmts;
mod tasks;
mod text;
mod values;
pub mod wasi;

use data::Data;
use encode::{Func, Import, Module, Sig, Val};
pub use regions::Collect;
use runtime::Rt;
use std::collections::{BTreeSet, HashMap};
use veree_ast::tast::*;
use veree_diagnostics::{Sources, Span};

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
    pub const EXCHANGE_TLS: u32 = 19;
    pub const OPEN_PORT: u32 = 20;
    pub const NEXT_REQUEST: u32 = 21;
    pub const READ_REQUEST: u32 = 22;
    pub const SEND_REPLY: u32 = 23;
    pub const OPEN_PORT_TLS: u32 = 24;
    pub const TABLE_KEY: u32 = 25;
    pub const COUNT: u32 = 26;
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
    /// 1 while no memory may be given back (regions.rs).
    pub const PINNED: u32 = 5;
}

fn host_imports() -> Vec<Import> {
    use Val::*;
    let f = |name, params: &[Val], results: &[Val]| Import {
        module: "veree",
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
        // The network: a Result, as `read_file` gives (`read_request`
        // gives text).
        f("exchange", &[I32, I32], &[I32]),
        f("exchange_tls", &[I32, I32], &[I32]),
        f("open_port", &[I32], &[I32]),
        f("next_request", &[I64], &[I32]),
        f("read_request", &[I64], &[I32]),
        f("send_reply", &[I64, I32], &[I32]),
        f("open_port_tls", &[I32, I32, I32], &[I32]),
        f("table_key", &[], &[I64]),
    ]
}

/// Generate a WebAssembly module from a checked program that has a `main`.
pub fn generate(prog: &TProgram, file: &Sources) -> Vec<u8> {
    generate_proved(prog, file, &BTreeSet::new())
}

/// Like [`generate`], leaving out the runtime checks in `proved` (which
/// `veree prove` showed can never fail) wherever that has no visible effect.
pub fn generate_proved(prog: &TProgram, file: &Sources, proved: &BTreeSet<Check>) -> Vec<u8> {
    module(prog, file, proved).encode()
}

/// The module [`generate_proved`] encodes, for a backend that translates
/// it further (the native backend compiles it to machine code). Host
/// imports are in module "veree", in the order of [`host_imports`]; exports
/// are `alloc` and, with a `main`, `main`.
pub fn module(prog: &TProgram, file: &Sources, proved: &BTreeSet<Check>) -> Module {
    module_with(prog, file, proved, Collect::new(prog))
}

/// Like [`module`], giving memory back as `collect` says: tests do so at
/// every chance, and write over it.
pub fn module_with(
    prog: &TProgram,
    file: &Sources,
    proved: &BTreeSet<Check>,
    collect: Collect,
) -> Module {
    let erased = veree_ast::erase::erasable(prog, proved);
    let mut cx = Ctx::new(prog, file, &erased, collect);
    runtime::build(&mut cx);
    cx.compile();
    let entry = prog.main.map(|main| cx.entry(main, None));
    cx.finish(entry)
}

/// Like [`module_with`], as a module that makes the system calls of WASI
/// itself (wasi.rs). `helper` is the checked module std/wasi_host.vr.
pub fn module_wasi(
    prog: &TProgram,
    file: &Sources,
    proved: &BTreeSet<Check>,
    collect: Collect,
    helper: (&TProgram, &Sources),
) -> Module {
    let start = wasi_prefix(helper, collect);
    let erased = veree_ast::erase::erasable(prog, proved);
    let mut cx = Ctx::new(prog, file, &erased, collect);
    cx.funcs = start.funcs;
    cx.data = start.data;
    cx.rt = start.rt;
    cx.compile();
    let entry = prog
        .main
        .map(|main| cx.entry(main, Some(start.layer.start)));
    let mut m = cx.finish(entry);
    m.exports.retain(|(name, _)| name == "main");
    for (name, _) in &mut m.exports {
        *name = "_start".into();
    }
    wasi::link(&mut m, &start.layer);
    m
}

/// What a module for WASI starts with: the runtime, the compiled host
/// module and the layer over the system.
struct WasiPrefix {
    funcs: Vec<Option<Func>>,
    data: Data,
    rt: Rt,
    layer: wasi::Layer,
}

/// What a module for WASI starts with, for a code generator that writes
/// the rest itself, like [`runtime_prefix`], which it starts with.
pub fn host_prefix(helper: (&TProgram, &Sources)) -> (Prefix, wasi::Layer) {
    let start = wasi_prefix(helper, Collect::new(helper.0));
    (prefix(start.funcs, start.data, &start.rt), start.layer)
}

/// The host module is the same in every program: it writes over what it
/// gives back also where the program has no secrets.
fn wasi_prefix(helper: (&TProgram, &Sources), collect: Collect) -> WasiPrefix {
    let collect = Collect {
        fill: Some(collect.fill.unwrap_or(0)),
        ..collect
    };
    let erased = BTreeSet::new();
    let mut cx = Ctx::new(helper.0, helper.1, &erased, collect);
    runtime::build(&mut cx);
    cx.compile();
    let layer = wasi::build(&mut cx);
    WasiPrefix {
        funcs: cx.funcs,
        data: cx.data,
        rt: cx.rt,
        layer,
    }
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
    let mut cx = Ctx::new(&prog, &sources, &erased, Collect::new(&prog));
    runtime::build(&mut cx);
    prefix(cx.funcs, cx.data, &cx.rt)
}

fn prefix(funcs: Vec<Option<Func>>, data: Data, rt: &Rt) -> Prefix {
    let defined = |f: Option<Func>| f.expect("every function is defined");
    Prefix {
        funcs: funcs.into_iter().map(defined).collect(),
        data: data.bytes,
        helpers: rt.helpers(),
    }
}

/// The runner script for a module saved as `wasm_name`, itself saved as
/// `runner_name` in the same folder.
pub fn runner(wasm_name: &str, runner_name: &str) -> String {
    RUNNER
        .replace("__HOST__", veree_codegen_js::HOST)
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
    /// What is live of a value, moving it, and overwriting what is not
    /// (moving.rs).
    Size,
    Move,
    Wipe,
}

/// Code generation state for the whole module.
pub(crate) struct Ctx<'a> {
    pub prog: &'a TProgram,
    pub file: &'a Sources,
    /// The checks left out (proved).
    pub erased: &'a BTreeSet<Check>,
    /// The program reads `steps` somewhere, so steps are counted.
    pub steps: bool,
    pub collect: Collect,
    pub regions: regions::Regions,
    pub data: Data,
    pub rt: Rt,
    /// The wrapper and body of each Veree function (`None` for laws).
    pub user: Vec<Option<(u32, u32)>>,
    /// Defined functions, by index after the imports.
    funcs: Vec<Option<Func>>,
    derived: HashMap<(Derived, Ty), u32>,
    queue: Vec<(Derived, Ty, u32)>,
}

impl<'a> Ctx<'a> {
    fn new(
        prog: &'a TProgram,
        file: &'a Sources,
        erased: &'a BTreeSet<Check>,
        collect: Collect,
    ) -> Ctx<'a> {
        let mut steps = prog.exprs.iter().map(|e| &e.kind);
        Ctx {
            prog,
            file,
            erased,
            steps: steps.any(|k| matches!(k, TExprKind::Steps)),
            collect,
            regions: regions::Regions::new(prog),
            data: Data::default(),
            rt: Rt::default(),
            user: vec![None; prog.fns.len()],
            funcs: Vec::new(),
            derived: HashMap::new(),
            queue: Vec::new(),
        }
    }

    /// Every function of the program, and the ones made per type.
    fn compile(&mut self) {
        let laws: Vec<usize> = self.prog.not_compiled();
        for i in (0..self.prog.fns.len()).filter(|i| !laws.contains(i)) {
            self.user[i] = Some((self.reserve(), self.reserve()));
        }
        for i in 0..self.prog.fns.len() {
            if let Some((wrapper, body)) = self.user[i] {
                let id = FnId(i as u32);
                let f = calls::body_fn(self, id);
                self.define(body, f);
                let f = calls::wrapper_fn(self, id);
                self.define(wrapper, f);
            }
        }
        while let Some((kind, ty, index)) = self.queue.pop() {
            let f = derived::build(self, kind, &ty);
            self.define(index, f);
        }
    }

    /// The function a program starts with: `before`, then `main`.
    fn entry(&mut self, main: FnId, before: Option<u32>) -> u32 {
        let index = self.reserve();
        let f = calls::entry_fn(self, main, before);
        self.define(index, f);
        index
    }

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
            wrappers: self.user.iter().map(|u| u.map(|(w, _)| w)).collect(),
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
                (Val::I32, 0),
            ],
            exports,
            pages: heap / 65536 + 1,
            data: self.data.bytes,
            data_base: data::BASE,
        }
    }
}
