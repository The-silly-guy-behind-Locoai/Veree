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
    // `new --web`: the same files.
    assert_eq!(run_in(&root, &["new", "--web", "my_site"]).2, 0);
    assert_eq!(veree_cli::new_web_package(&root.join("rust_site")).code, 0);
    for file in ["main.vr", "theme.vr", ".gitignore"] {
        let read = |dir: &str| std::fs::read_to_string(root.join(dir).join(file)).unwrap();
        assert_eq!(read("my_site"), read("rust_site"), "{file}");
    }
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
    // `new` ignores what `fetch` will write, as Rust's does.
    let ignored = |dir: &str| std::fs::read_to_string(root.join(dir).join(".gitignore")).unwrap();
    assert_eq!(ignored("my_tool"), ignored("rust_tool"));
    let (_, err, code) = run_in(&root, &["fetch"]);
    assert_eq!(code, 1);
    assert!(err.contains("does not have `veree fetch`"), "{err}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Git dependencies and lock files are read, and refused, as Rust does:
/// each manifest and lock file beside one program.
#[test]
fn driver_reads_git_manifests_like_rust() {
    let root = std::env::temp_dir().join(format!("veree-driver-git-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, text: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |name: &str, deps: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[deps]\n{deps}")
    };
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let entry = |name: &str, git: &str, asked: &str| {
        format!(
            "[[package]]\nname = \"{name}\"\ngit = \"{git}\"\ncommit = \"{commit}\"\nsha256 = \"{commit}{}\"\nasked = [{asked}]\n",
            &commit[..24]
        )
    };
    let folder = format!(".veree/packages/greet-{}", &commit[..12]);
    write(
        "main.vr",
        "use greet.hello\n\nfn main(): print(hello.text())\n",
    );
    write(
        &format!("{folder}/hello.vr"),
        "module greet.hello\n\npub fn text() -> Str:\n    examples: text() == \"hi\"\n    \"hi\"\n",
    );
    let h = "https://h/greet";
    let dep = |fields: &str| format!("greet = {{ {fields} }}\n");
    let branch = dep(&format!("git = \"{h}\""));
    let locked = entry("greet", h, "\"branch\"");
    let mut cases: Vec<(String, String, String)> = [
        "git = \"-x\"",
        "git = \"ext::sh\"",
        "git = \"git@-o:a\"",
        "git = \"ssh://me@-o/a\"",
        "git = \"file://here\"",
        "git = \"https://h/a\", tag = \"-x\"",
        "git = \"https://h/a\", tag = \"\"",
        "git = \"https://h/a\", rev = \"abc\"",
        "git = \"https://h/a\", tag = \"v1\", rev = \"abcdefa\"",
        "path = \"x\", rev = \"abcdefa\"",
        "effects = []",
        "git = [\"a\"]",
        "url = \"a\"",
    ]
    .iter()
    .map(|f| (dep(f), String::new(), String::new()))
    .collect();
    cases.push((
        "Greet = { git = \"https://h/a\" }\n".into(),
        String::new(),
        String::new(),
    ));
    let own = manifest("greet", "");
    for lock in [
        String::new(),
        locked.clone(),
        locked.replace('\n', "\r\n"),
        format!("{locked}{locked}"),
        entry("greet", h, "\"tag v1\", \"branch\""),
        entry("greet", h, "\"tag v1\""),
        entry("greet", h, ""),
        locked.replace(commit, "../.."),
        locked.replace("asked", "other"),
        "name = \"greet\"\n".into(),
        "# nothing\n[[package]]\n".into(),
    ] {
        cases.push((branch.clone(), lock, own.clone()));
    }
    // A fetched package's own dependencies.
    for deps in [
        "x = { path = \"../..\" }\n",
        "x = { path = \"/etc\" }\n",
        "x = { path = \"sub\" }\n",
        "x = { git = \"file:///tmp/x\" }\n",
        "greet = { git = \"https://h/greet\", tag = \"v2\" }\n",
    ] {
        cases.push((branch.clone(), locked.clone(), manifest("greet", deps)));
    }
    let main = root.join("main.vr");
    for (deps, lock, own) in cases {
        write("veree.toml", &manifest("app", &deps));
        write("veree.lock", &lock);
        write(&format!("{folder}/veree.toml"), &own);
        let file = load(&main);
        let theirs = veree_cli::check(&file, false);
        let (_, ours, code) = run_in(&root, &["check", "main.vr"]);
        assert_eq!(
            (ours, code),
            (theirs.stderr, theirs.code),
            "{deps}{lock}{own}"
        );
    }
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
