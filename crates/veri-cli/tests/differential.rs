//! Differential test: every program in tests/golden/run and examples/ runs
//! under the interpreter and as compiled C. Standard output, standard
//! error and the exit code must match exactly, also when the checks that
//! `veri prove` proves are left out of the C code (if Z3 is installed).

use std::path::{Path, PathBuf};
use veri_cli::Outcome;
use veri_diagnostics::SourceFile;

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
    if let Err(o) = veri_cli::compile_c(file, &c_path, &exe_path, proved) {
        panic!("{}: C build failed:\n{}", file.name, o.stderr);
    }
    let mut child = std::process::Command::new(&exe_path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", exe_path.display()));
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        // A program may stop reading early; that is not an error here.
        let _ = stdin.write_all(input);
    }
    let out = child
        .wait_with_output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", exe_path.display()));
    Outcome {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        code: out.status.code().unwrap_or(-1),
    }
}

#[test]
fn interpreter_and_c_agree() {
    let root = repo_root();
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("differential");
    std::fs::create_dir_all(&work).expect("can create the work directory");
    let mut files = vr_files(&root.join("tests/golden/run"));
    files.extend(vr_files(&root.join("examples")));
    assert!(!files.is_empty(), "no programs to compare");
    let mut failures = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path).expect("program is readable");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let file = SourceFile::new(name, text).at(path);
        let input = input_of(path);
        let interpreted = veri_cli::run_input(&file, &input);
        let compiled = run_compiled(&file, &input, &work, false);
        if interpreted != compiled {
            failures.push(format!(
                "{}\n--- interpreter ---\n{interpreted:#?}\n--- C ---\n{compiled:#?}",
                path.display()
            ));
        }
        // With the proved checks left out, nothing visible may change.
        if have_z3() {
            let erased = run_compiled(&file, &input, &work, true);
            if interpreted != erased {
                failures.push(format!(
                    "{} (--proved)\n--- interpreter ---\n{interpreted:#?}\n--- C ---\n{erased:#?}",
                    path.display()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "the backends disagree:\n{}",
        failures.join("\n\n")
    );
}

fn have_z3() -> bool {
    let z3 = std::env::var("VERI_Z3").unwrap_or_else(|_| "z3".into());
    std::process::Command::new(z3)
        .arg("-version")
        .output()
        .is_ok()
}
