//! `veree export --lean` in the driver writes the Lean file Rust's writes
//! and says the same, with Lean and without it; builds of code at
//! `@level certified` succeed or stop as Rust's do.

use super::spread::spread;
use super::{copy_tree, driver, repo_root, work};
use std::path::Path;
use std::process::Command;

/// Standard output, error output and exit code of `exe ARGS` in `dir`;
/// without `lean`, Lean cannot be found (no `VEREE_LEAN`, a `PATH`
/// without it, a home without elan).
fn run_in(exe: &Path, dir: &Path, args: &[&str], lean: bool) -> (String, String, i32) {
    let mut command = Command::new(exe);
    command.args(args).current_dir(dir);
    // On a busy computer Lean may take long to read its own files.
    command.env("VEREE_LEAN_SECONDS", "3000");
    if !lean {
        command
            .env_remove("VEREE_LEAN")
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
fn copies(name: &str, folder: &str) {
    let from = repo_root().join(folder);
    for side in ["rust", "veree"] {
        copy_tree(&from, &work(&format!("{name}/{side}/{folder}")));
    }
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
/// compilers, several files at a time; a difference in output, exit code
/// or the Lean file is reported.
fn compare(name: &str, folders: &[&str], args: &[&str], lean: bool) -> (usize, Vec<String>) {
    let rust_exe = Path::new(env!("CARGO_BIN_EXE_veree"));
    let exe = driver();
    let mut paths = Vec::new();
    for folder in folders {
        copies(name, folder);
        paths.extend(
            files(&repo_root().join(folder))
                .iter()
                .map(|f| Path::new(folder).join(f)),
        );
    }
    let of = |side: &str| work(&format!("{name}/{side}"));
    let (rust, veree) = (of("rust"), of("veree"));
    spread(&paths, |path, compared, wrong| {
        let folder = path.parent().expect("a folder");
        let file = path.file_name().expect("a name").to_string_lossy();
        let (rust, veree) = (rust.join(folder), veree.join(folder));
        let mut all: Vec<&str> = args.to_vec();
        all.push(&file);
        let theirs = run_in(rust_exe, &rust, &all, lean);
        let ours = run_in(exe, &veree, &all, lean);
        let read =
            |dir: &Path| std::fs::read_to_string(dir.join(file.replace(".vr", ".lean"))).ok();
        *compared += 1;
        let shown = path.display();
        if ours != theirs {
            wrong.push(format!(
                "{shown}: {args:?}\nrust: {theirs:?}\nveree: {ours:?}"
            ));
        } else if read(&rust) != read(&veree) {
            wrong.push(format!("{shown}: the Lean files differ"));
        }
    })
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
    if veree_cli::lean_binary().is_none() || !z3 {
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
