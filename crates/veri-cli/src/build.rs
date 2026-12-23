//! `veri build`: compile to C (and build it with the system C compiler),
//! to WebAssembly (with a Node.js runner), to JavaScript, or to native
//! AArch64 code.

use crate::{Outcome, failure, program, proving};
use std::collections::BTreeSet;
use std::path::Path;
use veri_ast::tast::{Check, TProgram};
use veri_diagnostics::{SourceFile, Sources};

/// `veri build --target c [--proved]`: write `NAME.c` next to the source
/// file and compile it into the executable `NAME`. With `--proved`, the
/// runtime checks `veri prove` proves are left out. With `depth`, calls
/// may nest that deep instead of 10000.
pub fn build_c(path: &str, file: &SourceFile, proved: bool, depth: Option<u32>) -> Outcome {
    let source = Path::new(path);
    let c_path = source.with_extension("c");
    let exe_path = source.with_extension("");
    built(
        &exe_path,
        compile_c_deep(file, &c_path, &exe_path, proved, depth),
    )
}

/// `veri build --target wasm [--proved]`: write `NAME.wasm` and its runner
/// `NAME.wasm.mjs` next to the source file; run it with
/// `node NAME.wasm.mjs`.
pub fn build_wasm(path: &str, file: &SourceFile, proved: bool) -> Outcome {
    let source = Path::new(path);
    let wasm_path = source.with_extension("wasm");
    let runner = source.with_extension("wasm.mjs");
    built(&runner, compile_wasm(file, &wasm_path, &runner, proved))
}

/// `veri build --target native [--proved]`: write the assembly `NAME.s`
/// next to the source file and link it into the executable `NAME`.
pub fn build_native(path: &str, file: &SourceFile, proved: bool) -> Outcome {
    let source = Path::new(path);
    let asm_path = source.with_extension("s");
    let exe_path = source.with_extension("");
    built(
        &exe_path,
        compile_native(file, &asm_path, &exe_path, proved),
    )
}

/// `veri build --target js [--proved]`: write the JavaScript module
/// `NAME.mjs` next to the source file; run it with `node NAME.mjs`.
pub fn build_js(path: &str, file: &SourceFile, proved: bool) -> Outcome {
    let js_path = Path::new(path).with_extension("mjs");
    built(&js_path, compile_js(file, &js_path, proved))
}

fn built(what: &Path, result: Result<Option<(usize, usize)>, Outcome>) -> Outcome {
    match result {
        Ok(None) => Outcome::ok(format!("built {}\n", what.display())),
        Ok(Some((left_out, total))) => Outcome::ok(format!(
            "built {} (left out {left_out} of {total} runtime checks, proved)\n",
            what.display()
        )),
        Err(outcome) => outcome,
    }
}

/// The checks to leave out, if any, and how many of how many: with
/// `proved`, every proved check; for code at `@level proved`, which must
/// prove, the checks proved there.
type Erasure = Option<(BTreeSet<Check>, (usize, usize))>;

fn erasure(prog: &TProgram, sources: &Sources, proved: bool) -> Result<Erasure, Outcome> {
    // The standard library is proved by the compiler's own tests, so a
    // program that only uses it builds without proving it again.
    let in_std = |at: u32| {
        sources
            .files
            .iter()
            .any(|f| f.name.starts_with("std/") && f.base <= at && at < f.end())
    };
    let leveled = prog
        .fns
        .iter()
        .any(|f| f.level >= veri_ast::tast::Level::Proved && !in_std(f.span.start));
    if !proved && !leveled {
        return Ok(None);
    }
    let goals = veri_prove::prove(prog, sources).map_err(failure)?;
    if leveled {
        proving::require_proved(prog, sources, &goals)?;
        crate::export::require_certified(prog, sources, &in_std)?;
    }
    let checks = if proved {
        veri_prove::proved_checks(&goals)
    } else {
        proving::proved_at_level(prog, &goals)
    };
    let erased = veri_ast::erase::erasable(prog, &checks);
    // Counted by the goals reported, each place and message once.
    let total: BTreeSet<_> = goals.iter().map(|g| g.check).collect();
    let left_out = total.iter().filter(|c| erased.contains(c)).count();
    Ok(Some((checks, (left_out, total.len()))))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), Outcome> {
    std::fs::write(path, bytes)
        .map_err(|e| failure(format!("cannot write {}: {e}", path.display())))
}

/// Check `file`, generate C into `c_path`, and compile it with the system C
/// compiler (`$CC`, or `cc`) into `exe_path`. With `proved`, prove the
/// program first and leave out the checks that were proved; the result is
/// then how many checks were left out, of how many.
pub fn compile_c(
    file: &SourceFile,
    c_path: &Path,
    exe_path: &Path,
    proved: bool,
) -> Result<Option<(usize, usize)>, Outcome> {
    compile_c_deep(file, c_path, exe_path, proved, None)
}

