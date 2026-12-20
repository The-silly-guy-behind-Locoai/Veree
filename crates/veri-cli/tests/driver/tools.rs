//! The driver's tools beside the compiler stages: `expand`.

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
