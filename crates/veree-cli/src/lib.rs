//! The `veree` driver. Each command is a function from a source file to an
//! [`Outcome`], so golden tests can run commands without a subprocess.

mod address;
mod build;
mod bundle;
mod cc;
mod context;
mod deps;
mod diff;
mod edit;
mod explore;
mod export;
mod fetch;
mod git;
mod launch;
mod load;
mod lock;
mod manifest;
mod native;
mod packages;
mod proving;
mod publish;
mod record;
mod replay;
mod setup;
mod sha256;
mod test_options;
mod testing;
mod tls;
mod toml;
mod trust;
mod update;
mod walk;

pub use build::{
    build_c, build_js, build_wasi, build_wasm, build_web, compile_c, compile_c_deep,
    compile_c_with, compile_js, compile_wasi, compile_wasm, compile_wasm_with, compile_web,
    drive_views,
};
pub use bundle::program_bundle;
pub use cc::{Foreign, compile_generated};
pub use context::{context, grammar_check, names};
pub use deps::{add, fetch, list_packages, remove};
pub use diff::diff;
pub use explore::{DEFAULT_LIMITS, explore};
pub use export::{export_lean, export_text, lean_binary};
pub use launch::{driver_binary, launch, veree_driver_chosen};
pub use native::{build_llvm, build_native, compile_llvm, compile_native, compile_native_for};
pub use proving::{explain, prove, prove_saving, strength, test_chosen, test_found};
pub use publish::publish;
pub use record::{replay_trace, run_recording};
pub use replay::{Replay, replay};
pub use setup::{WEB_IGNORED, WEB_MAIN, WEB_THEME, approve, new_package, new_web_package};
pub use trust::trust;
pub use update::update;

use veree_ast::tast::{FnId, TExprKind, TProgram};
use veree_diagnostics::{Diagnostic, SourceFile, Sources, Span, codes, render_json, render_text};

/// What a command prints and its exit code.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

/// Exit code when the program has errors.
pub const EXIT_ERRORS: i32 = 1;
/// Exit code for bad command-line usage.
pub const EXIT_USAGE: i32 = 2;

impl Outcome {
    pub fn ok(stdout: String) -> Outcome {
        Outcome {
            stdout,
            ..Outcome::default()
        }
    }

    pub fn errors(diags: &[Diagnostic], file: &Sources, json: bool) -> Outcome {
        if json {
            Outcome {
                stdout: render_json(diags, file) + "\n",
                stderr: String::new(),
                code: EXIT_ERRORS,
            }
        } else {
            Outcome {
                stdout: String::new(),
                stderr: render_text(diags, file),
                code: EXIT_ERRORS,
            }
        }
    }
}

/// `veree tokens`
pub fn tokens(file: &SourceFile) -> Outcome {
    let (tokens, diags) = veree_lexer::lex(&file.text);
    if !diags.is_empty() {
        return Outcome::errors(&diags, &Sources::one(file.clone()), false);
    }
    Outcome::ok(veree_lexer::dump_tokens(&tokens))
}

/// `veree ast`
pub fn ast(file: &SourceFile) -> Outcome {
    match veree_parser::parse(&file.text) {
        Ok(ast) => Outcome::ok(veree_ast::dump_ast(&ast)),
        Err(diags) => Outcome::errors(&diags, &Sources::one(file.clone()), false),
    }
}

/// `veree ast --spans`: the tree with each node's source span.
pub fn ast_spans(file: &SourceFile) -> Outcome {
    match veree_parser::parse(&file.text) {
        Ok(ast) => Outcome::ok(veree_ast::dump_ast_spans(&ast)),
        Err(diags) => Outcome::errors(&diags, &Sources::one(file.clone()), false),
    }
}

/// `veree ast --json`: the tree as nested JSON (veree-ast src/json.rs).
pub fn ast_json(file: &SourceFile) -> Outcome {
    match veree_parser::parse(&file.text) {
        Ok(ast) => {
            let json = veree_ast::json::to_json(&ast);
            Outcome::ok(serde_json::to_string_pretty(&json).expect("JSON prints") + "\n")
        }
        Err(diags) => Outcome::errors(&diags, &Sources::one(file.clone()), false),
    }
}

