//! Golden tests for the targets run outside the compiler: every `.vr`
//! file in tests/golden/wasm, tests/golden/wasi, tests/golden/js, tests/golden/native and
//! tests/golden/threads is built for that target and run, and what it
//! printed is snapshotted. Each is skipped on machines that cannot run it.

use veree_cli::Outcome;
use veree_diagnostics::SourceFile;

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

#[test]
fn wasm() {
    node_target("wasm");
}

/// Modules that make WASI's system calls, in a folder that is the only
/// one they are given (tests/wasi/run.mjs).
#[test]
fn wasi() {
    if !have_node() {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("wasi");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let runner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/wasi/run.mjs");
    insta::glob!("../../../tests/golden", "wasi/*.vr", |path| {
        let wasm = work.join("program.wasm");
        let shown = match veree_cli::compile_wasi(&load(path), &wasm, false, None) {
            Ok(_) => {
                let bytes = std::fs::read(&wasm).expect("the module is written");
                let host = b"\x04veree\x05print";
                assert!(!bytes.windows(host.len()).any(|w| w == host));
                let out = test_env(std::process::Command::new("node"))
                    .args(["--no-warnings", "--"])
                    .arg(&runner)
                    .arg("program.wasm")
                    .env("VEREE_WASI_FOLDERS", ".")
                    .current_dir(&work)
                    .output()
                    .expect("node runs");
                show(&veree_cli::Outcome {
                    stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                    code: out.status.code().unwrap_or(-1),
                })
            }
            Err(o) => show(&o),
        };
        insta::assert_snapshot!("wasi", shown);
    });
}

#[test]
fn js() {
    node_target("js");
}

/// Programs in tests/golden/native built as native code and run (skipped
/// where native code cannot be made). On an arm64 Mac that runs x86-64
/// code (Rosetta), the x86-64 build must print the same, and so must the
/// build through LLVM where clang is.
#[test]
fn native() {
    use veree_codegen_native::{Arch, Os};
    let Some(host) = Arch::host().filter(|_| Os::host().is_some()) else {
        return;
    };
    let other = Os::host() == Some(Os::MacOs)
        && host == Arch::Arm64
        && std::process::Command::new("arch")
            .args(["-x86_64", "/usr/bin/true"])
            .status()
            .is_ok_and(|s| s.success());
    let clang = std::process::Command::new("clang")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("native");
    std::fs::create_dir_all(&work).expect("make a work directory");
    insta::glob!("../../../tests/golden", "native/*.vr", |path| {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("prog");
        let shown = native_run(path, &work.join(stem), host);
        if other {
            let x86 = native_run(path, &work.join(format!("{stem}_x86")), Arch::X86_64);
            assert_eq!(x86, shown, "{stem}: x86-64 differs from {}", host.name());
        }
        if clang {
            let exe = work.join(format!("{stem}_llvm"));
            let llvm = match veree_cli::compile_llvm(
                &load(path),
                &exe.with_extension("ll"),
                &exe,
                false,
            ) {
                Ok(_) => ran(&exe),
                Err(o) => show(&o),
            };
            assert_eq!(llvm, shown, "{stem}: LLVM differs from {}", host.name());
        }
        insta::assert_snapshot!(shown);
    });
}

/// Build the program at `path` as native code for `arch` into `exe`, run
/// it, and show what it printed.
fn native_run(
    path: &std::path::Path,
    exe: &std::path::Path,
    arch: veree_codegen_native::Arch,
) -> String {
    let asm = exe.with_extension("s");
    match veree_cli::compile_native_for(&load(path), &asm, exe, false, arch) {
        Ok(_) => ran(exe),
        Err(o) => show(&o),
    }
}

/// Run the program `exe` and show what it printed.
fn ran(exe: &std::path::Path) -> String {
    let out = test_env(std::process::Command::new(exe))
        .output()
        .expect("program runs");
    show(&veree_cli::Outcome {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        code: out.status.code().unwrap_or(-1),
    })
}

/// Programs in tests/golden/TARGET built for a node target (`wasm` or
/// `js`) and run with Node.js (skipped without `node`).
fn node_target(target: &str) {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(target);
    std::fs::create_dir_all(&work).expect("make a work directory");
    insta::glob!("../../../tests/golden", &format!("{target}/*.vr"), |path| {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("prog");
        let (built, script) = if target == "wasm" {
            let wasm = work.join(format!("{stem}.wasm"));
            let runner = work.join(format!("{stem}.wasm.mjs"));
            (
                veree_cli::compile_wasm(&load(path), &wasm, &runner, false),
                runner,
            )
        } else {
            let js = work.join(format!("{stem}.mjs"));
            (veree_cli::compile_js(&load(path), &js, false), js)
        };
        let shown = match built {
            Ok(_) => {
                let out = test_env(std::process::Command::new("node"))
                    .arg(&script)
                    .output()
                    .expect("node runs");
                let outcome = veree_cli::Outcome {
                    stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                    code: out.status.code().unwrap_or(-1),
                };
                show(&outcome)
            }
            Err(o) => show(&o),
        };
        // Named for the target: golden__wasm@NAME.vr, golden__js@NAME.vr.
        insta::assert_snapshot!(target, shown);
    });
}

fn have_node() -> bool {
    std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok()
}

/// Build `path` as a page and run it with the DOM driver, following the
/// actions in NAME.do next to it.
fn drive_page(path: &std::path::Path, work: &std::path::Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("page");
    let html = work.join(format!("{stem}.html"));
    let driver = work.join("driver.mjs");
    std::fs::write(&driver, veree_codegen_web::DRIVER).expect("write the driver");
    match veree_cli::compile_web(&load(path), &html) {
        Ok(()) => {
            let mut cmd = test_env(std::process::Command::new("node"));
            cmd.arg(&driver).arg(&html);
            let actions = path.with_extension("do");
            if actions.exists() {
                cmd.arg(actions);
            }
            let out = cmd.output().expect("node runs");
            show(&veree_cli::Outcome {
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                code: out.status.code().unwrap_or(-1),
            })
        }
        Err(o) => show(&o),
    }
}

/// Pages in tests/golden/web, built and clicked through (skipped without
/// `node`).
#[test]
fn web() {
    if !have_node() {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("web");
    std::fs::create_dir_all(&work).expect("make a work directory");
    insta::glob!("../../../tests/golden", "web/*.vr", |path| {
        insta::assert_snapshot!(drive_page(path, &work));
    });
}

/// Every example with a `view App` also builds as a page that works.
#[test]
fn example_pages() {
    if !have_node() {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("example_pages");
    std::fs::create_dir_all(&work).expect("make a work directory");
    insta::glob!("../../../examples", "*.vr", |path| {
        let text = std::fs::read_to_string(path).expect("example is readable");
        if text.contains("\nview App():") {
            insta::assert_snapshot!(drive_page(path, &work));
        }
    });
}

/// Differential: every page of tests/golden/web and of the examples, drawn
/// and clicked through by the interpreter, prints what the page does in
/// Node.js.
#[test]
fn views_agree_with_pages() {
    if !have_node() {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("views_agree");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let mut paths = Vec::new();
    for dir in ["tests/golden/web", "examples"] {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(dir);
        for entry in std::fs::read_dir(dir).expect("a folder of programs") {
            let path = entry.expect("an entry").path();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if path.extension().is_some_and(|e| e == "vr") && text.contains("\nview ") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    let mut wrong = Vec::new();
    for path in &paths {
        let actions = std::fs::read_to_string(path.with_extension("do")).unwrap_or_default();
        let ours = show(&veree_cli::drive_views(&load(path), &actions));
        let page = drive_page(path, &work);
        if ours != page {
            wrong.push(format!(
                "{}:\n{ours}\n--- the page ---\n{page}",
                path.display()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(paths.len() >= 8, "only {} pages", paths.len());
}

/// A `--proved` JavaScript build puts on numbers the functions of
/// tests/golden/run/numbers.vr proved to fit them, and only those.
#[test]
fn js_numbers() {
    let z3 = std::process::Command::new("z3").arg("-version").output();
    if !z3.is_ok_and(|o| o.status.success()) {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("js_numbers");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/run/numbers.vr");
    let js = work.join("numbers.mjs");
    veree_cli::compile_js(&load(&path), &js, true).expect("it builds");
    let text = std::fs::read_to_string(&js).expect("the module");
    let on_numbers: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("function vn_"))
        .filter_map(|l| l.split('(').next())
        .collect();
    assert_eq!(
        on_numbers,
        ["quotient", "digits", "sum_odd_below", "is_small", "sign"]
    );
}

/// A command with the seed and clock the interpreter uses in tests.
fn test_env(mut cmd: std::process::Command) -> std::process::Command {
    use veree_ast::tast::outside::{CLOCK_VAR, SEED_VAR, TEST_CLOCK, TEST_SEED};
    cmd.env(SEED_VAR, TEST_SEED.to_string())
        .env(CLOCK_VAR, TEST_CLOCK.to_string());
    cmd
}

/// Programs in tests/golden/threads built as C with every task on a
/// thread of its own (`--threads`) and run.
#[test]
fn threads() {
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("threads");
    std::fs::create_dir_all(&work).expect("make a work directory");
    insta::glob!("../../../tests/golden", "threads/*.vr", |path| {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("prog");
        insta::assert_snapshot!(threaded(path, &work.join(stem), None));
    });
}

/// Every golden run program and example with tasks, built with
/// `--threads`: where `veree check --explore` finds no order that changes
/// the result, each run (on many threads, and on one) prints what the
/// interpreter prints.
#[test]
fn threaded_programs_agree() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("threaded");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let mut checked = 0;
    for folder in ["tests/golden/run", "examples"] {
        let mut paths: Vec<_> = std::fs::read_dir(root.join(folder))
            .expect("folder is readable")
            .map(|e| e.expect("entry").path())
            .filter(|p| p.extension().is_some_and(|x| x == "vr"))
            .collect();
        paths.sort();
        for path in paths {
            let file = load(&path);
            if !file.text.contains("spawn:") {
                continue;
            }
            let explored = veree_cli::explore(&file, veree_cli::DEFAULT_LIMITS);
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("prog");
            let exe = work.join(stem);
            let first = threaded(&path, &exe, None);
            if explored.code != 0 {
                continue;
            }
            let want = show(&veree_cli::run_input(&file, b""));
            assert_eq!(first, want, "{stem}: threads differ from the interpreter");
            for max in [None, Some(1), Some(64)] {
                assert_eq!(
                    ran_with(&exe, max),
                    want,
                    "{stem}: run with {max:?} threads"
                );
            }
            checked += 1;
        }
    }
    assert!(
        checked >= 3,
        "only {checked} programs with tasks were compared"
    );
}

/// Build the program at `path` as C with tasks on threads into `exe` and
/// run it, with at most `max` threads.
fn threaded(path: &std::path::Path, exe: &std::path::Path, max: Option<u32>) -> String {
    let c = exe.with_extension("c");
    match veree_cli::compile_c_with(&load(path), &c, exe, false, None, true) {
        Ok(_) => ran_with(exe, max),
        Err(o) => show(&o),
    }
}

fn ran_with(exe: &std::path::Path, max: Option<u32>) -> String {
    let mut cmd = test_env(std::process::Command::new(exe));
    if let Some(n) = max {
        cmd.env("VEREE_THREADS_MAX", n.to_string());
    }
    let out = cmd.output().expect("program runs");
    show(&veree_cli::Outcome {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        code: out.status.code().unwrap_or(-1),
    })
}
