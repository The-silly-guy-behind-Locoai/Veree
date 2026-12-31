//! Phase 7, the compiler in Veree: each stage rewritten in selfhost/ must
//! print exactly what its Rust stage prints, for every source file in the
//! repository that the Rust stage accepts. selfhost/lexer.vr is compared
//! with `veree tokens`, selfhost/parser.vr with `veree ast --spans`, and
//! selfhost/formatter.vr with `veree fmt`, which also gets each file with
//! its blank lines removed and with its line breaks doubled (most files
//! are already formatted). selfhost/checker.vr covers the core of the
//! language and prints the first diagnostic veree-check reports (its code
//! and span) or `ok`; it says which files are outside the core, and must
//! match on the others. Each is built with the C backend once and run on
//! every input; the interpreter runs each on a few files.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use veree_diagnostics::SourceFile;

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
    let (tokens, diags) = veree_lexer::lex(text);
    diags.is_empty().then(|| veree_lexer::dump_tokens(&tokens))
}

fn tree(text: &str) -> Option<String> {
    veree_parser::parse(text)
        .ok()
        .map(|ast| veree_ast::dump_ast_spans(&ast))
}

fn formatted(text: &str) -> Option<String> {
    veree_fmt::format_source(text).ok()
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
/// from the files it accepts that end with a line break (the Veree stages
/// read their input line by line).
fn corpus(stage: Stage, variants: bool) -> Vec<(PathBuf, String, String)> {
    let root = repo_root();
    let mut paths = Vec::new();
    for dir in [
        "tests/golden",
        "examples",
        "selfhost",
        "crates/veree-std/std",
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

/// Every program of the corpus that loads, as the stages in Veree read
/// it (all its files in one text), with what veree-check reports first.
fn programs() -> Vec<(PathBuf, String, String)> {
    let root = repo_root();
    let mut paths = Vec::new();
    for dir in [
        "tests/golden",
        "examples",
        "selfhost",
        "crates/veree-std/std",
    ] {
        sources(&root.join(dir), &mut paths);
    }
    paths
        .into_iter()
        .filter_map(|path| {
            let (text, expected) = veree_cli::program_bundle(&load(&path))?;
            Some((path, text, expected))
        })
        .collect()
}

/// Build selfhost/NAME.vr with the C backend.
fn build(name: &str) -> PathBuf {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("selfhost");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let source = repo_root().join(format!("selfhost/{name}.vr"));
    let exe = work.join(name);
    let c = work.join(format!("{name}.c"));
    if let Err(o) = veree_cli::compile_c(&load(&source), &c, &exe, false) {
        panic!("selfhost/{name}.vr does not build:\n{}", o.stderr);
    }
    exe
}

/// What a built stage prints for an input.
fn run(exe: &Path, text: &str) -> String {
    let mut child = Command::new(exe)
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
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Build selfhost/NAME.vr with the C backend and run it on every input.
fn compare_compiled(name: &str, stage: Stage, variants: bool) {
    let exe = build(name);
    let inputs = corpus(stage, variants);
    assert!(
        inputs.len() > 300,
        "only {} inputs to compare",
        inputs.len()
    );
    let mut wrong = Vec::new();
    for (path, text, expected) in &inputs {
        if run(&exe, text) != *expected {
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
        let out = veree_cli::run_input(&program, text.as_bytes());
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

/// The checker on every file inside the core of the language.
#[test]
fn compiled_checker_matches_on_the_core() {
    let exe = build("checker");
    let mut covered = 0;
    let mut wrong = Vec::new();
    for (path, text, expected) in programs() {
        let got = run(&exe, &text);
        if got.starts_with("outside: ") {
            continue;
        }
        covered += 1;
        if got != expected {
            let shown = path.strip_prefix(repo_root()).unwrap_or(&path);
            wrong.push(format!(
                "{}: {} (veree-check: {})",
                shown.display(),
                got.trim(),
                expected.trim()
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "selfhost/checker.vr differs on {} of {covered} files:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(covered >= 150, "only {covered} files are in the core");
}

/// The compiler in Veree on every program in tests/golden/run and
/// examples that it covers: the C it writes, after the C runtime, runs
/// exactly as the interpreter runs the program (output, errors and exit
/// code).
#[test]
fn compiled_compiler_runs_like_the_interpreter() {
    let exe = build("compiler");
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("selfhost/programs");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let mut paths = Vec::new();
    for dir in ["tests/golden/run", "examples"] {
        let Ok(entries) = std::fs::read_dir(repo_root().join(dir)) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        found.retain(|p| p.extension().is_some_and(|e| e == "vr"));
        found.sort();
        paths.extend(found);
    }
    let mut compiled = 0;
    let mut wrong = Vec::new();
    for path in paths {
        let file = load(&path);
        let name = file.name.clone();
        // Programs that call C have nothing to be compared with.
        if file.text.contains("\nextern \"") {
            continue;
        }
        let Some((bundle, _)) = veree_cli::program_bundle(&file) else {
            continue;
        };
        let c = run(&exe, &bundle);
        if c.starts_with("outside: ") || c.starts_with("error: ") {
            continue;
        }
        assert!(c.contains("int main("), "{name}: the compiler failed");
        compiled += 1;
        let input = std::fs::read(path.with_extension("in")).unwrap_or_default();
        let ours = run_c(&work, &name, &c, &input);
        let theirs = veree_cli::run_input(&file, &input);
        let same = (ours.0.as_str(), ours.1.as_str(), ours.2)
            == (theirs.stdout.as_str(), theirs.stderr.as_str(), theirs.code);
        if !same {
            wrong.push(format!(
                "{name}: ran with code {}, stdout {:?}, stderr {:?}; the interpreter: code {}, stdout {:?}, stderr {:?}",
                ours.2, ours.0, ours.1, theirs.code, theirs.stdout, theirs.stderr
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compiled >= 50, "only {compiled} programs compiled");
}

/// Build C written by the compiler in Veree, after the runtime, and run
/// it: its output, error output and exit code.
fn run_c(work: &Path, name: &str, c: &str, input: &[u8]) -> (String, String, i32) {
    let stem = name.trim_end_matches(".vr");
    let c_path = work.join(format!("{stem}.c"));
    let exe = work.join(stem);
    let text = format!(
        "{}{}{}\n{c}",
        veree_codegen_c::RUNTIME,
        veree_codegen_c::RUNTIME_TEXT,
        veree_codegen_c::RUNTIME_OUTSIDE
    );
    std::fs::write(&c_path, text).expect("write the C");
    let cc = Command::new("cc")
        .args(["-std=c11", "-O2", "-o"])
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
    use veree_ast::tast::outside::{CLOCK_VAR, SEED_VAR, TEST_CLOCK, TEST_SEED};
    // The seed and clock the interpreter uses in tests.
    let mut child = Command::new(&exe)
        .env(SEED_VAR, TEST_SEED.to_string())
        .env(CLOCK_VAR, TEST_CLOCK.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program runs");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(input)
        .expect("input is written");
    let out = child.wait_with_output().expect("the program finishes");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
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
    let core = [
        "examples/shapes.vr",
        "examples/ledger.vr",
        "tests/golden/check/err_borrow_twice.vr",
    ];
    let checker = load(&repo_root().join("selfhost/checker.vr"));
    for file in core {
        let program = load(&repo_root().join(file));
        let (text, expected) = veree_cli::program_bundle(&program).expect("the program loads");
        let out = veree_cli::run_input(&checker, text.as_bytes());
        assert_eq!(out.code, 0, "{file}: {}", out.stderr);
        assert_eq!(out.stdout, expected, "{file}");
    }
}

/// Each module in the folders of selfhost checks alone and passes its
/// examples: a module given as the main file finds the modules it uses
/// from the folder its `module` line implies. Four at a time.
#[test]
fn modules_pass_their_examples() {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(repo_root().join("selfhost")).expect("selfhost is readable") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            sources(&path, &mut paths);
        }
    }
    assert!(paths.len() >= 150, "found {} modules", paths.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    let work = || {
        while let Some(path) = paths.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            let file = load(path);
            let checked = veree_cli::check(&file, false);
            let tested = veree_cli::test_found(&file);
            if (checked.code, tested.code) != (0, 0) {
                let said = format!("{}: {}{}", file.name, checked.stderr, tested.stdout);
                wrong.lock().expect("no panic").push(said);
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..4 {
            // The examples of the checker's modules lex and parse in the
            // interpreter, which recurses deeply: give it the stack `veree`
            // gives it.
            let worker = std::thread::Builder::new().stack_size(1 << 30);
            worker.spawn_scoped(s, work).expect("the worker starts");
        }
    });
    let wrong = wrong.into_inner().expect("no panic");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
