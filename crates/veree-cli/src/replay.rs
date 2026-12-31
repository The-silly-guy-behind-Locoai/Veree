//! Running a counterexample: the program with its `main` replaced by the
//! failing call, under the interpreter with a step budget. A replay that
//! traps confirms the counterexample; `veree prove --save` keeps confirmed
//! calls in `tests/found/`, and `veree test` runs them again.

use crate::{INTERP_STACK, frontend_with};
use veree_diagnostics::SourceFile;

/// Calls and loop iterations a replay may take.
const REPLAY_STEPS: u64 = 1_000_000;

/// What running a call did.
#[derive(Debug, Clone, PartialEq)]
pub enum Replay {
    /// It trapped, with this message (without the location).
    Traps(String),
    /// It returned normally.
    Runs,
    /// It did not finish within the step budget.
    TooLong,
    /// The program with the call does not check (the call is stale).
    Stale,
}

/// Run `call` in the program `file`. Its last line is the call; lines
/// before it set up variables to lend with `&mut`.
pub fn replay(file: &SourceFile, call: &str) -> Replay {
    let (setup, last) = call.rsplit_once('\n').unwrap_or(("", call));
    let body: String = setup
        .lines()
        .map(|l| format!("{l}\n    "))
        .chain([format!("let found = {last}")])
        .collect();
    let Some(text) = with_main(&file.text, &body) else {
        return Replay::Stale;
    };
    let Ok(text) = veree_fmt::format_source(&text) else {
        return Replay::Stale;
    };
    let mut replayed = SourceFile::new(file.name.clone(), text);
    if let Some(path) = &file.path {
        replayed = replayed.at(path);
    }
    let Ok((mut prog, sources, _)) = frontend_with(&replayed, false) else {
        return Replay::Stale;
    };
    crate::trust_used(&mut prog, &sources);
    // A call that reaches C cannot be run here, so it shows nothing.
    if veree_ast::reach::first_extern(&prog, prog.main.as_slice()).is_some() {
        return Replay::Stale;
    }
    let mut sink = std::io::sink();
    let result = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(INTERP_STACK)
            .spawn_scoped(s, || {
                veree_interp::run_limited(
                    &prog,
                    &sources,
                    &mut std::io::empty(),
                    &mut sink,
                    REPLAY_STEPS,
                )
            })
            .expect("can start the interpreter thread")
            .join()
    });
    match result {
        Ok(Ok(())) | Ok(Err(veree_interp::Stop::Exit(_))) => Replay::Runs,
        Ok(Err(veree_interp::Stop::Trap(t))) => Replay::Traps(without_location(&t.message)),
        Ok(Err(veree_interp::Stop::OutOfSteps)) | Err(_) => Replay::TooLong,
    }
}

/// A call on one line, for messages: `var n = 5; bump(&mut n)`.
pub fn one_line(call: &str) -> String {
    call.lines().collect::<Vec<_>>().join("; ")
}

/// `runtime error at a.vr:3:9: division by zero` → `division by zero`.
fn without_location(message: &str) -> String {
    let rest = message.strip_prefix("runtime error at ").unwrap_or(message);
    match rest.split_once(": ") {
        Some((_, msg)) => msg.to_string(),
        None => rest.to_string(),
    }
}

/// The source with the top-level `fn main` replaced by one whose body is
/// `body`. The file is formatted, so `main` starts a line and ends where
/// the next unindented line begins.
fn with_main(text: &str, body: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|l| l.starts_with("fn main("))?;
    let end = (start + 1..lines.len())
        .find(|&i| !lines[i].is_empty() && !lines[i].starts_with(' '))
        .unwrap_or(lines.len());
    let mut out: Vec<String> = lines[..start].iter().map(|l| l.to_string()).collect();
    out.push(format!("fn main():\n    {body}"));
    if end < lines.len() {
        out.push(String::new());
        out.extend(lines[end..].iter().map(|l| l.to_string()));
    }
    Some(out.join("\n") + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_main() {
        let src = "fn f(x: i64) -> i64: x\n\nfn main():\n    print(1)\n    print(2)\n\nfn g(): print(3)\n";
        let out = with_main(src, "let found = f(1)").unwrap();
        assert_eq!(
            out,
            "fn f(x: i64) -> i64: x\n\nfn main():\n    let found = f(1)\n\nfn g(): print(3)\n"
        );
    }

    #[test]
    fn strips_location() {
        assert_eq!(
            without_location("runtime error at a.vr:3:9: division by zero"),
            "division by zero"
        );
    }
}
