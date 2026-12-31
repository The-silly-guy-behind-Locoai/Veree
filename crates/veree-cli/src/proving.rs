//! `veree prove` and `veree test`: proofs, counterexamples replayed in the
//! interpreter, and the failing inputs kept in `tests/found/`.

use crate::replay::{Replay, one_line, replay};
use crate::test_options::TestOptions;
use crate::testing::{Case, Item, Report};
use crate::{Outcome, failure, frontend};
use std::path::{Path, PathBuf};
use veree_diagnostics::{Diagnostic, SourceFile, codes};
use veree_prove::{Goal, Status};

/// `veree prove`: check the file, then try to prove that none of its
/// runtime checks can fail. Prints how many checks were proved; each one
/// that was not is an error, with a counterexample when Z3 found one. A
/// counterexample that can be written as a call is run, to confirm it.
pub fn prove(file: &SourceFile, json: bool) -> Outcome {
    prove_saving(file, json, false)
}

/// `veree prove [--save]`: with `save`, each confirmed failing call is also
/// written to `tests/found/` next to the file, unless it is there already.
pub fn prove_saving(file: &SourceFile, json: bool, save: bool) -> Outcome {
    let (prog, sources) = match frontend(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, json),
    };
    let goals = match veree_prove::prove(&prog, &sources) {
        Ok(goals) => goals,
        Err(message) => return failure(message),
    };
    let mut diags = Vec::new();
    let mut saved = String::new();
    for g in &goals {
        let replayed = match &g.status {
            Status::Failed(c) => c.call.as_ref().map(|call| (call, replay(file, call))),
            _ => None,
        };
        if save && let Some((call, Replay::Traps(trap))) = &replayed {
            match save_found(file, g, call, trap) {
                Ok(Some(path)) => saved += &format!("saved {}\n", path.display()),
                Ok(None) => {}
                Err(e) => return failure(e),
            }
        }
        diags.extend(proof_diagnostic(
            g,
            replayed.as_ref().map(|(c, r)| (one_line(c), r)),
        ));
    }
    let proved = goals.len() - diags.len();
    let summary = format!("proved {proved} of {} checks\n{saved}", goals.len());
    if diags.is_empty() {
        return Outcome::ok(if json { "[]\n".into() } else { summary });
    }
    let mut out = Outcome::errors(&diags, &sources, json);
    if !json {
        out.stdout = summary;
    }
    out
}

/// For `veree build`: every goal in a function at level `proved` must be
/// proved, or the build fails with the usual proof errors.
pub fn require_proved(
    prog: &veree_ast::tast::TProgram,
    sources: &veree_diagnostics::Sources,
    goals: &[Goal],
) -> Result<(), Outcome> {
    let diags: Vec<Diagnostic> = goals
        .iter()
        .filter(|g| at_level_proved(prog, &g.function))
        .filter_map(|g| Some((proof_diagnostic(g, None)?, level_of(prog, &g.function))))
        .map(|(d, level)| {
            let note = format!(
                "; this function is at `@level {level}`, so the build needs every check in it proved"
            );
            let hint = format!("{}{note}", d.hint.clone().unwrap_or_default());
            d.with_hint(hint)
        })
        .collect();
    if diags.is_empty() {
        Ok(())
    } else {
        Err(Outcome::errors(&diags, sources, false))
    }
}

/// The checks to leave out of a build: those proved everywhere, that
/// belong to code at level `proved`.
pub fn proved_at_level(
    prog: &veree_ast::tast::TProgram,
    goals: &[Goal],
) -> std::collections::BTreeSet<veree_ast::tast::Check> {
    let proved = veree_prove::proved_checks(prog, goals);
    goals
        .iter()
        .filter(|g| at_level_proved(prog, &g.function) && proved.contains(&g.check))
        .map(|g| g.check)
        .collect()
}

/// The level of the function named `function`.
fn level_of(prog: &veree_ast::tast::TProgram, function: &str) -> &'static str {
    prog.fns
        .iter()
        .find(|f| f.name == function)
        .map_or("proved", |f| f.level.as_str())
}

fn at_level_proved(prog: &veree_ast::tast::TProgram, function: &str) -> bool {
    prog.fns
        .iter()
        .any(|f| f.name == function && f.level >= veree_ast::tast::Level::Proved)
}

