//! One run of an example or a test for `veree test`.

use crate::eval::{Flow, Interp};
use crate::show::show_cut;
use crate::value::Value;
use crate::{Stop, Trap};
use veree_ast::tast::*;
use veree_diagnostics::Sources;

/// How a run went.
pub struct Ran {
    /// The result, if it is a `bool`.
    pub result: Result<Option<bool>, Stop>,
    /// The sides of the comparison that failed.
    pub comparison: Option<(String, String)>,
    /// The calls and loop iterations it took, as `steps` counts them.
    pub steps: u64,
    /// The first lines it printed.
    pub output: Vec<String>,
}

/// The most of what a test printed that is shown.
const OUTPUT_BYTES: usize = 2000;
const OUTPUT_LINES: usize = 20;

/// Keeps the start of what is written, a little more than is shown.
#[derive(Default)]
struct Kept(Vec<u8>);

impl std::io::Write for Kept {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let room = (OUTPUT_BYTES + 4).saturating_sub(self.0.len());
        self.0.extend_from_slice(&bytes[..bytes.len().min(room)]);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The lines of `printed` to show: `...` stands for those left out.
fn shown_lines(printed: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(printed);
    let mut end = text.len().min(OUTPUT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut lines: Vec<String> = text[..end]
        .split_terminator('\n')
        .map(str::to_string)
        .collect();
    if lines.len() > OUTPUT_LINES || end < text.len() {
        lines.truncate(OUTPUT_LINES);
        lines.push("...".to_string());
    }
    lines
}

/// Run `f`, an example or a test, on `args` with at most `steps` calls and
/// loop iterations, keeping the start of what it prints.
pub fn run_case(prog: &TProgram, sources: &Sources, f: FnId, args: Vec<Value>, steps: u64) -> Ran {
    let mut input: &[u8] = b"";
    let mut kept = Kept::default();
    let mut outside = crate::Outside::sandbox();
    let mut x = Interp::new(
        prog,
        sources,
        &mut input,
        &mut kept,
        &mut outside,
        Some(steps),
    );
    x.explain = true;
    let func = prog.func(f);
    let result = match x.call(f, args, func.span) {
        Ok(Value::Bool(b)) => Ok(Some(b)),
        Ok(_) => Ok(None),
        Err(Flow::Trap(message)) => Err(Stop::Trap(Trap { message })),
        Err(Flow::OutOfSteps) => Err(Stop::OutOfSteps),
        Err(Flow::Exit(code)) => Err(Stop::Exit(code)),
        Err(_) => unreachable!("break, continue and return never leave a function"),
    };
    let taken = x.done as u64;
    let mut comparison = x.comparison.take();
    // An example that is a comparison and is false: evaluate its sides
    // again, which gives what they gave before.
    if result == Ok(Some(false))
        && let TExprKind::Compare(_, l, r) = prog.expr(func.body).kind
    {
        let mut sink = std::io::sink();
        let mut outside = crate::Outside::sandbox();
        let mut x = Interp::new(
            prog,
            sources,
            &mut input,
            &mut sink,
            &mut outside,
            Some(steps),
        );
        let mut frame = vec![Value::Unit; func.locals.len()];
        if let (Ok(a), Ok(b)) = (x.eval(&mut frame, l), x.eval(&mut frame, r)) {
            comparison = Some((
                show_cut(prog, &a, &prog.expr(l).ty),
                show_cut(prog, &b, &prog.expr(r).ty),
            ));
        }
    }
    Ran {
        result,
        comparison,
        steps: taken,
        output: shown_lines(&kept.0),
    }
}