/// `veree fmt --from-json`: the program a JSON tree describes, in the
/// canonical layout. The text is parsed again, so a tree that prints as
/// something else (a name that is not a name, say) is reported.
pub fn from_json(file: &SourceFile) -> Result<String, Outcome> {
    let bad = |msg: String| failure(format!("{}: {msg}", file.name));
    let value: serde_json::Value =
        serde_json::from_str(&file.text).map_err(|e| bad(format!("not JSON: {e}")))?;
    let ast =
        veree_ast::json::from_json(&value).map_err(|e| bad(format!("not a Veree tree: {e}")))?;
    let text = veree_fmt::format_ast(&ast);
    let printed = SourceFile::new(file.name.replace(".json", ".vr"), text.clone());
    match veree_fmt::format_source(&text) {
        Ok(again) if again == text => Ok(text),
        Ok(_) => Err(bad("the tree does not print as canonical Veree".into())),
        Err(d) => Err(Outcome::errors(&d, &Sources::one(printed), false)),
    }
}

/// `veree expand`: the file given with every macro call expanded, in the
/// canonical layout (names a macro declares carry a `__N` suffix).
pub fn expand(file: &SourceFile) -> Outcome {
    match load::load(file) {
        Ok(p) => Outcome::ok(veree_fmt::format_ast(&p.expanded[0])),
        Err((sources, d)) => Outcome::errors(&d, &sources, false),
    }
}

/// `veree fmt`: the formatted text, or the syntax errors.
pub fn fmt(file: &SourceFile) -> Result<String, Outcome> {
    veree_fmt::format_source(&file.text)
        .map_err(|d| Outcome::errors(&d, &Sources::one(file.clone()), false))
}

/// The front end shared by `check`, `run` and `build`: load the file and
/// the modules it uses, check names and types, require canonical
/// formatting and apply the anti-slop rules. Returns the typed program and
/// its files, or the files and every error found.
pub fn frontend(file: &SourceFile) -> Result<(TProgram, Sources), (Sources, Vec<Diagnostic>)> {
    frontend_with(file, true).map(|(prog, sources, _)| (prog, sources))
}

/// A program that passed the front end: the typed program, its files and
/// its warnings.
pub type Checked = (TProgram, Sources, Vec<Diagnostic>);

/// The typed program, its files and its warnings, or every error. The
/// anti-slop rules apply only with `slop`, and only to a program that has
/// no other error: dead code next to a type error is noise. They warn in
/// `sketch` files.
pub fn frontend_with(file: &SourceFile, slop: bool) -> Result<Checked, (Sources, Vec<Diagnostic>)> {
    let program = load::load(file)?;
    let checked = veree_check::check_modules(&program.modules());
    let mut diags = match &checked {
        Ok(_) => Vec::new(),
        Err(d) => d.clone(),
    };
    for (ast, file) in program.asts.iter().zip(&program.sources.files) {
        // A `sketch` file may be in any layout.
        if ast.level().is_some_and(|l| l.text == "sketch") {
            continue;
        }
        let formatted = veree_fmt::format_ast(ast);
        if formatted != file.text {
            diags.push(not_formatted(file, &formatted));
        }
    }
    if let Ok(prog) = &checked {
        diags.extend(packages::permissions(&program, prog));
    }
    let mut warnings = Vec::new();
    if slop && checked.is_ok() && diags.is_empty() {
        // The theme is the main file's, and any module's styles use it.
        let theme_used: Vec<String> = program
            .asts
            .iter()
            .flat_map(veree_slop::theme_uses)
            .collect();
        for (ast, file) in program.asts.iter().zip(&program.sources.files) {
            let sketch = ast.level().is_some_and(|l| l.text == "sketch");
            let found = veree_slop::slop(ast, &file.text, file.base, sketch, &theme_used);
            if sketch { &mut warnings } else { &mut diags }.extend(found);
        }
    }
    if let Ok(prog) = &checked
        && diags.is_empty()
    {
        diags.extend(stack_limits(prog, &program.sources));
    }
    match checked {
        Ok(prog) if diags.is_empty() => Ok((prog, program.sources, warnings)),
        _ => Err((program.sources, diags)),
    }
}

