//! The compiler written in Veri (selfhost/compiler.vr) compiles itself.
//!
//! The Rust compiler builds it once; that build compiles the compiler's
//! own source to C, which `cc` builds into a second compiler. The second
//! compiler must then write exactly the same C for its own source (a
//! fixed point), and must build a checker (selfhost/checker.vr) that
//! agrees with veri-check. From there on the Rust compiler is needed
//! only to start.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use veri_diagnostics::SourceFile;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(path: &Path) -> SourceFile {
    let text = std::fs::read_to_string(path).expect("source is readable");
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    SourceFile::new(name, text).at(path)
}

fn work() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bootstrap");
    std::fs::create_dir_all(&dir).expect("make a work directory");
    dir
}

/// A program of selfhost/ as the stages in Veri read it.
fn bundle(name: &str) -> String {
    let file = load(&repo_root().join(format!("selfhost/{name}.vr")));
    veri_cli::program_bundle(&file)
        .expect("the program loads")
        .0
}

/// What `exe` prints for `input`, which it must accept.
fn run(exe: &Path, input: &str) -> String {
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program runs");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(input.as_bytes())
        .expect("input is written");
    let out = child.wait_with_output().expect("the program finishes");
    assert!(
        out.status.success(),
        "{} failed: {}",
        exe.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Build C written by the compiler in Veri, after the C runtime.
fn build_c(c: &str, name: &str) -> PathBuf {
    let dir = work();
    let (c_path, exe) = (dir.join(format!("{name}.c")), dir.join(name));
    let text = format!(
        "{}{}{}\n{c}",
        veri_codegen_c::RUNTIME,
        veri_codegen_c::RUNTIME_TEXT,
        veri_codegen_c::RUNTIME_OUTSIDE
    );
    std::fs::write(&c_path, text).expect("write the C");
    let cc = Command::new("cc")
        .args(["-std=c11", "-O2", "-w", "-o"])
        .arg(&exe)
        .arg(&c_path)
        .arg("-lm")
        .output()
        .expect("cc runs");
    assert!(
        cc.status.success(),
        "{name}: the C does not build:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    exe
}

#[test]
fn compiler_in_veri_compiles_itself() {
    let dir = work();
    let first = dir.join("compiler-rust");
    let source = load(&repo_root().join("selfhost/compiler.vr"));
    if let Err(o) = veri_cli::compile_c(&source, &dir.join("compiler-rust.c"), &first, false) {
        panic!("selfhost/compiler.vr does not build:\n{}", o.stderr);
    }
    let compiler = bundle("compiler");
    let own = run(&first, &compiler);
    assert!(
        own.contains("int main(void)"),
        "the compiler does not compile itself: {}",
        own.lines().next().unwrap_or("")
    );
    let second = build_c(&own, "compiler-veri");
    assert!(
        run(&second, &compiler) == own,
        "the compiler built by itself writes different C for itself"
    );
    // The second compiler builds the checker, which agrees with veri-check.
    let checker = build_c(&run(&second, &bundle("checker")), "checker-veri");
    for file in [
        "examples/evaluate.vr",
        "examples/shapes.vr",
        "tests/golden/check/err_module_private.vr",
        "tests/golden/check/err_borrow_twice.vr",
        "selfhost/checker.vr",
    ] {
        let program = load(&repo_root().join(file));
        let (input, expected) = veri_cli::program_bundle(&program).expect("the program loads");
        assert_eq!(run(&checker, &input), expected, "{file}");
    }
}
