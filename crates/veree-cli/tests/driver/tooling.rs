//! The driver's tools that work with folders and files: `veree new` and
//! `veree approve` write the files Rust's write and say the same; `veree
//! test` runs the calls in tests/found/; `veree run --record` and `veree
//! replay` write and read the traces Rust's do; `veree names` finds the
//! names Rust's finds.

use super::{driver, load, repo_root, run_all, sources};
use std::path::Path;
use std::process::Command;

/// Run the driver in folder `dir`: standard output, error output and
/// exit code.
fn run_in(dir: &Path, args: &[&str]) -> (String, String, i32) {
    let out = Command::new(driver())
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the driver runs");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn driver_manages_packages_like_rust() {
    let root = std::env::temp_dir().join(format!("veree-driver-packages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let golden = repo_root().join("tests/golden/package");
    copy(&golden.join("libs"), &root.join("libs"));
    for side in ["ours", "theirs"] {
        copy(&golden.join("strict"), &root.join(side));
    }
    let ours = root.join("ours");
    // `new`: a package like Rust's, then refusals.
    assert_eq!(
        run_in(&root, &["new", "my_tool"]),
        (
            "created package `my_tool` in my_tool\n".into(),
            String::new(),
            0
        )
    );
    let made = veree_cli::new_package(&root.join("rust_tool"));
    assert_eq!(made.code, 0);
    let main = |dir: &str| std::fs::read_to_string(root.join(dir).join("main.vr")).unwrap();
    assert_eq!(main("my_tool"), main("rust_tool"));
    let toml = std::fs::read_to_string(root.join("my_tool/veree.toml")).unwrap();
    assert_eq!(toml, "[package]\nname = \"my_tool\"\nversion = \"0.1.0\"\n");
    assert_eq!(run_in(&root, &["new", "my_tool"]).2, 1);
    assert_eq!(run_in(&root, &["new", "Bad"]).2, 1);
    // `approve`: the same manifest after each, and the same refusals.
    let theirs = root.join("theirs/veree.toml");
    for (dep, effect) in [
        ("log", "io"),
        ("log", "diverge"),
        ("log", "io"),
        ("nope", "io"),
        ("log", "nope"),
    ] {
        let (out, err, code) = run_in(&ours, &["approve", dep, effect]);
        let rust = veree_cli::approve(&theirs, dep, effect);
        assert_eq!(code, rust.code, "approve {dep} {effect}: {err}");
        if rust.code == 0 {
            assert_eq!(out, format!("veree.toml: `{dep}` may now use `{effect}`\n"));
        } else {
            assert_eq!(err, rust.stderr);
        }
        let read = |p: &Path| std::fs::read_to_string(p).unwrap();
        assert_eq!(read(&ours.join("veree.toml")), read(&theirs));
    }
    // The approved package now checks.
    assert_eq!(run_in(&ours, &["check", "main.vr"]).2, 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// `veree test` also runs the calls `veree prove --save` kept in
/// tests/found/NAME/: one that traps, one that lends with `&mut`, one
/// that no longer checks and one that runs, reported as Rust reports them.
#[test]
fn driver_runs_saved_calls_like_rust() {
    let root = std::env::temp_dir().join(format!("veree-driver-found-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let found = root.join("tests/found/calc");
    std::fs::create_dir_all(&found).unwrap();
    let program = "fn half(n: i64) -> i64:\n    examples: half(5) == 50\n    100 / (n - 3)\n\nfn bump(x: &mut i64): x += 1\n\nfn main():\n    print(half(4))\n    var n = 1\n    bump(&mut n)\n";
    let path = root.join("calc.vr");
    std::fs::write(&path, program).unwrap();
    for (name, call) in [
        ("half_1", "# found by veree prove\nhalf(3)\n"),
        ("bump_1", "var n = 5\nbump(&mut n)\n"),
        ("gone_1", "nothing(3)\n"),
        ("ok_1", "half(4)\n"),
    ] {
        std::fs::write(found.join(format!("{name}.found")), call).unwrap();
    }
    let (out, err, code) = run_in(&root, &["test", "calc.vr"]);
    let file = veree_diagnostics::SourceFile::new("calc.vr", program.to_string()).at(&path);
    let theirs = veree_cli::test_found(&file);
    assert!(
        theirs.stdout.contains("FAILED: division by zero"),
        "{}",
        theirs.stdout
    );
    assert_eq!(
        (out.as_str(), code),
        (theirs.stdout.as_str(), theirs.code),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// `veree replay` on every golden trace says what Rust's says, and
/// `veree run --record` writes the trace Rust's writes (for input whose
/// lines end in a newline, which is what the driver can tell apart).
#[test]
fn driver_records_and_replays_like_rust() {
    let golden = repo_root().join("tests/golden/replay");
    let mut traces: Vec<_> = std::fs::read_dir(&golden)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "trace"))
        .collect();
    traces.push(repo_root().join("examples/guestbook.trace"));
    for trace in &traces {
        let (out, err, code) = run_in(&repo_root(), &["replay", trace.to_str().unwrap()]);
        let theirs = veree_cli::replay_trace(trace);
        assert_eq!(
            (out.as_str(), err.as_str(), code),
            (theirs.stdout.as_str(), theirs.stderr.as_str(), theirs.code),
            "{}",
            trace.display()
        );
    }
    let root = std::env::temp_dir().join(format!("veree-driver-record-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("traces")).unwrap();
    for name in ["greet.vr", "dice.vr"] {
        std::fs::copy(golden.join(name), root.join(name)).unwrap();
        let mut traces = Vec::new();
        for (who, exe) in [
            ("rust", Path::new(env!("CARGO_BIN_EXE_veree"))),
            ("veree", driver()),
        ] {
            let trace = format!("traces/{name}.{who}.trace");
            let mut child = Command::new(exe)
                .args(["run", "--record", &trace, name, "one", "two"])
                .current_dir(&root)
                .env("VEREE_SEED", "7")
                .env("VEREE_CLOCK", "1000")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("the program runs");
            use std::io::Write;
            let mut input = child.stdin.take().unwrap();
            input.write_all(b"Ana\nBob\n\n").unwrap();
            drop(input);
            let out = child.wait_with_output().unwrap();
            traces.push((
                out.stdout,
                out.status.code(),
                std::fs::read_to_string(root.join(&trace)).unwrap(),
            ));
        }
        assert_eq!(traces[0], traces[1], "{name}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// `veree names` and `veree names --json` print what Rust's print, at the
/// first column of code and the end of every third line of each example
/// and of tests/golden/names.
#[test]
fn driver_finds_names_like_rust() {
    let exe = driver();
    let mut paths = Vec::new();
    for dir in ["examples", "tests/golden/names"] {
        sources(&repo_root().join(dir), &mut paths);
    }
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in paths {
        let file = load(&path);
        let at = path.to_str().unwrap();
        for (n, line) in file.text.lines().enumerate().step_by(3) {
            let first = line.len() - line.trim_start().len() + 1;
            for col in [first, line.len() + 1] {
                let place = format!("{}:{col}", n + 1);
                let json = compared % 2 == 1;
                let ours = veree_cli::names(&file, Some(&place), json);
                let mut args = vec!["names", at, &place];
                if json {
                    args.insert(1, "--json");
                }
                compared += 1;
                if run_all(exe, &args) != (ours.stdout, ours.stderr, ours.code) {
                    wrong.push(format!("{} {place}", path.display()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 1000, "only {compared} places compared");
}
