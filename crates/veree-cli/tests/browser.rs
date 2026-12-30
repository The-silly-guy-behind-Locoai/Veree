//! Pages in a real browser engine: WebKit, which macOS has as a library.
//! Every page of tests/golden/web and the examples, loaded without a
//! window and clicked through by its `.do` file, must show what the
//! interpreter shows (veree-interp src/page.rs), as the stand-in for the
//! DOM does under Node.js (targets.rs). Elsewhere the test is skipped.

use std::path::{Path, PathBuf};
use std::process::Command;
use veree_diagnostics::SourceFile;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn pages() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in ["tests/golden/web", "examples"] {
        for entry in std::fs::read_dir(root().join(dir)).expect("a folder of programs") {
            let path = entry.expect("an entry").path();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if path.extension().is_some_and(|e| e == "vr") && text.contains("\nview App():") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// The program that loads a page, if this machine can build it.
fn webkit(work: &Path) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let exe = work.join("webkit");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/browser/webkit.m");
    let built = Command::new("cc")
        .args(["-fobjc-arc", "-framework", "Cocoa", "-framework", "WebKit"])
        .arg("-o")
        .arg(&exe)
        .arg(source)
        .output()
        .ok()?;
    let errors = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{errors}");
    Some(exe)
}

#[test]
fn pages_work_in_webkit() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("browser");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let Some(exe) = webkit(&work) else {
        eprintln!("skipped: WebKit is tested on macOS");
        return;
    };
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/browser/driver.js");
    let pages = pages();
    let mut wrong = Vec::new();
    for path in &pages {
        let name = path
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        let file =
            SourceFile::new(name.clone(), std::fs::read_to_string(path).expect("read")).at(path);
        let stem = path.file_stem().expect("a file name").to_string_lossy();
        let html = work.join(format!("{stem}.html"));
        if let Err(o) = veree_cli::compile_web(&file, &html) {
            wrong.push(format!("{name}: {}", o.stderr));
            continue;
        }
        let actions = path.with_extension("do");
        let mut run = Command::new(&exe);
        run.arg(&html).arg(&script);
        if actions.exists() {
            run.arg(&actions);
        }
        let out = run.output().expect("WebKit runs");
        let shown = String::from_utf8_lossy(&out.stdout);
        let errors = String::from_utf8_lossy(&out.stderr);
        let doing = std::fs::read_to_string(&actions).unwrap_or_default();
        let expected = veree_cli::drive_views(&file, &doing);
        if !out.status.success() || shown != expected.stdout {
            wrong.push(format!(
                "{name}:\n{}\n--- WebKit ---\n{shown}{errors}",
                expected.stdout
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(pages.len() >= 7, "only {} pages", pages.len());
}
