//! Golden tests for the tooling around programs: `veri test`, packages,
//! `veri publish`, and record and replay.

use veri_cli::Outcome;
use veri_diagnostics::SourceFile;

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(path: &std::path::Path) -> SourceFile {
    let text = std::fs::read_to_string(path).expect("golden file is readable");
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    SourceFile::new(name, text).at(path)
}

fn show(o: &Outcome) -> String {
    let mut s = String::new();
    if !o.stdout.is_empty() {
        s.push_str(&o.stdout);
    }
    if !o.stderr.is_empty() {
        s.push_str("--- stderr ---\n");
        s.push_str(&o.stderr);
    }
    if o.code != 0 {
        s.push_str(&format!("--- exit code {} ---\n", o.code));
    }
    s
}

/// `veri replay`: each trace in tests/golden/replay against the program
/// as it is now.
#[test]
fn replay() {
    insta::glob!("../../../tests/golden", "replay/*.trace", |path| {
        insta::assert_snapshot!(show(&veri_cli::replay_trace(path)));
    });
}

/// `veri run --record`: the trace a run writes, which then replays.
#[test]
fn record() {
    let dir = repo_root().join("tests/golden/replay");
    let trace = dir.join("greet.recorded");
    let program = load(&dir.join("greet.vr"));
    let run = veri_cli::run_recording(
        &program,
        &trace,
        &mut &b"Ana\nBob\n"[..],
        &mut Vec::new(),
        veri_interp::Outside::test(),
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    insta::assert_snapshot!(std::fs::read_to_string(&trace).expect("the trace is written"));
    let replayed = veri_cli::replay_trace(&trace);
    assert_eq!(replayed.code, 0, "{}", replayed.stderr);
}

/// The example trace replays: examples/guestbook.trace is a recording of
/// examples/guestbook.vr on guestbook.in.
#[test]
fn example_trace_replays() {
    let replayed = veri_cli::replay_trace(&repo_root().join("examples/guestbook.trace"));
    assert_eq!(replayed.code, 0, "{}", replayed.stderr);
}

/// Packages: each tests/golden/package/*/main.vr with its veri.toml,
/// checked and then run.
#[test]
fn package() {
    insta::glob!("../../../tests/golden", "package/*/main.vr", |path| {
        let file = load(path);
        let checked = veri_cli::check(&file, false);
        let shown = if checked.code == 0 {
            show(&veri_cli::run(&file))
        } else {
            show(&checked)
        };
        insta::assert_snapshot!(shown);
    });
}

/// The example package: examples/packages/receipt uses currency.
#[test]
fn package_example() {
    let path = repo_root().join("examples/packages/receipt/main.vr");
    insta::assert_snapshot!(show(&veri_cli::run(&load(&path))));
}

/// `veri publish`: each tests/golden/publish/NAME has the package as it
/// is now (`now/`) and, unless it is a first release, as it was released
/// (`release/`). The test publishes a copy and shows the output and the
/// manifest afterwards.
#[test]
fn publish() {
    let z3 = std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_ok();
    if !z3 {
        eprintln!("skipping publish tests: z3 is not installed");
        return;
    }
    let cases = repo_root().join("tests/golden/publish");
    let mut names: Vec<_> = std::fs::read_dir(&cases)
        .expect("tests/golden/publish exists")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        let dir = std::env::temp_dir().join(format!("veri-publish-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy(&cases.join(&name).join("now"), &dir);
        let release = cases.join(&name).join("release");
        if release.exists() {
            copy(&release, &dir.join(".veri/release"));
        }
        let outcome = veri_cli::publish(&dir);
        let manifest = std::fs::read_to_string(dir.join("veri.toml")).expect("a manifest");
        let shown = format!("{}--- veri.toml ---\n{manifest}", show(&outcome));
        insta::assert_snapshot!(format!("publish_{name}"), shown);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("can make the folder");
    for e in std::fs::read_dir(from).expect("readable").flatten() {
        let target = to.join(e.file_name());
        if e.path().is_dir() {
            copy(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).expect("can copy");
        }
    }
}

/// `veri test`: the examples and `test` blocks of each
/// tests/golden/test/*.vr.
#[test]
fn test() {
    insta::glob!("../../../tests/golden", "test/*.vr", |path| {
        insta::assert_snapshot!(show(&veri_cli::test_found(&load(path))));
    });
}

/// `veri new`: the files it writes, and that the new package checks,
/// passes its tests and publishes; a name that is not snake case and a
/// folder that exists are refused.
#[test]
fn new() {
    let parent = std::env::temp_dir().join(format!("veri-new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&parent);
    std::fs::create_dir_all(&parent).expect("a temporary folder");
    let dir = parent.join("my_tool");
    let created = veri_cli::new_package(&dir);
    assert_eq!(created.code, 0, "{}", created.stderr);
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).expect("a written file");
    let main = SourceFile::new(dir.join("main.vr").display().to_string(), read("main.vr"));
    assert_eq!(veri_cli::check(&main, false).code, 0);
    assert_eq!(veri_cli::test_found(&main).code, 0);
    assert_eq!(veri_cli::publish(&dir).code, 0);
    let again = veri_cli::new_package(&dir);
    let bad = veri_cli::new_package(&parent.join("My-Tool"));
    let shown = format!(
        "--- veri.toml ---\n{}--- main.vr ---\n{}--- again ---\n{}--- bad name ---\n{}",
        read("veri.toml"),
        read("main.vr"),
        again.stderr.replace(&parent.display().to_string(), "<dir>"),
        bad.stderr,
    );
    insta::assert_snapshot!(shown);
    let _ = std::fs::remove_dir_all(&parent);
}

/// `veri check --explore` on each tests/golden/explore/*.vr, with the
/// default limits.
#[test]
fn explore() {
    insta::glob!("../../../tests/golden", "explore/*.vr", |path| {
        let outcome = veri_cli::explore(&load(path), veri_cli::DEFAULT_LIMITS);
        insta::assert_snapshot!(show(&outcome));
    });
}

/// Programs written as JSON trees, read back by `veri fmt --from-json`.
#[test]
fn json() {
    insta::glob!("../../../tests/golden", "json/*.json", |path| {
        let shown = match veri_cli::from_json(&load(path)) {
            Ok(text) => text,
            Err(o) => show(&o),
        };
        insta::assert_snapshot!(shown);
    });
}

/// Every program in the repository that parses survives the trip to JSON
/// and back unchanged.
#[test]
fn json_round_trip() {
    let mut files = Vec::new();
    for dir in ["tests/golden", "examples"] {
        collect_vr(&repo_root().join(dir), &mut files);
    }
    assert!(files.len() > 100, "found the programs");
    for path in files {
        let text = std::fs::read_to_string(&path).expect("program is readable");
        let Ok(ast) = veri_parser::parse(&text) else {
            continue;
        };
        let json = veri_ast::json::to_json(&ast);
        let back = veri_ast::json::from_json(&json)
            .unwrap_or_else(|e| panic!("{} reads back: {e}", path.display()));
        assert_eq!(
            veri_fmt::format_ast(&back),
            veri_fmt::format_ast(&ast),
            "{} changed on the way through JSON",
            path.display()
        );
    }
}

fn collect_vr(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir)
        .expect("folder is readable")
        .flatten()
    {
        let path = entry.path();
        if path.is_dir() {
            collect_vr(&path, out);
        } else if path.extension().is_some_and(|e| e == "vr") {
            out.push(path);
        }
    }
}

/// `veri ast --spans` ends each node's line with its span.
#[test]
fn ast_spans() {
    let file = load(&repo_root().join("examples/fib.vr"));
    insta::assert_snapshot!(show(&veri_cli::ast_spans(&file)));
}

/// A second proof run takes every answer from the proof cache: it reports
/// exactly what the first did with a solver that cannot answer anything.
#[test]
fn proof_cache() {
    let z3 = std::env::var("VERI_Z3").unwrap_or_else(|_| "z3".into());
    if std::process::Command::new(&z3)
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("skipping the proof cache test: no z3");
        return;
    }
    let dir = std::env::temp_dir().join(format!("veri-proof-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Answers its version like Z3 and nothing else.
    let mute = dir.join("mute-z3");
    std::fs::write(
        &mute,
        format!("#!/bin/sh\nif [ \"$1\" = --version ]; then exec {z3} --version; fi\nexit 1\n"),
    )
    .unwrap();
    std::process::Command::new("chmod")
        .arg("+x")
        .arg(&mute)
        .status()
        .unwrap();
    let file = repo_root().join("tests/golden/prove/fail_invariant.vr");
    let prove = |solver: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_veri"))
            .args(["prove", "--json"])
            .arg(&file)
            .env("VERI_PROOF_CACHE", dir.join("answers"))
            .env("VERI_Z3", solver)
            .output()
            .unwrap()
    };
    let first = prove(std::path::Path::new(&z3));
    let second = prove(&mute);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(String::from_utf8_lossy(&first.stdout).contains("V0300"));
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.status.code(), second.status.code());
}
