//! `veree build --target js`, `wasm`, `wasi`, `native` and `llvm` in the driver: the programs of tests/golden/run and examples it builds
//! run as the interpreter runs them (under Node.js, skipped without
//! `node`; natively, only on macOS and Linux; x86-64 also on an arm64 Mac, under
//! Rosetta; LLVM only with `clang`).

use super::{copy_tree, driver, load, repo_root, run, run_all, run_with, work};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn driver_builds_javascript() {
    runs_under_node("js", "mjs");
}

#[test]
fn driver_builds_webassembly() {
    runs_under_node("wasm", "wasm.mjs");
}

#[test]
fn driver_builds_wasi_modules() {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok()
    {
        runs_like_the_interpreter("wasi", &["--target", "wasi"], "wasm");
    }
}

#[test]
fn driver_builds_native_code() {
    if veree_codegen_native::Os::host().is_some() {
        runs_like_the_interpreter("native", &["--target", "native"], "");
    }
}

/// On an arm64 Mac that has Rosetta; elsewhere the machine's own
/// processor is the only one, which the test above covers.
#[test]
fn driver_builds_x86_code() {
    let rosetta = std::process::Command::new("arch")
        .args(["-x86_64", "/usr/bin/true"])
        .status()
        .is_ok_and(|s| s.success());
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) && rosetta {
        let args = ["--target", "native", "--arch", "x86-64"];
        runs_like_the_interpreter("x86", &args, "");
    }
}

#[test]
fn driver_builds_llvm_code() {
    let clang = std::process::Command::new("clang")
        .arg("--version")
        .output()
        .is_ok();
    if clang && veree_codegen_native::Os::host().is_some() {
        runs_like_the_interpreter("llvm", &["--target", "llvm"], "");
    }
}

fn runs_under_node(target: &str, runner: &str) {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    runs_like_the_interpreter(target, &["--target", target], runner);
}

/// Build every program with `args`, in the folder `node-NAME`, and run
/// the file with extension `runner` under Node.js, or the program itself
/// when `runner` is empty. Four programs at once.
fn runs_like_the_interpreter(name: &str, args: &[&str], runner: &str) {
    let dir = work(&format!("node-{name}"));
    let mut paths: Vec<PathBuf> = Vec::new();
    for folder in ["tests/golden/run", "examples"] {
        let copy = dir.join(folder);
        copy_tree(&repo_root().join(folder), &copy);
        paths.extend(
            std::fs::read_dir(&copy)
                .expect("folder is readable")
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "vr")),
        );
    }
    paths.sort();
    driver();
    let next = AtomicUsize::new(0);
    let results: Vec<Result<(), String>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    while let Some(path) = paths.get(next.fetch_add(1, Ordering::Relaxed)) {
                        mine.extend(compare(path, args, runner));
                    }
                    mine
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a worker finishes"))
            .collect()
    });
    let wrong: Vec<&String> = results.iter().filter_map(|r| r.as_ref().err()).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    let built = results.len();
    assert!(built >= 100, "only {built} programs built");
}

/// Build and run one program; `None` when the driver does not build it.
fn compare(path: &Path, args: &[&str], runner: &str) -> Option<Result<(), String>> {
    let mut command = vec!["build"];
    command.extend(args);
    command.push(path.to_str().unwrap());
    if !run(driver(), &command).starts_with("built ") {
        return None;
    }
    let input = std::fs::read(path.with_extension("in")).unwrap_or_default();
    let module = path.with_extension(runner);
    let ours = if runner.is_empty() {
        run_with(&module, &[], &input)
    } else if runner == "wasm" {
        let wasi = repo_root().join("tests/wasi/run.mjs");
        let args = [
            "--no-warnings",
            wasi.to_str().unwrap(),
            module.to_str().unwrap(),
        ];
        run_with(Path::new("node"), &args, &input)
    } else {
        run_with(Path::new("node"), &[module.to_str().unwrap()], &input)
    };
    let theirs = veree_cli::run_input(&load(path), &input);
    if (ours.0.as_str(), ours.1.as_str(), ours.2)
        == (theirs.stdout.as_str(), theirs.stderr.as_str(), theirs.code)
    {
        return Some(Ok(()));
    }
    Some(Err(format!(
        "{}: code {}, stdout {:?}, stderr {:?}; the interpreter: code {}, stdout {:?}, stderr {:?}",
        path.display(),
        ours.2,
        ours.0,
        ours.1,
        theirs.code,
        theirs.stdout,
        theirs.stderr
    )))
}

