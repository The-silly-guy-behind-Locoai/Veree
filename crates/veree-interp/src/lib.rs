//! A tree-walking interpreter over the typed AST. It is the reference
//! semantics for Veree: the C backend must print exactly what it prints.
//!
//! Every runtime check traps: integer overflow, division by zero,
//! out-of-bounds indexing, failed contracts (`requires`, `ensures`,
//! `invariant`, `decreases`, `assert`) and too-deep recursion. A trap stops
//! the program with a [`Trap`] that says what failed and where.

mod collections;
mod control;
mod eval;
mod explain;
mod explore;
mod format;
mod generate;
mod kinds;
mod net;
mod ops;
mod outside;
mod page;
mod random;
mod sched;
mod show;
mod shrink;
mod system;
mod tasks;
mod testrun;
mod text;
mod value;

pub use format::format_f64;
pub use outside::{Listening, Outside, SecurePort, Tls};
pub use page::drive;

pub use explore::{CHANGES, Ending, Exploration, Limits, Outcome, explore};
pub use random::{CALL_STEPS, Failure, Property, Random, property, random_test};
pub use show::cut;
use std::io::{BufRead, Write};
pub use testrun::{Ran, run_case};
use veree_ast::tast::{FnId, TProgram};
use veree_diagnostics::{Sources, Span};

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
/// `outside` (which keeps the clock readings the run took). Gives the
/// exit code: 0, or what the program passed to `exit`.
pub fn run(
    prog: &TProgram,
    file: &Sources,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    outside: &mut Outside,
) -> Result<i32, Trap> {
    let main = prog.main.expect("run requires a main function");
    match run_fn(prog, file, input, out, outside, main, Vec::new(), None) {
        Ok(_) => Ok(0),
        Err(Stop::Exit(code)) => Ok(code),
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
    /// The program called `exit` with this code.
    Exit(i32),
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
    let mut outside = Outside::sandbox();
    run_fn(
        prog,
        file,
        input,
        out,
        &mut outside,
        main,
        Vec::new(),
        Some(steps),
    )
    .map(|_| ())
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
    match run_fn(
        prog,
        file,
        &mut input,
        out,
        &mut outside,
        f,
        Vec::new(),
        Some(steps),
    )? {
        value::Value::Bool(b) => Ok(Some(b)),
        _ => Ok(None),
    }
}

/// Run `f`, a function from `Str` values to a `Str` (a code macro), on
/// `args` with at most `steps` calls and loop iterations. It reads no
/// input and its output is dropped.
pub fn run_text(
    prog: &TProgram,
    file: &Sources,
    f: FnId,
    args: &[String],
    steps: u64,
) -> Result<String, Stop> {
    let args: Vec<Code> = args.iter().map(|a| Code::Text(a.clone())).collect();
    match run_macro(prog, file, f, &args, steps)? {
        Code::Text(s) => Ok(s),
        Code::Tree(_) => unreachable!("a code macro that gives text"),
    }
}

/// Code as a code macro takes and gives it: source text (`Str`) or a
/// tree (`Syntax`).
#[derive(Clone, Debug, PartialEq)]
pub enum Code {
    Text(String),
    Tree(veree_ast::syntax::Tree),
}

/// Run function `f` on code, at most `steps` calls and loop iterations.
pub fn run_macro(
    prog: &TProgram,
    file: &Sources,
    f: FnId,
    args: &[Code],
    steps: u64,
) -> Result<Code, Stop> {
    let mut input: &[u8] = b"";
    let mut out = std::io::sink();
    let mut outside = Outside::test();
    let args = args
        .iter()
        .map(|a| match a {
            Code::Text(s) => value::Value::Str(s.as_str().into()),
            Code::Tree(t) => value::tree_value(t),
        })
        .collect();
    let got = run_fn(
        prog,
        file,
        &mut input,
        &mut out,
        &mut outside,
        f,
        args,
        Some(steps),
    )?;
    Ok(match got {
        value::Value::Str(s) => Code::Text(s.to_string()),
        tree => Code::Tree(value::value_tree(&tree)),
    })
}

#[allow(clippy::too_many_arguments)]
fn run_fn(
    prog: &TProgram,
    file: &Sources,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    outside: &mut Outside,
    main: FnId,
    args: Vec<value::Value>,
    steps: Option<u64>,
) -> Result<value::Value, Stop> {
    let mut interp = eval::Interp::new(prog, file, input, out, outside, steps);
    let span = prog.func(main).span;
    let result = interp.call(main, args, span);
    let _ = interp.out.flush();
    match result {
        Ok(v) => Ok(v),
        Err(eval::Flow::Trap(message)) => Err(Stop::Trap(Trap { message })),
        Err(eval::Flow::OutOfSteps) => Err(Stop::OutOfSteps),
        Err(eval::Flow::Exit(code)) => Err(Stop::Exit(code)),
        Err(eval::Flow::Yield) => unreachable!("only the explorer stops tasks"),
        Err(_) => unreachable!("break, continue and return never leave a function"),
    }
}

/// Format a trap message: `runtime error at file:line:col: message`.
pub(crate) fn trap_message(file: &Sources, span: Span, msg: &str) -> String {
    format!("runtime error at {}: {msg}", file.location(span.start))
}