/// The error for a goal that was not proved.
fn proof_diagnostic(g: &Goal, replayed: Option<(String, &Replay)>) -> Option<Diagnostic> {
    match &g.status {
        Status::Proved => None,
        Status::Impossible => {
            let hint = "every check in it counts as proved, since none ever runs; change what it asks for until some call is possible";
            Some(Diagnostic::new(codes::NEVER_CALLABLE, g.span, g.message.clone()).with_hint(hint))
        }
        Status::Failed(example) => {
            let msg = format!("in `{}`, could not prove that {}", g.shown, g.message);
            let show = |pairs: &[(String, String)]| {
                let parts: Vec<String> = pairs.iter().map(|(n, v)| format!("{n} = {v}")).collect();
                parts.join(", ")
            };
            let mut hint = if example.inputs.is_empty() {
                "it can fail".to_string()
            } else {
                format!("it fails when {}", show(&example.inputs))
            };
            if !example.iteration.is_empty() {
                hint += &format!(
                    "; at the start of an iteration, {}",
                    show(&example.iteration)
                );
            }
            match replayed {
                Some((call, Replay::Traps(trap))) => {
                    hint += &format!("; running `{call}` traps: {trap}");
                }
                Some((call, Replay::Runs)) => {
                    hint += &format!(
                        "; running `{call}` does not trap, so the proof needs a stronger contract or invariant to rule this state out"
                    )
                }
                Some((call, Replay::TooLong)) => {
                    hint += &format!("; running `{call}` did not finish");
                }
                Some((_, Replay::Stale)) | None => {}
            }
            // The code of a view, which no call reaches.
            if g.shown != g.function && !example.inputs.is_empty() {
                hint += "; if the page never gets there, say so with an `invariant` of the view's states or a `requires` of its parameters";
            }
            Some(Diagnostic::new(codes::NOT_PROVED, g.span, msg).with_hint(hint))
        }
        Status::Unknown(why) => {
            let msg = format!("in `{}`, could not decide whether {}", g.shown, g.message);
            let hint = match why {
                Some(why) => format!("{why}; the check stays in the program and runs at runtime"),
                None => "the solver gave up; add a `requires`, an `assert` or a loop `invariant` that states what makes it hold".to_string(),
            };
            Some(Diagnostic::new(codes::PROOF_UNKNOWN, g.span, msg).with_hint(hint))
        }
    }
}

/// `veree check --strength`: change the bodies of proved functions in small
/// ways and prove them again; each change that still passes is an error.
pub fn strength(file: &SourceFile, json: bool) -> Outcome {
    let (prog, sources) = match frontend(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, json),
    };
    let report = match veree_prove::strength::strength(&prog, &sources) {
        Ok(r) => r,
        Err(message) => return failure(message),
    };
    // Changes reviewed once as not altering behavior are not reported.
    let reviewed = reviewed_changes(file);
    let (accepted, survivors): (Vec<_>, Vec<_>) = report
        .survivors
        .iter()
        .partition(|s| reviewed.contains(&format!("{}: {}", s.function, s.change)));
    let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    let mut summary = format!(
        "tried {} in {}; {} survived",
        plural(report.tried, "change"),
        plural(report.checked.len(), "function"),
        survivors.len()
    );
    if !accepted.is_empty() {
        summary += &format!(" ({} more reviewed as equivalent)", accepted.len());
    }
    summary.push('\n');
    for f in &report.unproved {
        summary += &format!("skipped `{f}`: not every check in it is proved (see `veree prove`)\n");
    }
    let diags: Vec<Diagnostic> = survivors
        .iter()
        .map(|s| {
            let msg = format!("the contracts of `{}` still hold after this change: {}", s.function, s.change);
            Diagnostic::new(codes::SPEC_TOO_WEAK, s.span, msg).with_hint(
                format!(
                    "every proof still passes, so no `ensures` says what this code is for; add one that the change breaks, or, if the change does not alter behavior, add the line \"{}: {}\" to {}",
                    s.function,
                    s.change,
                    review_name(file)
                ),
            )
        })
        .collect();
    if diags.is_empty() {
        return Outcome::ok(if json { "[]\n".into() } else { summary });
    }
    let mut out = Outcome::errors(&diags, &sources, json);
    if !json {
        out.stdout = summary;
    }
    out
}

/// The review file of a source file: `NAME.strength` next to it.
fn review_name(file: &SourceFile) -> String {
    format!("{}.strength", file.name.trim_end_matches(".vr"))
}

/// The changes listed in the review file, one `function: change` a line
/// (`#` starts a comment).
fn reviewed_changes(file: &SourceFile) -> Vec<String> {
    let Some(path) = &file.path else {
        return Vec::new();
    };
    let review = path.with_file_name(review_name(file));
    std::fs::read_to_string(review)
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// `veree explain`: every contract as a plain English sentence.
pub fn explain(file: &SourceFile) -> Outcome {
    match frontend(file) {
        Ok((prog, sources)) => Outcome::ok(veree_explain::explain(&prog, &sources)),
        Err((sources, diags)) => Outcome::errors(&diags, &sources, false),
    }
}

/// `tests/found/<stem>/` next to the file.
fn found_dir(file: &SourceFile) -> PathBuf {
    let dir = file
        .path
        .as_ref()
        .and_then(|p| p.parent())
        .unwrap_or(Path::new("."));
    let stem = file.name.trim_end_matches(".vr");
    dir.join("tests").join("found").join(stem)
}

/// The calls saved for `file`, as (path, call), sorted by path.
fn found_calls(file: &SourceFile) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(found_dir(file)) else {
        return Vec::new();
    };
    let mut out: Vec<(PathBuf, String)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "found"))
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            let lines: Vec<&str> = text
                .lines()
                .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
                .map(str::trim)
                .collect();
            (!lines.is_empty()).then(|| (p.clone(), lines.join("\n")))
        })
        .collect();
    out.sort();
    out
}

