//! `veree export --lean` and `@level certified`. The Lean text is a golden
//! test everywhere; re-checking it needs Lean (and certified builds also
//! Z3), and those tests are skipped, with a message, without them.

use veree_cli::Outcome;
use veree_diagnostics::SourceFile;

fn load(path: &std::path::Path) -> SourceFile {
    let text = std::fs::read_to_string(path).expect("golden file is readable");
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    SourceFile::new(name, text).at(path)
}

fn show(o: &Outcome) -> String {
    let mut s = o.stdout.clone();
    if !o.stderr.is_empty() {
        s.push_str("--- stderr ---\n");
        s.push_str(&o.stderr);
    }
    if o.code != 0 {
        s.push_str(&format!("--- exit code {} ---\n", o.code));
    }
    s
}

fn have_lean() -> bool {
    let found = veree_cli::lean_binary().is_some();
    if !found {
        eprintln!("skipping Lean tests: Lean is not installed (elan, or VEREE_LEAN)");
    }
    found
}

fn have_z3() -> bool {
    let z3 = std::env::var("VEREE_Z3").unwrap_or_else(|_| "z3".into());
    let ok = std::process::Command::new(z3)
        .arg("-version")
        .output()
        .is_ok();
    if !ok {
        eprintln!("skipping certified builds: z3 is not installed");
    }
    ok
}

/// A copy of the golden file in a folder of its own, so that the export
/// writes NAME.lean there.
fn copied(path: &std::path::Path, folder: &str) -> SourceFile {
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    std::fs::create_dir_all(&work).expect("make a work directory");
    let to = work.join(path.file_name().unwrap());
    std::fs::copy(path, &to).expect("copy the golden file");
    load(&to)
}

/// The Lean the export writes, and what it leaves out.
#[test]
fn export_text() {
    insta::glob!("../../../tests/golden", "export/*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::export_text(&load(path))));
    });
}

/// Lean re-checks the export: every proof but those of `fail.vr`.
#[test]
fn export_checked() {
    if !have_lean() {
        return;
    }
    insta::glob!("../../../tests/golden", "export/*.vr", |path| {
        let file = copied(path, "export");
        insta::assert_snapshot!(show(&veree_cli::export_lean(&file)));
    });
}

/// `veree build` at `@level certified`: proved, exported, re-checked.
#[test]
fn certified() {
    if !have_lean() || !have_z3() {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("certified");
    std::fs::create_dir_all(&work).expect("make a work directory");
    insta::glob!("../../../tests/golden", "certified/*.vr", |path| {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("prog");
        let c = work.join(format!("{stem}.c"));
        let exe = work.join(stem);
        let shown = match veree_cli::compile_c(&load(path), &c, &exe, false) {
            Ok(Some((left_out, total))) => {
                format!("built, left out {left_out} of {total} runtime checks\n")
            }
            Ok(None) => "built, nothing proved\n".to_string(),
            Err(o) => show(&o),
        };
        insta::assert_snapshot!(shown);
    });
}