/// [`compile_c`], with calls allowed to nest `depth` deep (default 10000):
/// a program that runs other programs' calls in its own, as the
/// interpreter in Veri does, needs more than it allows them.
pub fn compile_c_deep(
    file: &SourceFile,
    c_path: &Path,
    exe_path: &Path,
    proved: bool,
    depth: Option<u32>,
) -> Result<Option<(usize, usize)>, Outcome> {
    let (prog, sources) = program(file)?;
    let erase = erasure(&prog, &sources, proved)?;
    let mut code = match &erase {
        Some((checks, _)) => veri_codegen_c::generate_proved(&prog, &sources, checks),
        None => veri_codegen_c::generate(&prog, &sources),
    };
    if let Some(n) = depth {
        code.insert_str(0, &veri_codegen_c::depth_line(n));
    }
    write(c_path, code.as_bytes())?;
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    match crate::cc::compile(&cc, &code, c_path, exe_path) {
        Ok(()) => Ok(erase.map(|(_, counts)| counts)),
        Err(crate::cc::Failure::Refused(err)) => Err(failure(format!(
            "the C compiler failed on {}:\n{err}",
            c_path.display()
        ))),
        Err(crate::cc::Failure::Start(e)) => {
            Err(failure(format!("cannot run the C compiler `{cc}`: {e}")))
        }
    }
}

/// Check `file` and write a WebAssembly module to `wasm_path` and its
/// runner to `runner_path` (the two in one folder). `proved` works as for
/// [`compile_c`].
pub fn compile_wasm(
    file: &SourceFile,
    wasm_path: &Path,
    runner_path: &Path,
    proved: bool,
) -> Result<Option<(usize, usize)>, Outcome> {
    let (prog, sources) = program(file)?;
    needs_main(&prog, "WebAssembly")?;
    let erase = erasure(&prog, &sources, proved)?;
    let wasm = match &erase {
        Some((checks, _)) => veri_codegen_wasm::generate_proved(&prog, &sources, checks),
        None => veri_codegen_wasm::generate(&prog, &sources),
    };
    write(wasm_path, &wasm)?;
    let name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let runner = veri_codegen_wasm::runner(&name(wasm_path), &name(runner_path));
    write(runner_path, runner.as_bytes())?;
    Ok(erase.map(|(_, counts)| counts))
}

/// Check `file` and write a JavaScript module (ES2022, for Node.js) to
/// `js_path`. `proved` works as for [`compile_c`].
pub fn compile_js(
    file: &SourceFile,
    js_path: &Path,
    proved: bool,
) -> Result<Option<(usize, usize)>, Outcome> {
    let (prog, sources) = program(file)?;
    needs_main(&prog, "JavaScript")?;
    let erase = erasure(&prog, &sources, proved)?;
    let js = match &erase {
        Some((checks, _)) => veri_codegen_js::generate_proved(&prog, &sources, checks),
        None => veri_codegen_js::generate(&prog, &sources),
    };
    write(js_path, js.as_bytes())?;
    Ok(erase.map(|(_, counts)| counts))
}

fn needs_main(prog: &TProgram, target: &str) -> Result<(), Outcome> {
    match prog.main {
        Some(_) => Ok(()),
        None => Err(failure(format!(
            "a program built for {target} needs a `main`"
        ))),
    }
}

/// Check `file`, compile it to AArch64 assembly in `asm_path`, and link it
/// with the native host (given to the C compiler on standard input) into
/// `exe_path`. `proved` works as for [`compile_c`].
pub fn compile_native(
    file: &SourceFile,
    asm_path: &Path,
    exe_path: &Path,
    proved: bool,
) -> Result<Option<(usize, usize)>, Outcome> {
    let Some(os) = veri_codegen_native::Os::host() else {
        return Err(failure(
            "native code is made only for arm64 macOS and Linux; use `--target c`".into(),
        ));
    };
    let (prog, sources) = program(file)?;
    needs_main(&prog, "native code")?;
    let erase = erasure(&prog, &sources, proved)?;
    let none = BTreeSet::new();
    let checks = erase.as_ref().map_or(&none, |(checks, _)| checks);
    let code = veri_codegen_native::generate_proved(&prog, &sources, checks, os);
    write(asm_path, code.as_bytes())?;
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let child = std::process::Command::new(&cc)
        .args(["-O2", "-w", "-o"])
        .arg(exe_path)
        .args(["-x", "c", "-", "-x", "none"])
        .arg(asm_path)
        .args(["-lm", "-lpthread"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn();
    let mut child = child.map_err(|e| failure(format!("cannot run the C compiler `{cc}`: {e}")))?;
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let _ = stdin.write_all(veri_codegen_native::host().as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| failure(format!("the C compiler `{cc}` failed: {e}")))?;
    if !out.status.success() {
        return Err(failure(format!(
            "linking {} failed:\n{}",
            asm_path.display(),
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(erase.map(|(_, counts)| counts))
}

/// `veri build --target web`: write the page `NAME.html` next to the
/// source file, from the program's views (one of them `App`).
pub fn build_web(path: &str, file: &SourceFile) -> Outcome {
    let html_path = Path::new(path).with_extension("html");
    built(&html_path, compile_web(file, &html_path).map(|()| None))
}

/// Check `file` and write its page to `html_path`.
pub fn compile_web(file: &SourceFile, html_path: &Path) -> Result<(), Outcome> {
    let (prog, sources) = crate::frontend(file).map_err(|(s, d)| Outcome::errors(&d, &s, false))?;
    let html = veri_codegen_web::generate(&prog, &sources)
        .map_err(|d| Outcome::errors(&[d], &sources, false))?;
    write(html_path, html.as_bytes())
}
