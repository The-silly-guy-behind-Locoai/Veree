//! A tree-walking interpreter over the typed AST. It is the reference
//! semantics for Veri: the C backend must print exactly what it prints.
//!
//! Every runtime check traps: integer overflow, division by zero,
//! out-of-bounds indexing, failed contracts (`requires`, `ensures`,
//! `invariant`, `decreases`, `assert`) and too-deep recursion. A trap stops
//! the program with a [`Trap`] that says what failed and where.

mod collections;
mod control;
mod eval;
mod format;
mod ops;
mod value;

pub use format::format_f64;

use std::io::Write;
use veri_ast::tast::{FnId, TProgram};
use veri_diagnostics::{SourceFile, Span};

/// The most nested calls allowed before the program traps.
pub const MAX_CALL_DEPTH: usize = 10_000;

/// Exit code of a program that trapped.
pub const TRAP_EXIT_CODE: i32 = 101;

/// A runtime error that stopped the program.
#[derive(Debug, Clone, PartialEq)]
pub struct Trap {
    /// The full message, like `runtime error at a.vr:3:9: division by zero`.
    pub message: String,
}

/// Run `main` of a checked program, writing its output to `out`.
pub fn run(prog: &TProgram, file: &SourceFile, out: &mut dyn Write) -> Result<(), Trap> {
    let main = prog.main.expect("run requires a main function");
    run_fn(prog, file, out, main)
}

fn run_fn(prog: &TProgram, file: &SourceFile, out: &mut dyn Write, main: FnId) -> Result<(), Trap> {
    let mut interp = eval::Interp {
        prog,
        file,
        out,
        depth: 0,
    };
    let span = prog.func(main).span;
    let result = interp.call(main, Vec::new(), span);
    let _ = interp.out.flush();
    match result {
        Ok(_) => Ok(()),
        Err(eval::Flow::Trap(message)) => Err(Trap { message }),
        Err(_) => unreachable!("break, continue and return never leave a function"),
    }
}

/// Format a trap message: `runtime error at file:line:col: message`.
pub(crate) fn trap_message(file: &SourceFile, span: Span, msg: &str) -> String {
    format!("runtime error at {}: {msg}", file.location(span.start))
}
