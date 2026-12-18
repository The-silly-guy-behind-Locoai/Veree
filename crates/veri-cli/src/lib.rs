//! The `veri` driver. Each command is a function from a source file to an
//! [`Outcome`], so golden tests can run commands without a subprocess.

mod load;

use veri_ast::tast::TProgram;
use veri_diagnostics::{Diagnostic, SourceFile, Sources, Span, codes, render_json, render_text};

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

/// `veri tokens`
pub fn tokens(file: &SourceFile) -> Outcome {
    let (tokens, diags) = veri_lexer::lex(&file.text);
    if !diags.is_empty() {
        return Outcome::errors(&diags, &Sources::one(file.clone()), false);
    }
    Outcome::ok(veri_lexer::dump_tokens(&tokens))
}

/// `veri ast`
pub fn ast(file: &SourceFile) -> Outcome {
    match veri_parser::parse(&file.text) {
        Ok(ast) => Outcome::ok(veri_ast::dump_ast(&ast)),
        Err(diags) => Outcome::errors(&diags, &Sources::one(file.clone()), false),
    }
}

/// `veri fmt`: the formatted text, or the syntax errors.
pub fn fmt(file: &SourceFile) -> Result<String, Outcome> {
    veri_fmt::format_source(&file.text)
        .map_err(|d| Outcome::errors(&d, &Sources::one(file.clone()), false))
}

/// The front end shared by `check`, `run` and `build`: load the file and
/// the modules it uses, check names and types, and require canonical
/// formatting. Returns the typed program and its files, or the files and
/// every error found.
pub fn frontend(file: &SourceFile) -> Result<(TProgram, Sources), (Sources, Vec<Diagnostic>)> {
    let program = load::load(file)?;
    let checked = veri_check::check_modules(&program.modules());
    let mut diags = match &checked {
        Ok(_) => Vec::new(),
        Err(d) => d.clone(),
    };
    for (ast, file) in program.asts.iter().zip(&program.sources.files) {
        let formatted = veri_fmt::format_ast(ast);
        if formatted != file.text {
            diags.push(not_formatted(file, &formatted));
        }
    }
    match checked {
        Ok(prog) if diags.is_empty() => Ok((prog, program.sources)),
        _ => Err((program.sources, diags)),
    }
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
    .with_hint(format!("run `veri fmt {}`", file.name))
}

/// `veri check`
pub fn check(file: &SourceFile, json: bool) -> Outcome {
    match frontend(file) {
        Ok(_) if json => Outcome::ok("[]\n".into()),
        Ok(_) => Outcome::ok(String::new()),
        Err((sources, diags)) => Outcome::errors(&diags, &sources, json),
    }
}

/// `veri prove`: check the file, then try to prove that none of its
/// runtime checks can fail. Prints how many checks were proved; each one
/// that was not is an error, with a counterexample when Z3 found one.
pub fn prove(file: &SourceFile, json: bool) -> Outcome {
    let (prog, sources) = match frontend(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, json),
    };
    let goals = match veri_prove::prove(&prog, &sources) {
        Ok(goals) => goals,
        Err(message) => return failure(message),
    };
    let diags: Vec<Diagnostic> = goals.iter().filter_map(proof_diagnostic).collect();
    let proved = goals.len() - diags.len();
    let summary = format!("proved {proved} of {} checks\n", goals.len());
    if diags.is_empty() {
        return Outcome::ok(if json { "[]\n".into() } else { summary });
    }
    let mut out = Outcome::errors(&diags, &sources, json);
    if !json {
        out.stdout = summary;
    }
    out
}

