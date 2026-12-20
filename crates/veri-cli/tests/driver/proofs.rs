//! `veri prove` in the driver: the prover in Veri (selfhost/prove) gives
//! Rust's summary and leaves the same goals unproved (skipped without
//! `z3`). On tests/golden/prove the codes must match too; elsewhere a
//! goal the solver finds hard may be V0300 in one and V0301 in the
//! other, since Rust asks one Z3 session and the driver starts Z3 for
//! each question.

use super::{driver, load, repo_root, run_all};
use std::path::PathBuf;

/// The unproved goals of `veri prove`, as `FILE:LINE:COLUMN: CODE` with
/// the file's name only.
fn rust_goals(path: &std::path::Path) -> (String, Vec<String>) {
    let file = load(path);
    let summary = veri_cli::prove(&file, false).stdout;
    let json = veri_cli::prove(&file, true).stdout;
    let mut goals = Vec::new();
    if let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(&json) {
        for d in items {
            let at = d["at"].as_str().unwrap_or("");
            let name = at.rsplit('/').next().unwrap_or(at);
            goals.push(format!("{name}: {}", d["code"].as_str().unwrap_or("")));
        }
    }
    (summary, goals)
}

fn our_goals(err: &str) -> Vec<String> {
    err.lines()
        .map(|l| l.rsplit('/').next().unwrap_or(l).to_string())
        .collect()
}

fn any_code(goals: &[String]) -> Vec<String> {
    let mut out: Vec<String> = goals
        .iter()
        .map(|g| g.replace("V0300", "V030x").replace("V0301", "V030x"))
        .collect();
    out.sort();
    out
}

#[test]
fn driver_proves_like_rust() {
    if std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let exe = driver();
    let mut wrong = Vec::new();
    let mut compared = 0;
    for folder in ["tests/golden/prove", "tests/golden/run", "examples"] {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(repo_root().join(folder))
            .expect("folder is readable")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "vr"))
            .collect();
        paths.sort();
        for path in paths {
            let (summary, theirs) = rust_goals(&path);
            if summary.is_empty() {
                continue;
            }
            compared += 1;
            let (out, err, _) = run_all(exe, &["prove", path.to_str().unwrap()]);
            let ours = our_goals(&err);
            let same = if folder == "tests/golden/prove" {
                ours == theirs
            } else {
                any_code(&ours) == any_code(&theirs)
            };
            if out != summary || !same {
                wrong.push(format!(
                    "{}: {out:?} {ours:?}; Rust: {summary:?} {theirs:?}",
                    path.display()
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 150, "only {compared} programs compared");
}
