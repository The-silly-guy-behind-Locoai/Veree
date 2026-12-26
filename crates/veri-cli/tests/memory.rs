//! The C backend frees arrays (veri-codegen-c src/drops.rs). Each program
//! in tests/golden/free is built for C with AddressSanitizer, which stops
//! a program that reads freed memory or frees twice (and on Linux reports
//! leaks), and must print what the interpreter prints; on macOS, `leaks`
//! must find no block left unfreed in a plain build.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn programs() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(root().join("tests/golden/free"))
        .expect("tests/golden/free is readable")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "vr"))
        .collect();
    out.sort();
    out
}

/// Standard output, error output and exit code.
fn outcome(cmd: &mut Command) -> String {
    let out = cmd.output().expect("the program runs");
    format!(
        "{}{}exit {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
        out.status.code().unwrap_or(-1)
    )
}

/// A `cc` that adds AddressSanitizer, if this machine's `cc` has it.
fn sanitizing_cc(work: &Path) -> Option<PathBuf> {
    let probe = work.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").expect("write the probe");
    let ok = Command::new("cc")
        .args(["-fsanitize=address", "-o"])
        .arg(work.join("probe"))
        .arg(&probe)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return None;
    }
    let script = work.join("asan-cc");
    std::fs::write(
        &script,
        "#!/bin/sh\nexec cc -fsanitize=address -fno-omit-frame-pointer \"$@\"\n",
    )
    .expect("write the compiler script");
    let made = Command::new("chmod").arg("+x").arg(&script).status();
    made.is_ok_and(|s| s.success()).then_some(script)
}

/// Build `path` for C into `work`, with `cc` as the compiler if given.
fn build(path: &Path, work: &Path, cc: Option<&Path>) -> PathBuf {
    let stem = path.file_stem().expect("a file name");
    let copy = work.join(path.file_name().expect("a file name"));
    std::fs::copy(path, &copy).expect("copy the program");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_veri"));
    cmd.args(["build", "--target", "c"]).arg(&copy);
    if let Some(cc) = cc {
        cmd.env("CC", cc);
    }
    let built = outcome(&mut cmd);
    assert!(built.ends_with("exit 0"), "{}: {built}", path.display());
    work.join(stem)
}

#[test]
fn freed_arrays_are_not_used_again() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("free/asan");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let Some(cc) = sanitizing_cc(&work) else {
        eprintln!("skipped: cc has no AddressSanitizer");
        return;
    };
    for path in programs() {
        let exe = build(&path, &work, Some(&cc));
        let want = outcome(
            Command::new(env!("CARGO_BIN_EXE_veri"))
                .arg("run")
                .arg(&path),
        );
        let got = outcome(&mut Command::new(&exe));
        assert_eq!(got, want, "{}", path.display());
        insta::assert_snapshot!(
            format!("free_{}", exe.file_name().unwrap().to_string_lossy()),
            got
        );
    }
}

#[test]
fn every_array_is_freed() {
    let Ok(probe) = Command::new("leaks").arg("--help").output() else {
        eprintln!("skipped: no `leaks` (macOS only)");
        return;
    };
    let _ = probe;
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("free/leaks");
    std::fs::create_dir_all(&work).expect("make a work directory");
    for path in programs() {
        let exe = build(&path, &work, None);
        let report = outcome(Command::new("leaks").arg("--atExit").arg("--").arg(&exe));
        assert!(
            report.contains(": 0 leaks for 0 total leaked bytes."),
            "{}: {report}",
            path.display()
        );
    }
}
