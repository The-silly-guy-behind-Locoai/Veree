//! The `veri` driver. Each command is a function from a source file to an
//! [`Outcome`], so golden tests can run commands without a subprocess.

use veri_ast::tast::TProgram;
use veri_diagnostics::{Diagnostic, SourceFile, Span, codes, render_json, render_text};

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

    pub fn errors(diags: &[Diagnostic], file: &SourceFile, json: bool) -> Outcome {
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
        return Outcome::errors(&diags, file, false);
    }
    Outcome::ok(veri_lexer::dump_tokens(&tokens))
}

/// `veri ast`
pub fn ast(file: &SourceFile) -> Outcome {
    match veri_parser::parse(&file.text) {
        Ok(ast) => Outcome::ok(veri_ast::dump_ast(&ast)),
        Err(diags) => Outcome::errors(&diags, file, false),
    }
}

/// `veri fmt`: the formatted text, or the syntax errors.
pub fn fmt(file: &SourceFile) -> Result<String, Outcome> {
    veri_fmt::format_source(&file.text).map_err(|d| Outcome::errors(&d, file, false))
}

/// The front end shared by `check`, `run` and `build`: parse, check names
/// and types, and require canonical formatting. Returns the typed program
/// or every error found.
pub fn frontend(file: &SourceFile) -> Result<TProgram, Vec<Diagnostic>> {
    let ast = veri_parser::parse(&file.text)?;
    let checked = veri_check::check(&ast, &file.text);
    let formatted = veri_fmt::format_ast(&ast);
    let mut diags = match &checked {
        Ok(_) => Vec::new(),
        Err(d) => d.clone(),
    };
    if formatted != file.text {
        diags.push(not_formatted(file, &formatted));
    }
    match checked {
        Ok(prog) if diags.is_empty() => Ok(prog),
        _ => Err(diags),
    }
}

/// The "not formatted" error, pointing at the first line that differs.
fn not_formatted(file: &SourceFile, formatted: &str) -> Diagnostic {
    let mut offset = 0;
    let mut line_no = 1;
    let mut span = Span::new(file.text.len(), file.text.len());
    let mut fmt_lines = formatted.split_inclusive('\n');
    for line in file.text.split_inclusive('\n') {
        if fmt_lines.next() != Some(line) {
            let len = line.trim_end_matches('\n').len();
            span = Span::new(offset, offset + len);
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
        Err(diags) => Outcome::errors(&diags, file, json),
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
    let prog = match program(file) {
        Ok(p) => p,
        Err(outcome) => return outcome,
    };
    let result = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(INTERP_STACK)
            .spawn_scoped(s, || veri_interp::run(&prog, file, out))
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
fn program(file: &SourceFile) -> Result<TProgram, Outcome> {
    let prog = frontend(file).map_err(|d| Outcome::errors(&d, file, false))?;
    if prog.main.is_none() {
        let d = Diagnostic::new(
            codes::BAD_MAIN,
            Span::new(0, 0),
            "the program has no `main` function",
        )
        .with_hint("add `fn main():` to say where the program starts");
        return Err(Outcome::errors(&[d], file, false));
    }
    Ok(prog)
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
    let prog = program(file)?;
    let code = veri_codegen_c::generate(&prog, file);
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