/// Write a confirmed failing call, unless it is saved already. Returns
/// the new file's path.
fn save_found(
    file: &SourceFile,
    g: &Goal,
    call: &str,
    trap: &str,
) -> Result<Option<PathBuf>, String> {
    if found_calls(file).iter().any(|(_, c)| c == call) {
        return Ok(None);
    }
    let dir = found_dir(file);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let base: String = g
        .function
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = (1..)
        .map(|k| dir.join(format!("{base}-{k}.found")))
        .find(|p| !p.exists())
        .expect("some name is free");
    let text = format!(
        "# Found by `veree prove`: in `{}`, {} could fail.\n# Running this call trapped: {trap}\n{call}\n",
        g.function, g.message
    );
    std::fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(Some(path))
}

/// `veree test`: run the file's examples, `test` blocks and property tests,
/// then every call saved in `tests/found/` for it. A call that still traps,
/// does not finish or no longer checks fails.
pub fn test_found(file: &SourceFile) -> Outcome {
    let named = file.path.as_ref().map(|p| p.display().to_string());
    let options = TestOptions {
        file: named.unwrap_or_else(|| file.name.clone()),
        ..TestOptions::default()
    };
    test_chosen(file, &options)
}

/// `veree test` with options that choose what runs.
pub fn test_chosen(file: &SourceFile, options: &TestOptions) -> Outcome {
    let (mut prog, sources) = match frontend(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, false),
    };
    crate::trust_used(&mut prog, &sources);
    let mut items = crate::testing::items(&prog, &sources);
    for (path, call) in found_calls(file) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let label = format!("{name}: `{}`", one_line(&call));
        items.push(Item::new(label, Case::Saved(call)));
    }
    let all = items.len();
    items.retain(|i| options.wants(&i.label, &i.tags));
    if items.is_empty() && options.chooses() {
        return Outcome {
            stderr: "error: no test matches\n".to_string(),
            code: crate::EXIT_USAGE,
            ..Outcome::default()
        };
    }
    if options.list {
        return Outcome::ok(items.iter().map(|i| i.label.clone() + "\n").collect());
    }
    let roots: Vec<_> = items.iter().filter_map(Item::func).collect();
    if let Err(o) = crate::c_only(&prog, &sources, &roots) {
        return o;
    }
    // On a thread with a deep stack, as runs are: a recursive function's
    // generated calls may nest thousands deep.
    let mut report = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(crate::INTERP_STACK)
            .spawn_scoped(s, || {
                let mut report = Report::default();
                for item in &items {
                    if !matches!(item.case, Case::Saved(_)) {
                        crate::testing::run_item(&prog, &sources, item, options, &mut report);
                    }
                }
                report
            })
            .expect("can start the test thread")
            .join()
            .expect("the tests do not panic")
    });
    for item in &items {
        let Case::Saved(call) = &item.case else {
            continue;
        };
        let verdict = match replay(file, call) {
            Replay::Runs => "ok".to_string(),
            Replay::Traps(trap) => format!("FAILED: {trap}"),
            Replay::TooLong => "FAILED: did not finish".to_string(),
            Replay::Stale => {
                "FAILED: the call no longer checks; update or delete the file".to_string()
            }
        };
        report.line(&item.label, &verdict, verdict == "ok");
    }
    finish(report, options, all - items.len())
}

/// The report's last lines: the slowest runs and the counts.
fn finish(mut report: Report, options: &TestOptions, left_out: usize) -> Outcome {
    if let Some(n) = options.slowest {
        // Stable: runs that took as many steps stay in the order run.
        report.steps.sort_by_key(|step| std::cmp::Reverse(step.0));
        report.out += "slowest:\n";
        for (steps, label) in report.steps.iter().take(n) {
            report.out += &format!("    {steps} steps: {label}\n");
        }
    }
    let (passed, failed) = (report.passed, report.failed);
    report.out += &format!("{passed} passed, {failed} failed");
    if report.skipped > 0 {
        report.out += &format!(", {} skipped", report.skipped);
    }
    if left_out > 0 {
        report.out += &format!(", {left_out} left out");
    }
    report.out += "\n";
    let mut outcome = Outcome::ok(report.out);
    if failed > 0 {
        outcome.code = 1;
    }
    outcome
}
