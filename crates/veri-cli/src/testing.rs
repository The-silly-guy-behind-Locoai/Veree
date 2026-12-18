//! Running a program's examples and `test` blocks for `veri test`. Each
//! runs in the interpreter with a step budget and its output thrown away.
//! An example fails when it is false or traps; a trap inside the function
//! it calls (a broken `ensures`, say) shows that the spec and the example
//! disagree. A test fails when it traps (a false `assert`, say).

use veri_ast::tast::TProgram;
use veri_diagnostics::Sources;
use veri_interp::Stop;

/// The most calls and loop iterations one example or test may take.
const TEST_STEPS: u64 = 1_000_000;

/// The report lines, how many failed, and how many ran.
pub fn run_tests(prog: &TProgram, sources: &Sources) -> (String, usize, usize) {
    let mut out = String::new();
    let mut failed = 0;
    let mut ran = 0;
    let mut runs: Vec<(String, veri_ast::tast::FnId, bool)> = prog
        .examples
        .iter()
        .map(|e| {
            (
                format!("example {}: `{}`", e.function, e.text),
                e.func,
                true,
            )
        })
        .collect();
    runs.extend(
        prog.tests
            .iter()
            .map(|t| (format!("test {:?}", t.name), t.func, false)),
    );
    for (label, f, example) in runs {
        ran += 1;
        let result = veri_interp::run_nullary(prog, sources, &mut std::io::sink(), f, TEST_STEPS);
        let verdict = match result {
            Ok(Some(false)) if example => "FAILED: it is false".to_string(),
            Ok(_) => "ok".to_string(),
            Err(Stop::Trap(t)) => format!("FAILED: {}", t.message),
            Err(Stop::OutOfSteps) => "FAILED: did not finish".to_string(),
        };
        if verdict != "ok" {
            failed += 1;
        }
        out += &format!("{label} {verdict}\n");
    }
    (out, failed, ran)
}
