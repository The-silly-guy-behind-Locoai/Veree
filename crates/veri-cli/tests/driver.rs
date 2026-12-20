//! The driver in Veri (selfhost/veri.vr): `tokens`, `ast`, `fmt`, `check`,
//! `expand`, `run`, `test` and `build` on files, with every stage in Veri. Built once by the Rust
//! compiler, it builds itself, and the driver it builds compiles programs
//! that run as the interpreter runs them.
//!
//! selfhost/driver/home.vr holds the standard library and the C runtime as
//! Veri values; it is generated here (`VERI_UPDATE=1 cargo test -p veri-cli
//! --test driver` rewrites it).

#[path = "driver/home.rs"]
mod home;
#[path = "driver/tools.rs"]
mod tools;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use veri_diagnostics::SourceFile;

pub(crate) fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn work(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("driver")
        .join(name);
    std::fs::create_dir_all(&dir).expect("make a work directory");
    dir
}

fn load(path: &Path) -> SourceFile {
    let text = std::fs::read_to_string(path).expect("source is readable");
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    SourceFile::new(name, text).at(path)
}

/// How deep the driver's calls may nest: its interpreter makes several
/// calls of its own for each call of the program it runs, which may nest
/// 10000 deep.
const DEPTH: u32 = 1_000_000;

/// selfhost/veri.vr built by the Rust compiler, once for all tests.
fn driver() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let dir = work("rust");
        let (c, exe) = (dir.join("veri.c"), dir.join("veri"));
        let source = load(&repo_root().join("selfhost/veri.vr"));
        if let Err(o) = veri_cli::compile_c_deep(&source, &c, &exe, false, Some(DEPTH)) {
            panic!("selfhost/veri.vr does not build:\n{}", o.stderr);
        }
        exe
    })
}

/// What `exe ARGS` prints on standard output.
fn run(exe: &Path, args: &[&str]) -> String {
    run_all(exe, args).0
}

/// What `exe ARGS` prints on its output and error output, and its exit
/// code.
fn run_all(exe: &Path, args: &[&str]) -> (String, String, i32) {
    let out = Command::new(exe)
        .args(args)
        .output()
        .expect("the driver runs");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

/// Every `.vr` file under `dir`, in order.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut found: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    found.sort();
    for path in found {
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "vr") {
            out.push(path);
        }
    }
}

/// The programs the loader and checker tests read: every source file in
/// the repository, except packages (the driver does not read `veri.toml`
/// yet).
fn programs() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for dir in ["tests/golden", "examples", "selfhost"] {
        sources(&repo_root().join(dir), &mut paths);
    }
    paths.retain(|p| !p.to_string_lossy().contains("package"));
    paths
}

/// `veri bundle` gives the files Rust's loader reads, at the same places.
#[test]
fn driver_loads_like_rust() {
    let exe = driver();
    let mut wrong = Vec::new();
    let mut compared = 0;
    for path in programs() {
        let Some((bundle, _)) = veri_cli::program_bundle(&load(&path)) else {
            continue;
        };
        compared += 1;
        let ours = run(exe, &["bundle", path.to_str().unwrap()]);
        if ours != bundle {
            wrong.push(path.display().to_string());
        }
    }
    assert!(
        wrong.is_empty(),
        "the driver loads differently:\n{}",
        wrong.join("\n")
    );
    assert!(compared >= 400, "only {compared} programs compared");
}

/// The first diagnostic `veri check` reports, as the driver prints it:
/// `FILE:LINE:COLUMN: CODE`, or nothing.
fn rust_check(file: &SourceFile) -> String {
    let Err((sources, mut diags)) = veri_cli::frontend_with(file, true) else {
        return String::new();
    };
    diags.sort_by_key(|d| (d.span.start, d.span.end));
    match diags.first() {
        Some(d) => {
            let at = sources.file_of(d.span.start).location(d.span.start);
            format!("{at}: {}\n", d.code.id)
        }
        None => String::new(),
    }
}

