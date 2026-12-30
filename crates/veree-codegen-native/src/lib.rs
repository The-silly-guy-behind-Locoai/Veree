//! Native code generation: AArch64 and x86-64 machine code, for macOS
//! and Linux.
//!
//! The program is first compiled by the WebAssembly backend; this crate
//! then compiles that module ahead of time into assembly (func.rs, with
//! the instructions of arm.rs or x86.rs), so the native program computes
//! exactly what the WebAssembly one does, which the differential test
//! holds to the interpreter. The
//! assembly is linked with a small C host (host.c, on top of the C
//! backend's runtime) that owns linear memory and provides the module's
//! imports: output, input, traps, float formatting and the functions on
//! text from outside.

mod arm;
mod asm;
mod decode;
mod func;
mod isa;
mod llvm;
mod num;
mod stack;
mod x86;

use asm::Asm;
pub use asm::Os;
use func::{ModuleInfo, fn_label};
pub use isa::Arch;
pub use stack::over_limit;
use std::collections::BTreeSet;
use veree_ast::tast::{Check, TProgram};
use veree_diagnostics::Sources;

/// The C host proper (host.c), which [`host`] puts after the C runtime.
pub const HOST: &str = include_str!("host.c");

/// The C host for a program's assembly: the C runtime, then host.c.
pub fn host() -> String {
    format!(
        "{}{}{}{HOST}",
        veree_codegen_c::RUNTIME,
        veree_codegen_c::RUNTIME_TEXT,
        veree_codegen_c::RUNTIME_OUTSIDE
    )
}

/// The assembly of a checked program that has a `main`, for `arch` and
/// `os`, leaving out the runtime checks in `proved` where that has no
/// visible effect.
pub fn generate_proved(
    prog: &TProgram,
    file: &Sources,
    proved: &BTreeSet<Check>,
    arch: Arch,
    os: Os,
) -> String {
    generate_with(arch.isa(), prog, file, proved, os)
}

/// The program as LLVM's intermediate language, for clang to optimize and
/// compile for this machine, with the same host as [`generate_proved`].
pub fn generate_llvm(prog: &TProgram, file: &Sources, proved: &BTreeSet<Check>, os: Os) -> String {
    generate_with(&llvm::Llvm, prog, file, proved, os)
}

fn generate_with(
    isa: &dyn isa::Isa,
    prog: &TProgram,
    file: &Sources,
    proved: &BTreeSet<Check>,
    os: Os,
) -> String {
    let module = veree_codegen_wasm::module(prog, file, proved);
    let mut a = Asm::new(os);
    let info = ModuleInfo {
        imports: module
            .imports
            .iter()
            .map(|i| (format!("veree_host_{}", i.name), i.sig.clone()))
            .collect(),
        sigs: module.funcs.iter().map(|f| &f.sig).collect(),
    };
    let first = module.imports.len() as u32;
    isa.header(&mut a);
    for (name, sig) in &info.imports {
        isa.declare(&mut a, name, &sig.params, sig.results.first().copied());
    }
    for (i, f) in module.funcs.iter().enumerate() {
        let code = decode::decode(&f.code.bytes);
        func::translate(
            &mut a,
            isa,
            &info,
            first + i as u32,
            &f.sig,
            &f.locals,
            &code,
        );
    }
    let export = |name: &str| {
        module
            .exports
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, i)| *i)
    };
    for (name, export_name, with_arg) in [
        ("veree_enter_main", "main", false),
        ("veree_enter_alloc", "alloc", true),
    ] {
        if let Some(index) = export(export_name) {
            let label = fn_label(&a, index);
            isa.entry(&mut a, name, &label, with_arg);
        }
    }
    isa.data(&mut a, &module);
    a.text
}

/// The module's data, initial globals and memory size, for the host.
pub(crate) fn data(a: &mut Asm, m: &veree_codegen_wasm::encode::Module) {
    a.ins(".data");
    let global = |a: &mut Asm, name: &str, align: u32| {
        let sym = a.sym(name);
        a.ins(&format!(".globl {sym}"));
        a.ins(&format!(".p2align {align}"));
        a.label(&sym);
    };
    global(a, "veree_data", 3);
    a.bytes(&m.data);
    global(a, "veree_data_len", 2);
    a.ins(&format!(".long {}", m.data.len()));
    global(a, "veree_data_base", 2);
    a.ins(&format!(".long {}", m.data_base));
    global(a, "veree_pages", 2);
    a.ins(&format!(".long {}", m.pages));
    global(a, "veree_global_count", 2);
    a.ins(&format!(".long {}", m.globals.len()));
    global(a, "veree_globals_init", 3);
    for (_, init) in &m.globals {
        a.ins(&format!(".quad {init}"));
    }
}
