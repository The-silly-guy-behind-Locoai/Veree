//! Running a file's examples, `test` blocks and property tests for `veree
//! test`. Each runs in the interpreter with a step budget and its output
//! thrown away. An example fails when it is false or traps; a trap inside
//! the function it calls (a broken `ensures`, say) shows that the spec and
//! the example disagree. A test fails when it traps (a false `assert`,
//! say). Each function with an `ensures` is called with generated
//! arguments its `requires` accepts; a call that traps fails. Only the
//! file given is tested, not the modules it uses.

use crate::test_options::TestOptions;
use veree_ast::tast::{FnId, TProgram};
use veree_diagnostics::{Sources, quoted, str_literal};
use veree_interp::{CALL_STEPS, Property, Stop};

/// The most calls and loop iterations one example or test may take.
const TEST_STEPS: u64 = 1_000_000;

/// Generated calls per function.
const PROPERTY_CALLS: usize = 100;

/// Something `veree test` can run.
pub(crate) enum Case {
    Example(FnId),
    Test(FnId),
    /// A test with `@skip`, and why.
    Skipped(String),
    Property(FnId),
    /// A call saved in `tests/found/`: what to run it with.
    Saved(String),
}

/// A case with the name it is shown and chosen by.
pub(crate) struct Item {
    pub label: String,
    pub case: Case,
    /// The `@tag`s of a test.
    pub tags: Vec<String>,
}

impl Item {
    pub(crate) fn new(label: String, case: Case) -> Item {
        Item {
            label,
            case,
            tags: Vec::new(),
        }
    }
}

/// What running the chosen cases gave.
#[derive(Default)]
pub(crate) struct Report {
    pub out: String,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    /// The steps each case took, with its name, in the order run.
    pub steps: Vec<(u64, String)>,
}

impl Report {
    fn count(&mut self, ok: bool) {
        if ok {
            self.passed += 1;
        } else {
            self.failed += 1;
        }
    }

    /// One line `LABEL VERDICT`.
    pub(crate) fn line(&mut self, label: &str, verdict: &str, ok: bool) {
        self.out += &format!("{label} {verdict}\n");
        self.count(ok);
    }
}

/// The examples, tests and properties of the main file, in the order they
/// run.
pub(crate) fn items(prog: &TProgram, sources: &Sources) -> Vec<Item> {
    let main_file = sources.files[0].end();
    let here = |f: FnId| prog.func(f).span.start < main_file;
    let mut items = Vec::new();
    for e in prog.examples.iter().filter(|e| here(e.func)) {
        let label = format!("example {}: `{}`", e.function, e.text);
        items.push(Item::new(label, Case::Example(e.func)));
    }
    for t in prog.tests.iter().filter(|t| here(t.func)) {
        let case = match &t.skip {
            Some(why) => Case::Skipped(why.clone()),
            None => Case::Test(t.func),
        };
        items.push(Item {
            label: format!("test {}", quoted(&t.name)),
            case,
            tags: t.tags.clone(),
        });
    }
    let skipped = prog.not_compiled();
    for (i, f) in prog.fns.iter().enumerate() {
        let id = FnId(i as u32);
        if f.ensures.is_empty() || skipped.contains(&i) || !here(id) {
            continue;
        }
        items.push(Item::new(
            format!("property {}", f.name),
            Case::Property(id),
        ));
    }
    items
}

/// Run an example, a test or a property and add its lines to `report`.
pub(crate) fn run_item(
    prog: &TProgram,
    sources: &Sources,
    item: &Item,
    _options: &TestOptions,
    report: &mut Report,
) {
    let label = &item.label;
    match item.case {
        Case::Example(f) => run_one(prog, sources, f, label, true, report),
        Case::Test(f) => run_one(prog, sources, f, label, false, report),
        Case::Skipped(ref why) => {
            report.skipped += 1;
            report.out += &format!("{label} skipped: {}\n", str_literal(why));
        }
        Case::Property(f) => run_property(prog, sources, f, label, report),
        Case::Saved(_) => unreachable!("saved calls are replayed by the caller"),
    }
}

fn run_one(
    prog: &TProgram,
    sources: &Sources,
    f: FnId,
    label: &str,
    example: bool,
    report: &mut Report,
) {
    let done = veree_interp::run_case(prog, sources, f, Vec::new(), TEST_STEPS);
    let verdict = match done.result {
        Ok(Some(false)) if example => "FAILED: it is false".to_string(),
        Ok(_) => "ok".to_string(),
        Err(stop) => failure(&stop),
    };
    report.line(label, &verdict, verdict == "ok");
    if let Some((left, right)) = done.comparison {
        report.out += &format!("    left: {left}\n    right: {right}\n");
    }
    report.steps.push((done.steps, label.to_string()));
}

/// The verdict of a run that stopped.
fn failure(stop: &Stop) -> String {
    match stop {
        Stop::Trap(t) => format!("FAILED: {}", t.message),
        Stop::OutOfSteps => "FAILED: did not finish".to_string(),
        Stop::Exit(code) => format!("FAILED: ended the program with exit code {code}"),
    }
}

fn run_property(prog: &TProgram, sources: &Sources, f: FnId, label: &str, report: &mut Report) {
    let mut steps = 0;
    match veree_interp::property(prog, sources, f, PROPERTY_CALLS, &mut steps) {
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
            report.line(&format!("{label}:"), &(said + ")"), true);
        }
        Property::Failed { call, message } => {
            report.line(
                &format!("{label}:"),
                &format!("FAILED: `{call}`: {message}"),
                false,
            );
        }
        Property::Skipped(why) => {
            report.out += &format!("{label}: skipped: {why}\n");
            return;
        }
    }
    report.steps.push((steps, label.to_string()));
}
