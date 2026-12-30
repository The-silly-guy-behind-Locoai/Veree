//! The grammar accepts every canonical file in the repository, and
//! rejects forms Veree rules out.

use std::path::{Path, PathBuf};

fn vr_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            vr_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "vr") {
            out.push(p);
        }
    }
}

fn line_col(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.len() - before.rfind('\n').map_or(0, |i| i + 1) + 1;
    (line, col)
}

#[test]
fn accepts_every_canonical_file() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    vr_files(&root.join("examples"), &mut files);
    vr_files(&root.join("tests/golden"), &mut files);
    files.sort();
    let recognizer = veree_grammar::check;
    let mut checked = 0;
    let mut failures = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path).expect("readable");
        // Only files that parse and are already in canonical layout.
        if veree_fmt::format_source(&text).ok().as_deref() != Some(text.as_str()) {
            continue;
        }
        checked += 1;
        if let Err(at) = recognizer(&text) {
            let (line, col) = line_col(&text, at);
            let shown = text.lines().nth(line - 1).unwrap_or("");
            failures.push(format!("{}:{line}:{col}: {shown}", path.display()));
        }
    }
    assert!(checked > 100, "only {checked} canonical files found");
    assert!(
        failures.is_empty(),
        "the grammar rejects:\n{}",
        failures.join("\n")
    );
}

#[test]
fn rejects_ruled_out_forms() {
    for bad in [
        "fn main():\n    while x:\n        y\n",
        "fn main() {\n    x\n}\n",
        "fn main():\n  x\n",
        "fn main():\n    x++\n",
        "fn main():\n    let x = a ? b : c\n",
        "fn main():\n\tx\n",
    ] {
        assert!(veree_grammar::check(bad).is_err(), "accepted:\n{bad}");
    }
}
