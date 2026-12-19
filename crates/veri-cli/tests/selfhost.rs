//! Phase 7, the compiler in Veri: selfhost/lexer.vr must print the same
//! tokens as the Rust lexer (`veri tokens`) for every source file in the
//! repository that the lexer accepts. The Veri lexer is built with the C
//! backend once and run on each file; the interpreter runs it on a few.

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

/// Every `.vr` file under `dir`.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "vr") {
            out.push(path);
        }
    }
}

/// The files to compare: the lexer accepts them, and they end with a
/// line break (the Veri lexer reads its input line by line).
fn corpus() -> Vec<(PathBuf, String)> {
    let root = repo_root();
    let mut paths = Vec::new();
    for dir in [
        "tests/golden",
        "examples",
        "selfhost",
        "crates/veri-std/std",
    ] {
        sources(&root.join(dir), &mut paths);
    }
    paths
        .into_iter()
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            let (_, diags) = veri_lexer::lex(&text);
            (diags.is_empty() && text.ends_with('\n')).then_some((p, text))
        })
        .collect()
}

fn expected(text: &str) -> String {
    veri_lexer::dump_tokens(&veri_lexer::lex(text).0)
}

#[test]
fn compiled_lexer_matches_on_every_file() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("selfhost");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let lexer = repo_root().join("selfhost/lexer.vr");
    let exe = work.join("lexer");
    if let Err(o) = veri_cli::compile_c(&load(&lexer), &work.join("lexer.c"), &exe, false) {
        panic!("selfhost/lexer.vr does not build:\n{}", o.stderr);
    }
    let files = corpus();
    assert!(files.len() > 300, "only {} files to compare", files.len());
    let mut wrong = Vec::new();
    for (path, text) in &files {
        let mut child = Command::new(&exe)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the lexer runs");
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(text.as_bytes())
            .expect("input is written");
        let out = child.wait_with_output().expect("the lexer finishes");
        if String::from_utf8_lossy(&out.stdout) != expected(text) {
            wrong.push(
                path.strip_prefix(repo_root())
                    .unwrap_or(path)
                    .display()
                    .to_string(),
            );
        }
    }
    assert!(
        wrong.is_empty(),
        "the Veri lexer differs on: {}",
        wrong.join(", ")
    );
}

#[test]
fn interpreted_lexer_matches() {
    let lexer = load(&repo_root().join("selfhost/lexer.vr"));
    for name in [
        "examples/todo.vr",
        "tests/golden/tokens/basics.vr",
        "selfhost/lexer.vr",
    ] {
        let text = std::fs::read_to_string(repo_root().join(name)).expect("readable");
        let out = veri_cli::run_input(&lexer, text.as_bytes());
        assert_eq!(out.code, 0, "{name}: {}", out.stderr);
        assert_eq!(out.stdout, expected(&text), "{name}");
    }
}
