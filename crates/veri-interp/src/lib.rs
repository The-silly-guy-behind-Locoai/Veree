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
mod explore;
mod format;
mod ops;
mod outside;
mod props;
mod sched;
mod tasks;
mod text;
mod value;

pub use format::format_f64;
pub use outside::Outside;

pub use explore::{CHANGES, Ending, Exploration, Limits, Outcome, explore};
pub use props::{Property, property};
use std::io::{BufRead, Write};
use veri_ast::tast::{FnId, TProgram};
use veri_diagnostics::{Sources, Span};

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

/// Run `main` of a checked program, reading lines from `input`, writing
/// its output to `out`, and taking random numbers and the time from
/// `outside` (which keeps the clock readings the run took).
pub fn run(
    prog: &TProgram,
    file: &Sources,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    outside: &mut Outside,
) -> Result<(), Trap> {
    let main = prog.main.expect("run requires a main function");
    match run_fn(prog, file, input, out, outside, main, None) {
        Ok(_) => Ok(()),
        Err(Stop::Trap(t)) => Err(t),
        Err(Stop::OutOfSteps) => unreachable!("an unlimited run has steps left"),
    }
}

/// Why a limited run stopped early.
#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    Trap(Trap),
    /// More than the allowed calls and loop iterations.
    OutOfSteps,
}

/// Run `main` with at most `steps` calls and loop iterations, for running
/// programs that may not end (such as replays of counterexamples).
pub fn run_limited(
    prog: &TProgram,
    file: &Sources,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    steps: u64,
) -> Result<(), Stop> {
    let main = prog.main.expect("run requires a main function");
    let mut outside = Outside::test();
    run_fn(prog, file, input, out, &mut outside, main, Some(steps)).map(|_| ())
}

/// Run `f`, a function without parameters (an example or a test), with at
/// most `steps` calls and loop iterations. Returns its result if it is a
/// `bool`.
pub fn run_nullary(
    prog: &TProgram,
    file: &Sources,
    out: &mut dyn Write,
    f: FnId,
    steps: u64,
) -> Result<Option<bool>, Stop> {
    let mut input: &[u8] = b"";
    let mut outside = Outside::test();
    match run_fn(prog, file, &mut input, out, &mut outside, f, Some(steps))? {
        value::Value::Bool(b) => Ok(Some(b)),
        _ => Ok(None),
    }
}

fn run_fn(
    prog: &TProgram,
    file: &Sources,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    outside: &mut Outside,
    main: FnId,
    steps: Option<u64>,
) -> Result<value::Value, Stop> {
    let mut interp = eval::Interp::new(prog, file, input, out, outside, steps);
    let span = prog.func(main).span;
    let result = interp.call(main, Vec::new(), span);
    let _ = interp.out.flush();
    match result {
        Ok(v) => Ok(v),
        Err(eval::Flow::Trap(message)) => Err(Stop::Trap(Trap { message })),
        Err(eval::Flow::OutOfSteps) => Err(Stop::OutOfSteps),
        Err(eval::Flow::Yield) => unreachable!("only the explorer stops tasks"),
        Err(_) => unreachable!("break, continue and return never leave a function"),
    }
}

/// Format a trap message: `runtime error at file:line:col: message`.
pub(crate) fn trap_message(file: &Sources, span: Span, msg: &str) -> String {
    format!("runtime error at {}: {msg}", file.location(span.start))
}
