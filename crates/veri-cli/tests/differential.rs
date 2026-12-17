//! Differential test: every program in tests/golden/run and examples/ runs
//! under the interpreter and as compiled C. Standard output, standard
//! error and the exit code must match exactly.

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

/// Compile `path` to C, run the executable, and collect what it printed.
fn run_compiled(file: &SourceFile, work: &Path) -> Outcome {
    let stem = file.name.trim_end_matches(".vr");
    let c_path = work.join(format!("{stem}.c"));
    let exe_path = work.join(stem);
    if let Err(o) = veri_cli::compile_c(file, &c_path, &exe_path) {
        panic!("{}: C build failed:\n{}", file.name, o.stderr);
    }
    let out = std::process::Command::new(&exe_path)
        .output()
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
        let interpreted = veri_cli::run(&file);
        let compiled = run_compiled(&file, &work);
        if interpreted != compiled {
            failures.push(format!(
                "{}\n--- interpreter ---\n{interpreted:#?}\n--- C ---\n{compiled:#?}",
                path.display()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "the backends disagree:\n{}",
        failures.join("\n\n")
    );
}
