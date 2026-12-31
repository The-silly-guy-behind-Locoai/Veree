//! Differential test: every program in tests/golden/run and examples/ runs
//! under the interpreter, as compiled C, as WebAssembly and as JavaScript
//! (both under Node.js), and as native code. Standard output, standard
//! error and the exit code must match exactly, also when the checks that
//! `veree prove` proves are left out (if Z3 is installed). The Node.js
//! comparisons are skipped without `node`, the native one off arm64.

use std::path::{Path, PathBuf};
use veree_cli::Outcome;
use veree_diagnostics::SourceFile;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn vr_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "vr"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// The input of a program: `NAME.in` next to it, if there is one.
fn input_of(path: &Path) -> Vec<u8> {
    std::fs::read(path.with_extension("in")).unwrap_or_default()
}

/// Compile `path` to C, run the executable with `input`, and collect what
/// it printed.
fn run_compiled(file: &SourceFile, input: &[u8], work: &Path, proved: bool) -> Outcome {
    let stem = file.name.trim_end_matches(".vr");
    let stem = if proved {
        format!("{stem}_proved")
    } else {
        stem.to_string()
    };
    let c_path = work.join(format!("{stem}.c"));
    let exe_path = work.join(&stem);
    if let Err(o) = veree_cli::compile_c(file, &c_path, &exe_path, proved) {
        panic!("{}: C build failed:\n{}", file.name, o.stderr);
    }
    run_with_input(std::process::Command::new(&exe_path), input)
}

/// Run `cmd` with `input` on standard input and collect what it printed.
fn run_with_input(mut cmd: std::process::Command, input: &[u8]) -> Outcome {
    use veree_ast::tast::outside::{CLOCK_VAR, SEED_VAR, TEST_CLOCK, TEST_SEED};
    // The seed and clock the interpreter uses in tests.
    let mut child = cmd
        .env(SEED_VAR, TEST_SEED.to_string())
        .env(CLOCK_VAR, TEST_CLOCK.to_string())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {cmd:?}: {e}"));
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        // A program may stop reading early; that is not an error here.
        let _ = stdin.write_all(input);
    }
    let out = child
        .wait_with_output()
        .unwrap_or_else(|e| panic!("cannot finish {cmd:?}: {e}"));
    Outcome {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        code: out.status.code().unwrap_or(-1),
    }
}

/// How many programs all the tests here compare at once: one for each
/// processor.
struct Slots {
    free: std::sync::Mutex<usize>,
    freed: std::sync::Condvar,
}

static SLOTS: std::sync::LazyLock<Slots> = std::sync::LazyLock::new(|| Slots {
    free: std::sync::Mutex::new(std::thread::available_parallelism().map_or(2, |n| n.get())),
    freed: std::sync::Condvar::new(),
});

/// A place among them, given back also when the comparison panics.
struct Slot;

impl Slot {
    fn take() -> Slot {
        let free = SLOTS.free.lock().expect("no panic with the lock");
        let mut free = SLOTS
            .freed
            .wait_while(free, |n| *n == 0)
            .expect("no panic with the lock");
        *free -= 1;
        Slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        *SLOTS.free.lock().expect("no panic with the lock") += 1;
        SLOTS.freed.notify_one();
    }
}

/// Run every program in the interpreter and as `built` builds and runs it
/// (in a folder of the worker's own, with or without the proved checks),
/// a few at a time, and require the same outcome.
fn compare(label: &str, built: impl Fn(&SourceFile, &[u8], &Path, bool) -> Outcome + Sync) {
    let root = repo_root();
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("differential-{label}"));
    let mut files = vr_files(&root.join("tests/golden/run"));
    files.extend(vr_files(&root.join("examples")));
    files.extend(vr_files(&root.join("tests/golden/free")));
    // Programs that call C run only as C (tests/ffi.rs).
    files.retain(|p| {
        !std::fs::read_to_string(p).is_ok_and(|s| s.contains("\nextern \""))
    });
    assert!(!files.is_empty(), "no programs to compare");
    // With the proved checks left out, nothing visible may change.
    let modes: &[bool] = if have_z3() { &[false, true] } else { &[false] };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    let one = |path: &Path, work: &Path| {
        let text = std::fs::read_to_string(path).expect("program is readable");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let file = SourceFile::new(name, text).at(path);
        let input = input_of(path);
        let interpreted = veree_cli::run_input(&file, &input);
        for &proved in modes {
            let ran = built(&file, &input, work, proved);
            if interpreted != ran {
                let flag = if proved { " (--proved)" } else { "" };
                failures.lock().expect("no panic").push(format!(
                    "{}{flag}\n--- interpreter ---\n{interpreted:#?}\n--- {label} ---\n{ran:#?}",
                    path.display()
                ));
            }
        }
    };
    std::thread::scope(|s| {
        for worker in 0..4 {
            let work = work.join(worker.to_string());
            std::fs::create_dir_all(&work).expect("can create the work directory");
            let (next, files, one) = (&next, &files, &one);
            s.spawn(move || {
                while let Some(path) =
                    files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let _slot = Slot::take();
                    one(path, &work);
                }
            });
        }
    });
    let failures = failures.into_inner().expect("no panic");
    assert!(
        failures.is_empty(),
        "the interpreter and {label} disagree:\n{}",
        failures.join("\n\n")
    );
}

#[test]
fn interpreter_and_c_agree() {
    compare("C", run_compiled);
}

