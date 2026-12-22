//! `veri export --lean` in the driver writes the Lean file Rust's writes
//! and says the same, with Lean and without it; builds of code at
//! `@level certified` succeed or stop as Rust's do.

use super::{copy_tree, driver, repo_root, work};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Standard output, error output and exit code of `exe ARGS` in `dir`;
/// without `lean`, Lean cannot be found (no `VERI_LEAN`, a `PATH`
/// without it, a home without elan).
fn run_in(exe: &Path, dir: &Path, args: &[&str], lean: bool) -> (String, String, i32) {
    let mut command = Command::new(exe);
    command.args(args).current_dir(dir);
    if !lean {
        command
            .env_remove("VERI_LEAN")
            .env("HOME", dir)
            .env("PATH", "/usr/bin:/bin");
    }
    let out = command.output().expect("the program runs");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

/// Copies of `folder` for Rust and the driver to write into.
fn copies(name: &str, folder: &str) -> (PathBuf, PathBuf) {
    let from = repo_root().join(folder);
    let rust = work(&format!("{name}/rust/{folder}"));
    let veri = work(&format!("{name}/veri/{folder}"));
    copy_tree(&from, &rust);
    copy_tree(&from, &veri);
    (rust, veri)
}

/// The `.vr` files directly in `dir`, by name.
fn files(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .expect("folder is readable")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".vr"))
        .collect();
    out.sort();
    out
}

/// Run `args` (the file last) on each file of the folders with both
/// compilers; a difference in output, exit code or the Lean file is
/// reported.
fn compare(name: &str, folders: &[&str], args: &[&str], lean: bool) -> (usize, Vec<String>) {
    let rust_exe = Path::new(env!("CARGO_BIN_EXE_veri"));
    let exe = driver();
    let mut wrong = Vec::new();
    let mut compared = 0;
    for folder in folders {
        let (rust, veri) = copies(name, folder);
        for file in files(&rust) {
            let mut all: Vec<&str> = args.to_vec();
            all.push(&file);
            let theirs = run_in(rust_exe, &rust, &all, lean);
            let ours = run_in(exe, &veri, &all, lean);
            let lean_file = file.replace(".vr", ".lean");
            let read = |dir: &Path| std::fs::read_to_string(dir.join(&lean_file)).ok();
            compared += 1;
            if ours != theirs {
                wrong.push(format!(
                    "{folder}/{file}: {args:?}\nrust: {theirs:?}\nveri: {ours:?}"
                ));
            } else if read(&rust) != read(&veri) {
                wrong.push(format!("{folder}/{file}: the Lean files differ"));
            }
        }
    }
    (compared, wrong)
}

/// Without Lean: the export of every example and test program.
#[test]
fn driver_exports_like_rust() {
    let folders = ["tests/golden/export", "tests/golden/certified", "examples"];
    let (compared, wrong) = compare("export", &folders, &["export", "--lean"], false);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 40, "only {compared} files compared");
}

/// With Lean (skipped without it, and without Z3 for the builds): the
/// proofs Lean re-checks, and builds at `@level certified`.
#[test]
fn driver_exports_with_lean_like_rust() {
    let z3 = Command::new("z3").arg("-version").output().is_ok();
    if veri_cli::lean_binary().is_none() || !z3 {
        return;
    }
    let (exported, mut wrong) = compare(
        "lean",
        &["tests/golden/export"],
        &["export", "--lean"],
        true,
    );
    let (built, more) = compare(
        "certified",
        &["tests/golden/certified"],
        &["build", "--target", "c"],
        true,
    );
    wrong.extend(more);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        exported >= 4 && built >= 3,
        "only {exported} and {built} files"
    );
}
