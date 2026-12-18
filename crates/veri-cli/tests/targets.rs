//! Golden tests for the targets run outside the compiler: every `.vr`
//! file in tests/golden/wasm, tests/golden/js and tests/golden/native is
//! built for that target and run, and what it printed is snapshotted.
//! Each is skipped on machines that cannot run it.

use veri_cli::Outcome;
use veri_diagnostics::SourceFile;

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

#[test]
fn js() {
    node_target("js");
}

/// Programs in tests/golden/native built as native code and run (skipped
/// where native code cannot be made).
#[test]
fn native() {
    if veri_codegen_native::Os::host().is_none() {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("native");
    std::fs::create_dir_all(&work).expect("make a work directory");
    insta::glob!("../../../tests/golden", "native/*.vr", |path| {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("prog");
        let (asm, exe) = (work.join(format!("{stem}.s")), work.join(stem));
        let shown = match veri_cli::compile_native(&load(path), &asm, &exe, false) {
            Ok(_) => {
                let out = std::process::Command::new(&exe)
                    .output()
                    .expect("program runs");
                show(&veri_cli::Outcome {
                    stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                    code: out.status.code().unwrap_or(-1),
                })
            }
            Err(o) => show(&o),
        };
        insta::assert_snapshot!(shown);
    });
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
                veri_cli::compile_wasm(&load(path), &wasm, &runner, false),
                runner,
            )
        } else {
            let js = work.join(format!("{stem}.mjs"));
            (veri_cli::compile_js(&load(path), &js, false), js)
        };
        let shown = match built {
            Ok(_) => {
                let out = std::process::Command::new("node")
                    .arg(&script)
                    .output()
                    .expect("node runs");
                let outcome = veri_cli::Outcome {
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
