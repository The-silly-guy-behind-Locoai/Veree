//! `veree export --lean file.vr`: write file.lean (veree-export) next to
//! the file, then, if Lean is installed, check it; a proof Lean does not
//! accept becomes `sorry`, so the file still checks and says which
//! theorems Lean re-checked.

use crate::{Outcome, frontend};
use std::path::{Path, PathBuf};
use std::process::Command;
use veree_diagnostics::SourceFile;
use veree_export::{Export, Kind};

/// How Lean judged an export: the parts whose proofs it refused, or a
/// message when it refused a definition (a mistake of the export).
pub enum Judged {
    Checked(Vec<usize>),
    Broken(String),
    NoLean,
}

pub fn export_lean(file: &SourceFile) -> Outcome {
    let (prog, sources) = match frontend(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, false),
    };
    let stem = file.name.trim_end_matches(".vr");
    let export = veree_export::lean(&prog, stem);
    let out_path = lean_path(file);
    let judged = judge(&export, &file.name);
    let unproved = match &judged {
        Judged::Checked(u) => u.clone(),
        _ => Vec::new(),
    };
    let (text, _) = export.render(&file.name, &unproved);
    if let Err(e) = std::fs::write(&out_path, &text) {
        return Outcome {
            stderr: format!("error: cannot write {}: {e}\n", out_path.display()),
            code: crate::EXIT_ERRORS,
            ..Outcome::default()
        };
    }
    let mut out = summary(&export, &out_path);
    for line in left_out(&prog, &sources, &export) {
        out.push_str(&format!("{line}\n"));
    }
    let proofs = export.parts.iter().filter(|p| p.kind != Kind::Def).count();
    match judged {
        Judged::Checked(u) => {
            out.push_str(&format!(
                "Lean re-checked {} of {proofs} proofs\n",
                proofs - u.len()
            ));
            for i in u {
                let p = &export.parts[i];
                out.push_str(&format!("  not re-checked: `{}` {}\n", p.function, p.what));
            }
            Outcome::ok(out)
        }
        Judged::NoLean => {
            out.push_str("Lean is not installed (install it with elan, or set VEREE_LEAN), so nothing was re-checked\n");
            Outcome::ok(out)
        }
        Judged::Broken(msg) => Outcome {
            stdout: out,
            stderr: format!(
                "error: Lean refused a definition of the export:\n{}\n",
                msg.trim_end()
            ),
            code: crate::EXIT_ERRORS,
        },
    }
}

/// The export as text, without running Lean: the file, then a comment
/// for each function of the main file left out. For golden tests.
pub fn export_text(file: &SourceFile) -> Outcome {
    let (prog, sources) = match frontend(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, false),
    };
    let export = veree_export::lean(&prog, file.name.trim_end_matches(".vr"));
    let (mut text, _) = export.render(&file.name, &[]);
    for line in left_out(&prog, &sources, &export) {
        text.push_str(&format!("-- {line}\n"));
    }
    Outcome::ok(text)
}

/// `left out `f`: why` for each function of the main file left out,
/// but `main`.
fn left_out(
    prog: &veree_ast::tast::TProgram,
    sources: &veree_diagnostics::Sources,
    export: &Export,
) -> Vec<String> {
    let main_len = sources.files.first().map_or(0, |f| f.text.len() as u32);
    export
        .skipped
        .iter()
        .map(|(id, why)| (prog.func(*id), why))
        .filter(|(f, _)| f.span.start < main_len && f.name != "main")
        .map(|(f, why)| format!("left out `{}`: {why}", f.name))
        .collect()
}

fn summary(export: &Export, path: &Path) -> String {
    let count = |k: Kind, one: &str| {
        let n = export.parts.iter().filter(|p| p.kind == k).count();
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {one}s")
        }
    };
    format!(
        "wrote {}: {}, {}, {}\n",
        path.file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into()),
        count(Kind::Def, "definition"),
        count(Kind::Theorem, "theorem"),
        count(Kind::Lemma, "loop lemma")
    )
}

/// file.lean next to file.vr.
fn lean_path(file: &SourceFile) -> PathBuf {
    let dir = file
        .path
        .as_ref()
        .and_then(|p| p.parent())
        .unwrap_or(Path::new("."));
    dir.join(format!("{}.lean", file.name.trim_end_matches(".vr")))
}

/// The Lean to run: `VEREE_LEAN`, `lean` on the path, or elan's.
pub fn lean_binary() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("VEREE_LEAN") {
        return Some(PathBuf::from(p));
    }
    let works = |p: &Path| {
        Command::new(p)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if works(Path::new("lean")) {
        return Some(PathBuf::from("lean"));
    }
    let home = std::env::var("HOME").ok()?;
    let elan = Path::new(&home).join(".elan/bin/lean");
    works(&elan).then_some(elan)
}

