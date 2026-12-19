//! Phase 7, the compiler in Veri: each stage rewritten in selfhost/ must
//! print exactly what its Rust stage prints, for every source file in the
//! repository that the Rust stage accepts. selfhost/lexer.vr is compared
//! with `veri tokens`, selfhost/parser.vr with `veri ast`, and
//! selfhost/formatter.vr with `veri fmt`, which also gets each file with
//! its blank lines removed and with its line breaks doubled (most files
//! are already formatted). Each is built with the C backend once and run
//! on every input; the interpreter runs each on a few files.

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

/// What a Rust stage prints for a source text, or None if it rejects it.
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

fn formatted(text: &str) -> Option<String> {
    veri_fmt::format_source(text).ok()
}

/// The inputs made from one file: the file itself, and with `variants`
/// also the file without blank lines and with every line break doubled.
fn inputs(text: &str, variants: bool) -> Vec<String> {
    let mut out = vec![text.to_string()];
    if variants {
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        out.push(format!("{}\n", lines.join("\n")));
        out.push(text.replace('\n', "\n\n"));
    }
    out
}

/// The inputs to compare and what the Rust stage prints for each, made
/// from the files it accepts that end with a line break (the Veri stages
/// read their input line by line).
fn corpus(stage: Stage, variants: bool) -> Vec<(PathBuf, String, String)> {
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
    let mut out = Vec::new();
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !text.ends_with('\n') || stage(&text).is_none() {
            continue;
        }
        for input in inputs(&text, variants) {
            if let Some(expected) = stage(&input) {
                out.push((path.clone(), input, expected));
            }
        }
    }
    out
}

/// Build selfhost/NAME.vr with the C backend and run it on every input.
fn compare_compiled(name: &str, stage: Stage, variants: bool) {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("selfhost");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let source = repo_root().join(format!("selfhost/{name}.vr"));
    let exe = work.join(name);
    let c = work.join(format!("{name}.c"));
    if let Err(o) = veri_cli::compile_c(&load(&source), &c, &exe, false) {
        panic!("selfhost/{name}.vr does not build:\n{}", o.stderr);
    }
    let inputs = corpus(stage, variants);
    assert!(
        inputs.len() > 300,
        "only {} inputs to compare",
        inputs.len()
    );
    let mut wrong = Vec::new();
    for (path, text, expected) in &inputs {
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
            let shown = path.strip_prefix(repo_root()).unwrap_or(path);
            wrong.push(shown.display().to_string());
        }
    }
    wrong.dedup();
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
    compare_compiled("lexer", tokens, false);
}

#[test]
fn compiled_parser_matches_on_every_file() {
    compare_compiled("parser", tree, false);
}

#[test]
fn compiled_formatter_matches_on_every_file() {
    compare_compiled("formatter", formatted, true);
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
    compare_interpreted("formatter", formatted, &files);
}

/// Each module of selfhost/syntax and selfhost/fmt checks alone and passes
/// its examples: a module given as the main file finds the modules it uses
/// from the folder its `module` line implies.
#[test]
fn modules_pass_their_examples() {
    let mut paths = Vec::new();
    sources(&repo_root().join("selfhost/syntax"), &mut paths);
    sources(&repo_root().join("selfhost/fmt"), &mut paths);
    assert!(paths.len() >= 12, "found {} modules", paths.len());
    for path in paths {
        let file = load(&path);
        let checked = veri_cli::check(&file, false);
        assert_eq!(checked.code, 0, "{}: {}", file.name, checked.stderr);
        let tested = veri_cli::test_found(&file);
        assert_eq!(tested.code, 0, "{}: {}", file.name, tested.stdout);
    }
}