/// `veri check` finds what Rust's checker finds first (code macros are
/// outside the checker in Veri, and a file that does not parse is only a
/// syntax error to it).
#[test]
fn driver_checks_like_rust() {
    let exe = driver();
    let mut wrong = Vec::new();
    let mut compared = 0;
    for path in programs() {
        let file = load(&path);
        if veri_cli::program_bundle(&file).is_none() {
            continue;
        }
        let (_, ours, code) = run_all(exe, &["check", path.to_str().unwrap()]);
        let failed = i32::from(!ours.is_empty());
        assert_eq!(code, failed, "{}: exit code", path.display());
        let first = ours
            .lines()
            .next()
            .map(|l| format!("{l}\n"))
            .unwrap_or_default();
        if first.starts_with("error: outside") {
            continue;
        }
        let theirs = rust_check(&file);
        if first == "error: syntax\n" && theirs.contains(": V00") {
            continue;
        }
        compared += 1;
        if first != theirs {
            wrong.push(format!("{}: {first:?}, Rust {theirs:?}", path.display()));
        }
    }
    assert!(
        wrong.is_empty(),
        "the driver checks differently:\n{}",
        wrong.join("\n")
    );
    assert!(compared >= 400, "only {compared} programs compared");
}

/// A copy of the folders `veri build` writes into, so the repository
/// stays clean.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("make a folder");
    for entry in std::fs::read_dir(from)
        .expect("folder is readable")
        .flatten()
    {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &target);
        } else if path.extension().is_some_and(|e| e == "vr" || e == "in") {
            std::fs::copy(&path, &target).expect("copy a file");
        }
    }
}

/// What a built program does with its input: output, error output, code.
fn run_built(exe: &Path, input: &[u8]) -> (String, String, i32) {
    run_with(exe, &[], input)
}