/// The driver builds itself to JavaScript; under Node.js that module
/// builds the driver to the same JavaScript (a fixed point).
#[test]
fn driver_builds_itself_to_javascript() {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let exe = driver();
    let dir = work("itself-js");
    copy_tree(&repo_root().join("selfhost"), &dir);
    let source = dir.join("veree.vr");
    let said = run(exe, &["build", "--target", "js", source.to_str().unwrap()]);
    assert!(said.starts_with("built "), "{said}");
    let module = dir.join("veree.mjs");
    let first = dir.join("first.mjs");
    std::fs::rename(&module, &first).expect("the module is moved");
    let (out, err, code) = run_with(
        Path::new("node"),
        &[
            first.to_str().unwrap(),
            "build",
            "--target",
            "js",
            source.to_str().unwrap(),
        ],
        b"",
    );
    assert_eq!(code, 0, "{out}{err}");
    let read = |p: &Path| std::fs::read_to_string(p).expect("a module");
    assert!(read(&first) == read(&module), "the two builds differ");
}

/// `veree build --target web` in the driver writes the pages of
/// tests/golden/web and examples with the same head and style sheet as
/// Rust's, and the test driver draws both the same after each action.
#[test]
fn driver_builds_pages_like_rust() {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let exe = driver();
    let dir = work("pages");
    let page_driver = dir.join("driver.mjs");
    let mut pages = Vec::new();
    for folder in ["tests/golden/web", "tests/golden/build", "examples"] {
        let copy = dir.join(folder);
        copy_tree(&repo_root().join(folder), &copy);
        for e in std::fs::read_dir(&copy)
            .expect("folder is readable")
            .flatten()
        {
            let path = e.path();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if path.extension().is_some_and(|e| e == "vr") && text.contains("\nview App") {
                pages.push(path);
            }
        }
    }
    std::fs::write(&page_driver, veree_codegen_web::DRIVER).expect("the driver is written");
    pages.sort();
    let mut wrong = Vec::new();
    for path in &pages {
        let (out, err, _) = run_all(exe, &["build", "--target", "web", path.to_str().unwrap()]);
        let said = out + &err;
        let html = path.with_extension("html");
        let ours = std::fs::read_to_string(&html).unwrap_or_default();
        let theirs_path = path.with_extension("rust.html");
        let theirs = match veree_cli::compile_web(&load(path), &theirs_path) {
            Ok(()) => std::fs::read_to_string(&theirs_path).expect("Rust's page"),
            Err(o) => {
                // No page to draw, or a check not proved at `@level proved`.
                let both = |code: &str| said.contains(code) && o.stderr.contains(code);
                if !both("V0153") && !both("V0300") {
                    wrong.push(format!("{}: {said} / {}", path.display(), o.stderr));
                }
                continue;
            }
        };
        let head = |page: &str| page.split("<script").next().unwrap_or("").to_string();
        if head(&ours) != head(&theirs) {
            wrong.push(format!(
                "{}: the head differs:\n{}",
                path.display(),
                head(&ours)
            ));
            continue;
        }
        let actions = path.with_extension("do");
        let drawn = |page: &Path| {
            let mut args = vec![page_driver.to_str().unwrap(), page.to_str().unwrap()];
            if actions.exists() {
                args.push(actions.to_str().unwrap());
            }
            run_with(Path::new("node"), &args, b"")
        };
        let (a, b) = (drawn(&html), drawn(&theirs_path));
        if a != b {
            wrong.push(format!(
                "{}: drawn {a:?}; Rust's page: {b:?}",
                path.display()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(pages.len() >= 7, "only {} pages", pages.len());
}