/// The targets compared like C, each on machines that can run it:
/// WebAssembly with its runner and JavaScript under Node.js, native code
/// for this machine, x86-64 code on an arm64 Mac, and LLVM's language
/// where clang is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Wasm,
    /// WebAssembly that gives memory back at every chance and writes
    /// over it.
    Moving,
    /// WebAssembly that makes the system calls of WASI, under Node.js.
    Wasi,
    /// Like it, giving memory back at every chance.
    MovingWasi,
    Js,
    Native,
    /// x86-64 native code on an arm64 Mac, run under Rosetta.
    X86,
    /// LLVM's language, optimized and linked by clang.
    Llvm,
}

impl Target {
    /// Whether this machine can build and run the target.
    fn available(self) -> bool {
        match self {
            Target::Native => {
                veree_codegen_native::Os::host().is_some()
                    && veree_codegen_native::Arch::host().is_some()
            }
            Target::Llvm => {
                veree_codegen_native::Os::host().is_some()
                    && std::process::Command::new("clang")
                        .arg("--version")
                        .output()
                        .is_ok_and(|o| o.status.success())
            }
            Target::X86 => {
                veree_codegen_native::Os::host() == Some(veree_codegen_native::Os::MacOs)
                    && veree_codegen_native::Arch::host() == Some(veree_codegen_native::Arch::Arm64)
                    && std::process::Command::new("arch")
                        .args(["-x86_64", "/usr/bin/true"])
                        .status()
                        .is_ok_and(|s| s.success())
            }
            Target::Wasm | Target::Moving | Target::Wasi | Target::MovingWasi | Target::Js => {
                std::process::Command::new("node")
                    .arg("--version")
                    .output()
                    .is_ok()
            }
        }
    }
}

/// Build `file` for a target, run it with `input`, and collect what it
/// printed.
fn run_built(
    target: Target,
    file: &SourceFile,
    input: &[u8],
    work: &Path,
    proved: bool,
) -> Outcome {
    let stem = file.name.trim_end_matches(".vr");
    let stem = if proved {
        format!("{stem}_proved")
    } else {
        stem.to_string()
    };
    let (built, program) = match target {
        Target::Wasm | Target::Moving => {
            let wasm = work.join(format!("{stem}.wasm"));
            let runner = work.join(format!("{stem}.wasm.mjs"));
            let collect = (target == Target::Moving).then_some(veree_codegen_wasm::Collect {
                always: true,
                fill: Some(0xdb),
            });
            let built = veree_cli::compile_wasm_with(file, &wasm, &runner, proved, collect);
            (built, runner)
        }
        Target::Wasi | Target::MovingWasi => {
            let wasm = work.join(format!("{stem}.wasm"));
            let collect = (target == Target::MovingWasi).then_some(veree_codegen_wasm::Collect {
                always: true,
                fill: Some(0xdb),
            });
            let mut cmd = std::process::Command::new("node");
            cmd.arg("--no-warnings")
                .arg(repo_root().join("tests/wasi/run.mjs"))
                .arg(&wasm);
            return match veree_cli::compile_wasi(file, &wasm, proved, collect) {
                Ok(_) => run_with_input(cmd, input),
                // Other programs and the network are not there.
                Err(o) if o.stderr.contains("for WASI cannot") => veree_cli::run_input(file, input),
                Err(o) => o,
            };
        }
        Target::Js => {
            let js = work.join(format!("{stem}.mjs"));
            (veree_cli::compile_js(file, &js, proved), js)
        }
        Target::Native | Target::X86 => {
            let asm = work.join(format!("{stem}.s"));
            let exe = work.join(&stem);
            let built = if target == Target::X86 {
                let arch = veree_codegen_native::Arch::X86_64;
                veree_cli::compile_native_for(file, &asm, &exe, proved, arch)
            } else {
                veree_cli::compile_native(file, &asm, &exe, proved)
            };
            if built.is_ok() {
                return run_with_input(std::process::Command::new(&exe), input);
            }
            (built, exe)
        }
        Target::Llvm => {
            let ll = work.join(format!("{stem}.ll"));
            let exe = work.join(&stem);
            let built = veree_cli::compile_llvm(file, &ll, &exe, proved);
            if built.is_ok() {
                return run_with_input(std::process::Command::new(&exe), input);
            }
            (built, exe)
        }
    };
    if let Err(o) = built {
        panic!("{}: {target:?} build failed:\n{}", file.name, o.stderr);
    }
    let mut cmd = std::process::Command::new("node");
    cmd.arg(&program);
    run_with_input(cmd, input)
}

/// The comparison for another target (skipped where it cannot run).
fn interpreter_and_target_agree(target: Target) {
    if !target.available() {
        eprintln!("this machine cannot run {target:?}: skipping the comparison");
        return;
    }
    compare(&format!("{target:?}"), |file, input, work, proved| {
        run_built(target, file, input, work, proved)
    });
}

#[test]
fn interpreter_and_wasm_agree() {
    interpreter_and_target_agree(Target::Wasm);
}

#[test]
fn interpreter_and_moving_wasm_agree() {
    interpreter_and_target_agree(Target::Moving);
}

#[test]
fn interpreter_and_wasi_agree() {
    interpreter_and_target_agree(Target::Wasi);
}

#[test]
fn interpreter_and_moving_wasi_agree() {
    interpreter_and_target_agree(Target::MovingWasi);
}

#[test]
fn interpreter_and_js_agree() {
    interpreter_and_target_agree(Target::Js);
}

#[test]
fn interpreter_and_native_agree() {
    interpreter_and_target_agree(Target::Native);
}

#[test]
fn interpreter_and_x86_agree() {
    interpreter_and_target_agree(Target::X86);
}

#[test]
fn interpreter_and_llvm_agree() {
    interpreter_and_target_agree(Target::Llvm);
}

fn have_z3() -> bool {
    let z3 = std::env::var("VEREE_Z3").unwrap_or_else(|_| "z3".into());
    std::process::Command::new(z3)
        .arg("-version")
        .output()
        .is_ok()
}