/// What `exe ARGS` does with its input, with the test seed and clock.
fn run_with(exe: &Path, args: &[&str], input: &[u8]) -> (String, String, i32) {
    use std::io::Write;
    use std::process::Stdio;
    use veri_ast::tast::outside::{CLOCK_VAR, SEED_VAR, TEST_CLOCK, TEST_SEED};
    let mut child = Command::new(exe)
        .args(args)
        .env(SEED_VAR, TEST_SEED.to_string())
        .env(CLOCK_VAR, TEST_CLOCK.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program runs");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(input)
        .expect("input is written");
    let out = child.wait_with_output().expect("the program finishes");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

/// `veri build` compiles the programs of tests/golden/run and examples
/// that its compiler covers, and they run as the interpreter runs them.
#[test]
fn driver_builds_programs() {
    let exe = driver();
    let dir = work("programs");
    let mut built = 0;
    let mut wrong = Vec::new();
    for folder in ["tests/golden/run", "examples"] {
        let copy = dir.join(folder);
        copy_tree(&repo_root().join(folder), &copy);
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&copy)
            .expect("folder is readable")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "vr"))
            .collect();
        paths.sort();
        for path in paths {
            let said = run(exe, &["build", path.to_str().unwrap()]);
            if !said.starts_with("built ") {
                continue;
            }
            built += 1;
            let input = std::fs::read(path.with_extension("in")).unwrap_or_default();
            let ours = run_built(&path.with_extension(""), &input);
            let theirs = veri_cli::run_input(&load(&path), &input);
            if (ours.0.as_str(), ours.1.as_str(), ours.2)
                != (theirs.stdout.as_str(), theirs.stderr.as_str(), theirs.code)
            {
                wrong.push(format!(
                    "{}: code {}, stdout {:?}, stderr {:?}; the interpreter: code {}, stdout {:?}, stderr {:?}",
                    path.display(), ours.2, ours.0, ours.1, theirs.code, theirs.stdout, theirs.stderr
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(built >= 50, "only {built} programs built");
}

/// `veri run` runs the programs of tests/golden/run and examples that the
/// interpreter in Veri covers as the Rust interpreter runs them: the same
/// output, error output and exit code.
#[test]
fn driver_runs_programs() {
    let exe = driver();
    let mut ran = 0;
    let mut wrong = Vec::new();
    for folder in ["tests/golden/run", "examples"] {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(repo_root().join(folder))
            .expect("folder is readable")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "vr"))
            .collect();
        paths.sort();
        for path in paths {
            let input = std::fs::read(path.with_extension("in")).unwrap_or_default();
            let ours = run_with(exe, &["run", path.to_str().unwrap()], &input);
            if ours.1.contains("does not run") || ours.1.starts_with("error: outside") {
                continue;
            }
            ran += 1;
            let theirs = veri_cli::run_input(&load(&path), &input);
            if (ours.0.as_str(), ours.1.as_str(), ours.2)
                != (theirs.stdout.as_str(), theirs.stderr.as_str(), theirs.code)
            {
                wrong.push(format!(
                    "{}: code {}, stdout {:?}, stderr {:?}; Rust: code {}, stdout {:?}, stderr {:?}",
                    path.display(), ours.2, ours.0, ours.1, theirs.code, theirs.stdout, theirs.stderr
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(ran >= 90, "only {ran} programs ran");
}

/// `veri test` runs the examples, tests and property tests of each file
/// the interpreter in Veri covers and reports them as Rust's `veri test`
/// does, line for line, with the same exit code.
#[test]
fn driver_tests_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    let mut paths = Vec::new();
    for dir in [
        "tests/golden/test",
        "tests/golden/run",
        "examples",
        "selfhost/run",
    ] {
        sources(&repo_root().join(dir), &mut paths);
    }
    paths.retain(|p| !p.to_string_lossy().contains("package"));
    for path in paths {
        let (out, err, code) = run_all(exe, &["test", path.to_str().unwrap()]);
        if err.contains("does not run") || err.starts_with("error: outside") {
            continue;
        }
        compared += 1;
        let theirs = veri_cli::test_found(&load(&path));
        if (out.as_str(), code) != (theirs.stdout.as_str(), theirs.code) {
            wrong.push(format!(
                "{}: code {code}, {out:?}, {err:?}; Rust: code {}, {:?}",
                path.display(),
                theirs.code,
                theirs.stdout
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 100, "only {compared} files compared");
}

/// The driver built by Rust builds itself; that driver builds itself to
/// the same C (a fixed point), and the result builds and runs a program.
#[test]
fn driver_builds_itself() {
    let exe = driver();
    let dir = work("itself");
    copy_tree(&repo_root().join("selfhost"), &dir);
    let source = dir.join("veri.vr");
    let source = source.to_str().unwrap();
    let depth = DEPTH.to_string();
    let said = run(exe, &["build", "--depth", &depth, source]);
    assert!(
        said.starts_with("built "),
        "the driver does not build itself: {said}"
    );
    let first = std::fs::read_to_string(dir.join("veri.c")).expect("the C is written");
    let second_exe = dir.join("veri2");
    std::fs::rename(dir.join("veri"), &second_exe).expect("keep the first build");
    let said = run(&second_exe, &["build", "--depth", &depth, source]);
    assert!(
        said.starts_with("built "),
        "the second driver fails: {said}"
    );
    let second = std::fs::read_to_string(dir.join("veri.c")).expect("the C is written");
    assert!(
        first == second,
        "the driver built by itself writes different C"
    );
    let gcd = dir.join("gcd.vr");
    std::fs::copy(repo_root().join("examples/gcd.vr"), &gcd).expect("copy gcd.vr");
    let said = run(&dir.join("veri"), &["build", gcd.to_str().unwrap()]);
    assert!(said.starts_with("built "), "the third driver fails: {said}");
    let ours = run_built(&dir.join("gcd"), b"");
    let theirs = veri_cli::run_input(&load(&gcd), b"");
    assert_eq!(ours.0, theirs.stdout);
}