/// V0140 for each function that takes more of the stack in native code
/// than its `ensures stack <= N` promises.
fn stack_limits(prog: &TProgram, sources: &Sources) -> Vec<Diagnostic> {
    let report = |(id, need): (veree_ast::tast::FnId, Result<u64, String>)| {
        let f = prog.func(id);
        let (limit, span) = f.stack?;
        let (what, hint) = match need {
            Ok(n) => (
                format!("in native code a call of it takes {n} bytes"),
                format!("promise `stack <= {n}`, or use fewer variables and nested calls"),
            ),
            Err(why) => (
                format!("there is no bound: {why}"),
                "remove the `ensures stack` line, or what has no bound".to_string(),
            ),
        };
        let msg = format!("`{}` promises `stack <= {limit}`, but {what}", f.name);
        Some(Diagnostic::new(codes::RESOURCE, span, msg).with_hint(hint))
    };
    let over = veree_codegen_native::over_limit(prog, sources);
    let mut out: Vec<Diagnostic> = over.into_iter().filter_map(report).collect();
    // Copies of a generic function share the line.
    out.dedup_by(|a, b| a.span == b.span);
    out
}

/// The "not formatted" error, pointing at the first line that differs.
fn not_formatted(file: &SourceFile, formatted: &str) -> Diagnostic {
    let mut offset = 0;
    let mut line_no = 1;
    let base = file.base as usize;
    let mut span = Span::new(base + file.text.len(), base + file.text.len());
    let mut fmt_lines = formatted.split_inclusive('\n');
    for line in file.text.split_inclusive('\n') {
        if fmt_lines.next() != Some(line) {
            let len = line.trim_end_matches('\n').len();
            span = Span::new(base + offset, base + offset + len);
            break;
        }
        offset += line.len();
        line_no += 1;
    }
    Diagnostic::new(
        codes::NOT_FORMATTED,
        span,
        format!(
            "{} is not in canonical format (first difference on line {line_no})",
            file.name
        ),
    )
    .with_hint(format!("run `veree fmt {}`", file.name))
}

/// `veree check`
pub fn check(file: &SourceFile, json: bool) -> Outcome {
    match frontend_with(file, true) {
        Ok((_, sources, warnings)) if json => Outcome::ok(render_json(&warnings, &sources) + "\n"),
        Ok((_, sources, warnings)) => Outcome {
            stderr: render_text(&warnings, &sources),
            ..Outcome::default()
        },
        Err((sources, diags)) => Outcome::errors(&diags, &sources, json),
    }
}

/// Stack size of the interpreter's thread: enough for the deepest
/// recursion the interpreter allows.
pub(crate) const INTERP_STACK: usize = 1 << 30;

/// `veree run`, collecting the program's output.
pub fn run(file: &SourceFile) -> Outcome {
    run_input(file, b"")
}

/// `veree run` with `input` as the program's input.
pub fn run_input(file: &SourceFile, input: &[u8]) -> Outcome {
    let mut out = Vec::new();
    let mut outside = veree_interp::Outside::test();
    outside.tls = Some(tls::TLS);
    let mut outcome = run_to(file, &mut &input[..], &mut out, &mut outside);
    outcome.stdout = String::from_utf8_lossy(&out).into_owned();
    outcome
}

/// `veree run`, reading lines from `input` and writing the program's output
/// to `out` as it runs.
pub fn run_to(
    file: &SourceFile,
    input: &mut (dyn std::io::BufRead + Send),
    out: &mut (dyn std::io::Write + Send),
    outside: &mut veree_interp::Outside,
) -> Outcome {
    match program(file) {
        Ok((prog, sources)) => interpret(&prog, &sources, input, out, outside),
        Err(outcome) => outcome,
    }
}

/// The seed and clock of a run, as compiled programs choose them too:
/// `VEREE_SEED` or else the time, and a fake clock from `VEREE_CLOCK` or
/// else the real one.
pub fn outside_from_env() -> veree_interp::Outside {
    use veree_ast::tast::outside::{CLOCK_VAR, SEED_VAR};
    let number = |var: &str| {
        std::env::var(var)
            .ok()
            .and_then(|v| v.trim().parse::<i128>().ok())
    };
    let seed = number(SEED_VAR).map(|s| s as u64).unwrap_or_else(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        nanos ^ u64::from(std::process::id()).rotate_left(32)
    });
    let mut outside = veree_interp::Outside::new(seed, number(CLOCK_VAR).map(|c| c as i64));
    outside.tls = Some(tls::TLS);
    if number(SEED_VAR).is_none() {
        // The standard library seeds its own maps from the system.
        use std::hash::{BuildHasher, Hasher, RandomState};
        let drawn = RandomState::new().build_hasher().finish();
        outside.table_key = (drawn >> 2) as i64;
    }
    outside
}

