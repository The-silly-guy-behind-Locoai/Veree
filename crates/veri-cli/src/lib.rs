//! The `veri` driver. Each command is a function from a source file to an
//! [`Outcome`], so golden tests can run commands without a subprocess.

mod load;
mod proving;
mod replay;

pub use proving::{explain, prove, prove_saving, strength, test_found};
pub use replay::{Replay, replay};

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
        // A `sketch` file may be in any layout.
        if ast.level().is_some_and(|l| l.text == "sketch") {
            continue;
        }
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

/// Stack size of the interpreter's thread: enough for the deepest
/// recursion the interpreter allows.
pub(crate) const INTERP_STACK: usize = 1 << 30;

/// `veri run`, collecting the program's output.
pub fn run(file: &SourceFile) -> Outcome {
    run_input(file, b"")
}

/// `veri run` with `input` as the program's input.
pub fn run_input(file: &SourceFile, input: &[u8]) -> Outcome {
    let mut out = Vec::new();
    let mut outcome = run_to(file, &mut &input[..], &mut out);
    outcome.stdout = String::from_utf8_lossy(&out).into_owned();
    outcome
}

/// `veri run`, reading lines from `input` and writing the program's output
/// to `out` as it runs.
pub fn run_to(
    file: &SourceFile,
    input: &mut (dyn std::io::BufRead + Send),
    out: &mut (dyn std::io::Write + Send),
) -> Outcome {
    let (prog, sources) = match program(file) {
        Ok(p) => p,
        Err(outcome) => return outcome,
    };
    let result = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(INTERP_STACK)
            .spawn_scoped(s, || veri_interp::run(&prog, &sources, input, out))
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

/// `veri build --target c [--proved]`: write `NAME.c` next to the source
/// file and compile it into the executable `NAME`. With `--proved`, the
/// runtime checks `veri prove` proves are left out.
pub fn build_c(path: &str, file: &SourceFile, proved: bool) -> Outcome {
    let source = std::path::Path::new(path);
    let c_path = source.with_extension("c");
    let exe_path = source.with_extension("");
    match compile_c(file, &c_path, &exe_path, proved) {
        Ok(None) => Outcome::ok(format!("built {}\n", exe_path.display())),
        Ok(Some((left_out, total))) => Outcome::ok(format!(
            "built {} (left out {left_out} of {total} runtime checks, proved)\n",
            exe_path.display()
        )),
        Err(outcome) => outcome,
    }
}

/// Check `file`, generate C into `c_path`, and compile it with the system C
/// compiler (`$CC`, or `cc`) into `exe_path`. With `proved`, prove the
/// program first and leave out the checks that were proved; the result is
/// then how many checks were left out, of how many.
pub fn compile_c(
    file: &SourceFile,
    c_path: &std::path::Path,
    exe_path: &std::path::Path,
    proved: bool,
) -> Result<Option<(usize, usize)>, Outcome> {
    let (prog, sources) = program(file)?;
    let mut counts = None;
    let leveled = prog
        .fns
        .iter()
        .any(|f| f.level == veri_ast::tast::Level::Proved);
    let code = if proved || leveled {
        let goals = veri_prove::prove(&prog, &sources).map_err(failure)?;
        if leveled {
            proving::require_proved(&prog, &sources, &goals)?;
        }
        let checks = if proved {
            veri_prove::proved_checks(&goals)
        } else {
            proving::proved_at_level(&prog, &goals)
        };
        let erased = veri_codegen_c::erasable(&prog, &checks);
        let total: std::collections::BTreeSet<_> = goals.iter().map(|g| g.check).collect();
        counts = Some((erased.len(), total.len()));
        veri_codegen_c::generate_proved(&prog, &sources, &checks)
    } else {
        veri_codegen_c::generate(&prog, &sources)
    };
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
        Ok(out) if out.status.success() => Ok(counts),
        Ok(out) => Err(failure(format!(
            "the C compiler failed on {}:\n{}",
            c_path.display(),
            String::from_utf8_lossy(&out.stderr)
        ))),
        Err(e) => Err(failure(format!("cannot run the C compiler `{cc}`: {e}"))),
    }
}

pub(crate) fn failure(message: String) -> Outcome {
    Outcome {
        stderr: format!("error: {}\n", message.trim_end()),
        code: EXIT_ERRORS,
        ..Outcome::default()
    }
}
