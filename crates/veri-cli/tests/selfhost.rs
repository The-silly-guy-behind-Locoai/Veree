//! Phase 7, the compiler in Veri: each stage rewritten in selfhost/ must
//! print exactly what its Rust stage prints, for every source file in the
//! repository that the Rust stage accepts. selfhost/lexer.vr is compared
//! with `veri tokens`, selfhost/parser.vr with `veri ast`. Each is built
//! with the C backend once and run on every file; the interpreter runs
//! each on a few.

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

/// What a Rust stage prints for a file, or None if it rejects the file.
type Stage = fn(&str) -> Option<String>;

fn tokens(text: &str) -> Option<String> {
    let (tokens, diags) = veri_lexer::lex(text);
    diags.is_empty().then(|| veri_lexer::dump_tokens(&tokens))
}

fn tree(text: &str) -> Option<String> {
    veri_parser::parse(text)
        .ok()
        .map(|ast| veri_ast::dump_ast(&ast))
}

/// The files to compare and what the Rust stage prints for each: those it
/// accepts that end with a line break (the Veri stages read their input
/// line by line).
fn corpus(stage: Stage) -> Vec<(PathBuf, String, String)> {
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
            if !text.ends_with('\n') {
                return None;
            }
            let expected = stage(&text)?;
            Some((p, text, expected))
        })
        .collect()
}

/// Build selfhost/NAME.vr with the C backend and run it on every file.
fn compare_compiled(name: &str, stage: Stage) {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("selfhost");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let source = repo_root().join(format!("selfhost/{name}.vr"));
    let exe = work.join(name);
    let c = work.join(format!("{name}.c"));
    if let Err(o) = veri_cli::compile_c(&load(&source), &c, &exe, false) {
        panic!("selfhost/{name}.vr does not build:\n{}", o.stderr);
    }
    let files = corpus(stage);
    assert!(files.len() > 300, "only {} files to compare", files.len());
    let mut wrong = Vec::new();
    for (path, text, expected) in &files {
        let mut child = Command::new(&exe)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the stage runs");
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(text.as_bytes())
            .expect("input is written");
        let out = child.wait_with_output().expect("the stage finishes");
        if String::from_utf8_lossy(&out.stdout) != *expected {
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
        "selfhost/{name}.vr differs on: {}",
        wrong.join(", ")
    );
}

/// Run selfhost/NAME.vr in the interpreter on a few files.
fn compare_interpreted(name: &str, stage: Stage, files: &[&str]) {
    let program = load(&repo_root().join(format!("selfhost/{name}.vr")));
    for file in files {
        let text = std::fs::read_to_string(repo_root().join(file)).expect("readable");
        let out = veri_cli::run_input(&program, text.as_bytes());
        assert_eq!(out.code, 0, "{file}: {}", out.stderr);
        assert_eq!(Some(out.stdout), stage(&text), "{file}");
    }
}

#[test]
fn compiled_lexer_matches_on_every_file() {
    compare_compiled("lexer", tokens);
}

#[test]
fn compiled_parser_matches_on_every_file() {
    compare_compiled("parser", tree);
}

#[test]
fn interpreted_stages_match() {
    let files = [
        "examples/todo.vr",
        "tests/golden/tokens/basics.vr",
        "examples/shapes.vr",
    ];
    compare_interpreted("lexer", tokens, &files);
    compare_interpreted("parser", tree, &files);
}

/// Each module of selfhost/syntax checks alone and passes its examples: a
/// module given as the main file finds the modules it uses from the folder
/// its `module` line implies.
#[test]
fn modules_pass_their_examples() {
    let mut paths = Vec::new();
    sources(&repo_root().join("selfhost/syntax"), &mut paths);
    assert!(paths.len() >= 6, "found {} modules", paths.len());
    for path in paths {
        let file = load(&path);
        let checked = veri_cli::check(&file, false);
        assert_eq!(checked.code, 0, "{}: {}", file.name, checked.stderr);
        let tested = veri_cli::test_found(&file);
        assert_eq!(tested.code, 0, "{}: {}", file.name, tested.stdout);
    }
}
