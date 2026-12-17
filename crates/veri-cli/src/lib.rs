//! The `veri` driver. Each command is a function from a source file to an
//! [`Outcome`], so golden tests can run commands without a subprocess.

use veri_diagnostics::{Diagnostic, SourceFile, render_json, render_text};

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

fn not_yet(what: &str) -> Outcome {
    Outcome {
        stderr: format!("error: `{what}` is not implemented yet\n"),
        code: EXIT_ERRORS,
        ..Outcome::default()
    }
}

/// `veri check`
pub fn check(_file: &SourceFile, _json: bool) -> Outcome {
    not_yet("check")
}

/// `veri run`
pub fn run(_file: &SourceFile) -> Outcome {
    not_yet("run")
}

/// `veri build --target c`
pub fn build_c(_path: &str, _file: &SourceFile) -> Outcome {
    not_yet("build")
}