/// Check the export with Lean, putting `sorry` for each refused proof
/// until Lean accepts the file.
pub fn judge(export: &Export, name: &str) -> Judged {
    let Some(lean) = lean_binary() else {
        return Judged::NoLean;
    };
    // Nothing to check: Lean would only load its library.
    if export.parts.is_empty() {
        return Judged::Checked(Vec::new());
    }
    let mut unproved: Vec<usize> = Vec::new();
    // Each round leaves out at least one more proof.
    for _ in 0..=export.parts.len() {
        let (text, starts) = export.render(name, &unproved);
        let errors = match run_lean(&lean, &text) {
            Ok(e) => e,
            Err(msg) => return Judged::Broken(msg),
        };
        if errors.is_empty() {
            return Judged::Checked(unproved);
        }
        let mut more = false;
        for (line, msg) in &errors {
            let Some(part) = starts.iter().rposition(|s| s <= line) else {
                return Judged::Broken(msg.clone());
            };
            if export.parts[part].kind == Kind::Def {
                return Judged::Broken(msg.clone());
            }
            if !unproved.contains(&part) {
                unproved.push(part);
                more = true;
            }
        }
        if !more {
            return Judged::Broken(errors[0].1.clone());
        }
        unproved.sort();
    }
    Judged::Broken("Lean kept refusing the file".into())
}

/// Lean's errors on `text`: each with its line.
fn run_lean(lean: &Path, text: &str) -> Result<Vec<(usize, String)>, String> {
    // A file of its own for each run: tests run exports side by side.
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("veree-export-{}-{n}.lean", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    let output = run_limited(Command::new(lean).arg(&tmp));
    let _ = std::fs::remove_file(&tmp);
    let output = output.map_err(|e| format!("cannot run {}: {e}", lean.display()))?;
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut errors = Vec::new();
    for l in all.lines() {
        // FILE:LINE:COLUMN: error: MESSAGE
        let Some(at) = l.find(": error") else {
            continue;
        };
        let place: Vec<&str> = l[..at].rsplitn(3, ':').collect();
        if let Some(line) = place.get(1).and_then(|n| n.parse::<usize>().ok()) {
            errors.push((line, l.to_string()));
        }
    }
    if errors.is_empty() && !output.status.success() {
        return Err(all);
    }
    Ok(errors)
}

/// For a build of code at `@level certified`: every such function
/// without effects is exported, and Lean re-checks every proof about
/// it.
pub fn require_certified(
    prog: &veree_ast::tast::TProgram,
    sources: &veree_diagnostics::Sources,
    in_std: &dyn Fn(u32) -> bool,
) -> Result<(), Outcome> {
    use veree_ast::tast::Level;
    use veree_diagnostics::{Diagnostic, codes};
    let certified: Vec<&veree_ast::tast::TFn> = prog
        .fns
        .iter()
        .filter(|f| f.level == Level::Certified && !in_std(f.span.start))
        .collect();
    if certified.is_empty() {
        return Ok(());
    }
    let file = &sources.files[0];
    let export = veree_export::lean(prog, file.name.trim_end_matches(".vr"));
    let mut diags = Vec::new();
    for (id, why) in &export.skipped {
        let f = prog.func(*id);
        // A function with effects has no Lean meaning; it is proved as at
        // `proved`.
        let pure = f.effects.is_empty();
        let left_out = prog.is_test(*id) || prog.view_fns.contains(id);
        if f.level == Level::Certified && pure && !in_std(f.span.start) && !left_out {
            diags.push(
                Diagnostic::new(
                    codes::NOT_CERTIFIED,
                    f.span,
                    format!("`{}` is at level `certified`, but it cannot be exported to Lean: {why}", f.name),
                )
                .with_hint("certified code is pure and uses integers, booleans, arrays, structs and sum types, `if`, `match`, `let`, `var`, and loops over a range, over an array or with `decreases`; or lower the module to `@level proved`"),
            );
        }
    }
    if !diags.is_empty() {
        return Err(Outcome::errors(&diags, sources, false));
    }
    let unproved = match judge(&export, &file.name) {
        Judged::Checked(u) => u,
        Judged::NoLean => {
            return Err(crate::failure(
                "code at `@level certified` needs Lean to re-check its proofs: install it with elan, or set VEREE_LEAN".into(),
            ));
        }
        Judged::Broken(msg) => {
            return Err(crate::failure(format!(
                "Lean refused a definition of the export:\n{}",
                msg.trim_end()
            )));
        }
    };
    for i in unproved {
        let p = &export.parts[i];
        let Some(f) = certified.iter().find(|f| f.name == p.function) else {
            continue;
        };
        diags.push(
            Diagnostic::new(
                codes::NOT_CERTIFIED,
                f.span,
                format!("Lean could not re-check that `{}` {}", f.name, p.what),
            )
            .with_hint(format!(
                "`veree export --lean {}` shows the Lean; give the loops stronger invariants, or lower the module to `@level proved`",
                file.name
            )),
        );
    }
    if diags.is_empty() {
        Ok(())
    } else {
        Err(Outcome::errors(&diags, sources, false))
    }
}

/// Run `command` to its end, or stop it after `VEREE_LEAN_SECONDS`
/// (default 600): a search in a tactic may go on for a long time.
fn run_limited(command: &mut Command) -> std::io::Result<std::process::Output> {
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let limit = std::env::var("VEREE_LEAN_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(600);
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Lean's output is small, but read it as it comes so a full pipe
    // never stops it.
    let mut out = child.stdout.take().expect("piped output");
    let mut err = child.stderr.take().expect("piped errors");
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = std::io::Read::read_to_end(&mut out, &mut text);
        text
    });
    let err_reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = std::io::Read::read_to_end(&mut err, &mut text);
        text
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(limit) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::other(format!(
                "Lean took longer than {limit} seconds (VEREE_LEAN_SECONDS)"
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Ok(std::process::Output {
        status,
        stdout: reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
    })
}