/// Run a checked program in the interpreter, on a thread with a deep
/// stack.
pub(crate) fn interpret(
    prog: &TProgram,
    sources: &Sources,
    input: &mut (dyn std::io::BufRead + Send),
    out: &mut (dyn std::io::Write + Send),
    outside: &mut veree_interp::Outside,
) -> Outcome {
    let result = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(INTERP_STACK)
            .spawn_scoped(s, || veree_interp::run(prog, sources, input, out, outside))
            .expect("can start the interpreter thread")
            .join()
    });
    // Error output the program printed itself comes first, unless it was
    // written out as it was printed.
    let printed = if outside.echo_errors {
        String::new()
    } else {
        String::from_utf8_lossy(&outside.errors).into_owned()
    };
    match result {
        Ok(Ok(code)) => Outcome {
            stderr: printed,
            code,
            ..Outcome::default()
        },
        Ok(Err(trap)) => Outcome {
            stderr: format!("{printed}{}\n", trap.message),
            code: veree_interp::TRAP_EXIT_CODE,
            ..Outcome::default()
        },
        Err(_) => Outcome {
            stderr: "internal error: the interpreter crashed\n".into(),
            code: EXIT_ERRORS,
            ..Outcome::default()
        },
    }
}

/// The checked program, ready to run: it must have a `main` function.
pub(crate) fn program(file: &SourceFile) -> Result<(TProgram, Sources), Outcome> {
    let (mut prog, sources) = whole_program(file)?;
    c_only(&prog, &sources, prog.main.as_slice())?;
    trust_std(&mut prog, &sources);
    Ok((prog, sources))
}

/// Refuse to run code that calls a C library anywhere but as C.
pub(crate) fn c_only(prog: &TProgram, sources: &Sources, roots: &[FnId]) -> Result<(), Outcome> {
    let Some(id) = veree_ast::reach::first_extern(prog, roots) else {
        return Ok(());
    };
    let f = prog.func(id);
    let msg = format!(
        "`{}` is a C function, so this program can only be built with `veree build --target c`",
        f.name
    );
    let d = Diagnostic::new(codes::NEEDS_C, f.span, msg)
        .with_hint("build it with `veree build --target c FILE` and run the program that is made");
    Err(Outcome::errors(&[d], sources, false))
}

/// Leave out what the standard library promises: its loop invariants and
/// `ensures`. Its own tests prove them (tests/std.rs). Checking them would
/// make a loop over `n` things that states `forall j in 0..i: ...` take
/// `n * n` steps, and every search of a map go through its whole table.
/// The `requires` stay: they check the program.
pub(crate) fn trust_std(prog: &mut TProgram, sources: &Sources) {
    trust_files(prog, sources, 0);
}

/// The same for a program to be tested, whose own file (the first) may be
/// one of the library's.
pub(crate) fn trust_used(prog: &mut TProgram, sources: &Sources) {
    trust_files(prog, sources, 1);
}

fn trust_files(prog: &mut TProgram, sources: &Sources, first: usize) {
    let used = sources.files.iter().skip(first);
    for file in used.filter(|f| f.name.starts_with("std/")) {
        let within = |at: u32| file.base <= at && at < file.end();
        for e in &mut prog.exprs {
            if let TExprKind::Loop { invariants, .. } = &mut e.kind
                && within(e.span.start)
            {
                invariants.clear();
            }
        }
        for f in prog.fns.iter_mut().filter(|f| within(f.span.start)) {
            f.ensures.clear();
            f.olds.clear();
        }
    }
}

/// The checked program with all that is to be proved.
pub(crate) fn whole_program(file: &SourceFile) -> Result<(TProgram, Sources), Outcome> {
    let (prog, sources) = frontend(file).map_err(|(s, d)| Outcome::errors(&d, &s, false))?;
    if prog.main.is_none() {
        let d = Diagnostic::new(
            codes::BAD_MAIN,
            Span::new(0, 0),
            "the program has no `main` function",
        )
        .with_hint("add `fn main():` to say where the program starts");
        return Err(Outcome::errors(&[d], &sources, false));
    }
    Ok((prog, sources))
}

pub(crate) fn failure(message: String) -> Outcome {
    Outcome {
        stderr: format!("error: {}\n", message.trim_end()),
        code: EXIT_ERRORS,
        ..Outcome::default()
    }
}

pub use test_options::{TestOptions, parse_seeds};