/// The error for a goal that was not proved.
fn proof_diagnostic(g: &veri_prove::Goal) -> Option<Diagnostic> {
    match &g.status {
        veri_prove::Status::Proved => None,
        veri_prove::Status::Failed(example) => {
            let msg = format!("in `{}`, could not prove that {}", g.function, g.message);
            let show = |pairs: &[(String, String)]| {
                let parts: Vec<String> = pairs.iter().map(|(n, v)| format!("{n} = {v}")).collect();
                parts.join(", ")
            };
            let mut hint = if example.inputs.is_empty() {
                "it can fail".to_string()
            } else {
                format!("it fails when {}", show(&example.inputs))
            };
            if !example.iteration.is_empty() {
                hint += &format!(
                    "; at the start of an iteration, {}",
                    show(&example.iteration)
                );
            }
            Some(Diagnostic::new(codes::NOT_PROVED, g.span, msg).with_hint(hint))
        }
        veri_prove::Status::Unknown(why) => {
            let msg = format!(
                "in `{}`, could not decide whether {}",
                g.function, g.message
            );
            let hint = match why {
                Some(why) => format!("{why}; the check stays in the program and runs at runtime"),
                None => "the solver gave up; add a `requires`, an `assert` or a loop `invariant` that states what makes it hold".to_string(),
            };
            Some(Diagnostic::new(codes::PROOF_UNKNOWN, g.span, msg).with_hint(hint))
        }
    }
}

/// Stack size of the interpreter's thread: enough for the deepest
/// recursion the interpreter allows.
const INTERP_STACK: usize = 1 << 30;

/// `veri run`, collecting the program's output.
pub fn run(file: &SourceFile) -> Outcome {
    let mut out = Vec::new();
    let mut outcome = run_to(file, &mut out);
    outcome.stdout = String::from_utf8_lossy(&out).into_owned();
    outcome
}

/// `veri run`, writing the program's output to `out` as it runs.
pub fn run_to(file: &SourceFile, out: &mut (dyn std::io::Write + Send)) -> Outcome {
    let (prog, sources) = match program(file) {
        Ok(p) => p,
        Err(outcome) => return outcome,
    };
    let result = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(INTERP_STACK)
            .spawn_scoped(s, || veri_interp::run(&prog, &sources, out))
            .expect("can start the interpreter thread")
            .join()
    });
    match result {
        Ok(Ok(())) => Outcome::default(),
        Ok(Err(trap)) => Outcome {
            stderr: format!("{}\n", trap.message),
            code: veri_interp::TRAP_EXIT_CODE,
            ..Outcome::default()
        },
        Err(_) => Outcome {
            stderr: "internal error: the interpreter crashed\n".into(),
            code: EXIT_ERRORS,
            ..Outcome::default()
        },
    }
}

/// The checked program, which must have a `main` function.
fn program(file: &SourceFile) -> Result<(TProgram, Sources), Outcome> {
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

/// `veri build --target c`: write `NAME.c` next to the source file and
/// compile it into the executable `NAME`.
pub fn build_c(path: &str, file: &SourceFile) -> Outcome {
    let source = std::path::Path::new(path);
    let c_path = source.with_extension("c");
    let exe_path = source.with_extension("");
    match compile_c(file, &c_path, &exe_path) {
        Ok(()) => Outcome::ok(format!("built {}\n", exe_path.display())),
        Err(outcome) => outcome,
    }
}

/// Check `file`, generate C into `c_path`, and compile it with the system C
/// compiler (`$CC`, or `cc`) into `exe_path`.
pub fn compile_c(
    file: &SourceFile,
    c_path: &std::path::Path,
    exe_path: &std::path::Path,
) -> Result<(), Outcome> {
    let (prog, sources) = program(file)?;
    let code = veri_codegen_c::generate(&prog, &sources);
    if let Err(e) = std::fs::write(c_path, code) {
        return Err(failure(format!("cannot write {}: {e}", c_path.display())));
    }
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let result = std::process::Command::new(&cc)
        .args(["-std=c11", "-O2", "-o"])
        .arg(exe_path)
        .arg(c_path)
        .arg("-lm")
        .output();
    match result {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(failure(format!(
            "the C compiler failed on {}:\n{}",
            c_path.display(),
            String::from_utf8_lossy(&out.stderr)
        ))),
        Err(e) => Err(failure(format!("cannot run the C compiler `{cc}`: {e}"))),
    }
}

fn failure(message: String) -> Outcome {
    Outcome {
        stderr: format!("error: {}\n", message.trim_end()),
        code: EXIT_ERRORS,
        ..Outcome::default()
    }
}
