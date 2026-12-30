//! Running a file's examples, `test` blocks and property tests for `veree
//! test`. Each runs in the interpreter with a step budget and its output
//! thrown away. An example fails when it is false or traps; a trap inside
//! the function it calls (a broken `ensures`, say) shows that the spec and
//! the example disagree. A test fails when it traps (a false `assert`,
//! say). Each function with an `ensures` is called with generated
//! arguments its `requires` accepts; a call that traps fails. Only the
//! file given is tested, not the modules it uses.

use veree_ast::tast::{FnId, TProgram};
use veree_diagnostics::{Sources, quoted};
use veree_interp::{CALL_STEPS, Property, Stop};

/// The most calls and loop iterations one example or test may take.
const TEST_STEPS: u64 = 1_000_000;

/// Generated calls per function.
const PROPERTY_CALLS: usize = 100;

/// The report lines, how many failed, and how many ran.
pub fn run_tests(prog: &TProgram, sources: &Sources) -> (String, usize, usize) {
    let mut out = String::new();
    let mut failed = 0;
    let mut ran = 0;
    let main_file = sources.files[0].end();
    let here = |f: FnId| prog.func(f).span.start < main_file;
    let examples = prog.examples.iter().filter(|e| here(e.func));
    let mut runs: Vec<(String, FnId, bool)> = examples
        .map(|e| {
            (
                format!("example {}: `{}`", e.function, e.text),
                e.func,
                true,
            )
        })
        .collect();
    let tests = prog.tests.iter().filter(|t| here(t.func));
    runs.extend(tests.map(|t| (format!("test {}", quoted(&t.name)), t.func, false)));
    for (label, f, example) in runs {
        ran += 1;
        let result = veree_interp::run_nullary(prog, sources, &mut std::io::sink(), f, TEST_STEPS);
        let verdict = match result {
            Ok(Some(false)) if example => "FAILED: it is false".to_string(),
            Ok(_) => "ok".to_string(),
            Err(Stop::Trap(t)) => format!("FAILED: {}", t.message),
            Err(Stop::OutOfSteps) => "FAILED: did not finish".to_string(),
            Err(Stop::Exit(code)) => format!("FAILED: ended the program with exit code {code}"),
        };
        if verdict != "ok" {
            failed += 1;
        }
        out += &format!("{label} {verdict}\n");
    }
    let skipped = prog.not_compiled();
    for (i, f) in prog.fns.iter().enumerate() {
        let id = FnId(i as u32);
        if f.ensures.is_empty() || skipped.contains(&i) || !here(id) {
            continue;
        }
        let verdict = match veree_interp::property(prog, sources, id, PROPERTY_CALLS) {
            Property::Passed {
                tried,
                rejected,
                long,
            } => {
                let mut said = format!("ok ({} calls", tried - rejected - long);
                if rejected > 0 {
                    said += &format!("; `requires` turned away {rejected}");
                }
                if long > 0 {
                    said += &format!("; {long} not finished in {CALL_STEPS} steps");
                }
                said + ")"
            }
            Property::Failed { call, message } => format!("FAILED: `{call}`: {message}"),
            Property::Skipped(why) => {
                out += &format!("property {}: skipped: {why}\n", f.name);
                continue;
            }
        };
        ran += 1;
        if verdict.starts_with("FAILED") {
            failed += 1;
        }
        out += &format!("property {}: {verdict}\n", f.name);
    }
    (out, failed, ran)
}
