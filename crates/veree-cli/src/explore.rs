//! `veree check --explore`: run the program's tasks in many orders and
//! report one whose outcome differs from the default order's.

use crate::{EXIT_ERRORS, INTERP_STACK, Outcome, program};
use veree_diagnostics::SourceFile;
use veree_interp::{CHANGES, Ending, Limits};

/// The limits `veree check --explore` uses unless told otherwise.
pub const DEFAULT_LIMITS: Limits = Limits {
    tasks: 3,
    steps: 50,
};

pub fn explore(file: &SourceFile, limits: Limits) -> Outcome {
    let (prog, sources) = match program(file) {
        Ok(p) => p,
        Err(outcome) => return outcome,
    };
    let result = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(INTERP_STACK)
            .spawn_scoped(s, || veree_interp::explore(&prog, &sources, b"", limits))
            .expect("can start the interpreter thread")
            .join()
    });
    let Ok(found) = result else {
        return Outcome {
            stderr: "internal error: the interpreter crashed\n".into(),
            code: EXIT_ERRORS,
            ..Outcome::default()
        };
    };
    let tasks = match found.tasks {
        1 => "1 task".to_string(),
        n => format!("{n} tasks"),
    };
    let mut out = format!(
        "explored {} order{} of {tasks} (up to {CHANGES} changes from the default order, among the first {} tasks and {} steps)\n",
        found.orders,
        if found.orders == 1 { "" } else { "s" },
        limits.tasks,
        limits.steps,
    );
    if found.stopped {
        out += "stopped at the limit of orders; there may be more\n";
    }
    let Some((steps, other)) = found.found else {
        out += "every order gives the same result\n";
        return Outcome::ok(out);
    };
    out += "the result depends on the order of the tasks' steps\n";
    out += &format!("default order: {}", describe(&found.default));
    out += &format!("this order: {}", describe(&other));
    out += "the order:\n";
    for s in steps {
        out += &format!("    {s}\n");
    }
    Outcome {
        stdout: out,
        code: 1,
        ..Outcome::default()
    }
}

/// What an order printed and how it ended.
fn describe(o: &veree_interp::Outcome) -> String {
    let mut s = if o.output.is_empty() {
        "prints nothing\n".to_string()
    } else {
        let lines: String = o.output.lines().map(|l| format!("    {l}\n")).collect();
        format!("prints\n{lines}")
    };
    match &o.ending {
        Ending::Finished => {}
        Ending::Trap(message) => s += &format!("  then stops: {message}\n"),
        Ending::Deadlock(waits) => {
            s += "  then every task waits (a deadlock):\n";
            for w in waits {
                s += &format!("    {w}\n");
            }
        }
        Ending::TooLong => s += "  then runs too long to follow\n",
    }
    s
}
