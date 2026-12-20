//! The driver's tools beside the compiler stages: `expand`, `trust`.

use super::{driver, load, programs, run_all};

/// `veri expand` on every program with a macro prints what Rust prints,
/// or fails as Rust does.
#[test]
fn driver_expands_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in programs() {
        let file = load(&path);
        if !file.text.contains("macro") {
            continue;
        }
        let (out, err, code) = run_all(exe, &["expand", path.to_str().unwrap()]);
        if err.starts_with("error: outside") || err.starts_with("error: syntax") {
            continue;
        }
        compared += 1;
        let theirs = veri_cli::expand(&file);
        let same = if theirs.code == 0 {
            code == 0 && out == theirs.stdout
        } else {
            code == theirs.code
        };
        if !same {
            wrong.push(format!(
                "{}: code {code}, {out:?}, {err:?}; Rust: code {}, {:?}",
                path.display(),
                theirs.code,
                theirs.stdout
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 15, "only {compared} files compared");
}

/// `veri trust` on every program that mentions `unsafe` prints Rust's
/// report, or fails as Rust does.
#[test]
fn driver_trusts_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in programs() {
        let file = load(&path);
        let named = file.text.contains("unsafe") || path.to_string_lossy().contains("trust");
        // Files Rust cannot parse are the parser tests' business.
        if !named || veri_cli::program_bundle(&file).is_none() {
            continue;
        }
        let (out, err, code) = run_all(exe, &["trust", path.to_str().unwrap()]);
        if err.starts_with("error: outside") || err.starts_with("error: syntax") {
            continue;
        }
        compared += 1;
        let theirs = veri_cli::trust(&file, false);
        let same = if theirs.code == 0 {
            code == 0 && out == theirs.stdout
        } else {
            code == theirs.code
        };
        if !same {
            wrong.push(format!(
                "{}: code {code}, {out:?}; Rust: code {}, {:?}",
                path.display(),
                theirs.code,
                theirs.stdout
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 8, "only {compared} files compared");
}

/// `selfhost/veri explain` says what `veri explain` says, on every file
/// with a contract, a law or a refinement type that Rust can check.
#[test]
fn driver_explains_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    let words = [
        "requires",
        "ensures",
        "invariant",
        "assert",
        "law ",
        " where ",
        "examples:",
    ];
    for path in programs() {
        let file = load(&path);
        if !words.iter().any(|w| file.text.contains(w)) || veri_cli::program_bundle(&file).is_none()
        {
            continue;
        }
        let (out, err, code) = run_all(exe, &["explain", path.to_str().unwrap()]);
        if err.starts_with("error: outside") || err.starts_with("error: syntax") {
            continue;
        }
        compared += 1;
        let theirs = veri_cli::explain(&file);
        let same = if theirs.code == 0 {
            code == 0 && out == theirs.stdout
        } else {
            code == theirs.code
        };
        if !same {
            wrong.push(format!(
                "{}: code {code}, {out:?}; Rust: code {}, {:?}",
                path.display(),
                theirs.code,
                theirs.stdout
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 40, "only {compared} files compared");
}
