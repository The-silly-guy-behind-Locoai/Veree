//! Golden tests: every `.vr` file under tests/golden/ has a snapshot of the
//! output of the command its folder names. Review changes with
//! `cargo insta review`.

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
fn tokens() {
    insta::glob!("../../../tests/golden", "tokens/*.vr", |path| {
        insta::assert_snapshot!(show(&veri_cli::tokens(&load(path))));
    });
}

/// Syntax tests: the AST (or the syntax error) and the formatted output.
#[test]
fn syntax() {
    insta::glob!("../../../tests/golden", "syntax/*.vr", |path| {
        let file = load(path);
        let mut out = show(&veri_cli::ast(&file));
        if let Ok(formatted) = veri_cli::fmt(&file) {
            out.push_str("--- fmt ---\n");
            out.push_str(&formatted);
        }
        insta::assert_snapshot!(out);
    });
}

/// Every `.vr` file under `dir`, recursively, in a stable order.
fn vr_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(vr_files(&path));
        } else if path.extension().is_some_and(|e| e == "vr") {
            out.push(path);
        }
    }
    out.sort();
    out
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Formatting any file twice gives the same result as formatting it once.
#[test]
fn fmt_is_idempotent() {
    let root = repo_root();
    let mut files = vr_files(&root.join("tests/golden"));
    files.extend(vr_files(&root.join("examples")));
    for path in files {
        let file = load(&path);
        let Ok(once) = veri_cli::fmt(&file) else {
            continue;
        };
        let twice = veri_cli::fmt(&SourceFile::new("again.vr", once.clone())).unwrap_or_else(|o| {
            panic!(
                "{}: formatted output does not parse:\n{}",
                path.display(),
                o.stderr
            )
        });
        assert_eq!(once, twice, "{}: formatting twice differs", path.display());
    }
}

/// Every example is already in canonical form.
#[test]
fn examples_are_formatted() {
    for path in vr_files(&repo_root().join("examples")) {
        let file = load(&path);
        let formatted =
            veri_cli::fmt(&file).unwrap_or_else(|o| panic!("{}:\n{}", path.display(), o.stderr));
        assert_eq!(
            formatted,
            file.text,
            "{} is not formatted; run `veri fmt`",
            path.display()
        );
    }
}

/// Checker tests: the diagnostics of `veri check` (empty when the file is
/// correct).
#[test]
fn check() {
    insta::glob!("../../../tests/golden", "check/*.vr", |path| {
        insta::assert_snapshot!(show(&veri_cli::check(&load(path), false)));
    });
}

/// The same diagnostics as JSON, for one file with several errors.
#[test]
fn check_json() {
    let path = repo_root().join("tests/golden/check/err_struct_fields.vr");
    insta::assert_snapshot!(show(&veri_cli::check(&load(&path), true)));
}

/// Run tests: the output and exit code of `veri run`, including runtime
/// traps.
#[test]
fn run() {
    insta::glob!("../../../tests/golden", "run/*.vr", |path| {
        insta::assert_snapshot!(show(&veri_cli::run(&load(path))));
    });
}

/// The output of every example under `veri run`.
#[test]
fn examples() {
    insta::glob!("../../../examples", "*.vr", |path| {
        insta::assert_snapshot!(show(&veri_cli::run(&load(path))));
    });
}
