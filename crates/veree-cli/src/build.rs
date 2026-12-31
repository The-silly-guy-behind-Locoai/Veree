//! `veree build`: compile to C (and build it with the system C compiler),
//! to WebAssembly (with a Node.js runner), to JavaScript, or to native
//! AArch64 code.

use crate::{Outcome, failure, proving, whole_program};
use std::collections::BTreeSet;
use std::path::Path;
use veree_ast::tast::{Check, FnId, TProgram};
use veree_diagnostics::{SourceFile, Sources};

/// `veree build --target c [--proved]`: write `NAME.c` next to the source
/// file and compile it into the executable `NAME`. With `--proved`, the
/// runtime checks `veree prove` proves are left out. With `depth`, calls
/// may nest that deep instead of 10000. With `threads`, tasks run on
/// threads of their own.
pub fn build_c(
    path: &str,
    file: &SourceFile,
    proved: bool,
    depth: Option<u32>,
    threads: bool,
    foreign: crate::Foreign,
) -> Outcome {
    let source = Path::new(path);
    let c_path = source.with_extension("c");
    let exe_path = source.with_extension("");
    built(
        &exe_path,
        compile_c_linked(file, &c_path, &exe_path, proved, depth, threads, foreign),
    )
}

/// `veree build --target wasm [--proved]`: write `NAME.wasm` and its runner
/// `NAME.wasm.mjs` next to the source file; run it with
/// `node NAME.wasm.mjs`.
pub fn build_wasm(path: &str, file: &SourceFile, proved: bool) -> Outcome {
    let source = Path::new(path);
    let wasm_path = source.with_extension("wasm");
    let runner = source.with_extension("wasm.mjs");
    built(&runner, compile_wasm(file, &wasm_path, &runner, proved))
}

/// `veree build --target wasi [--proved]`: write `NAME.wasm`, one module
/// that any WASI runtime runs.
pub fn build_wasi(path: &str, file: &SourceFile, proved: bool) -> Outcome {
    let wasm_path = Path::new(path).with_extension("wasm");
    built(&wasm_path, compile_wasi(file, &wasm_path, proved, None))
}

/// `veree build --target js [--proved]`: write the JavaScript module
/// `NAME.mjs` next to the source file; run it with `node NAME.mjs`.
pub fn build_js(path: &str, file: &SourceFile, proved: bool) -> Outcome {
    let js_path = Path::new(path).with_extension("mjs");
    built(&js_path, compile_js(file, &js_path, proved))
}

pub(crate) fn built(what: &Path, result: Result<Option<(usize, usize)>, Outcome>) -> Outcome {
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
pub(crate) type Erasure = Option<(BTreeSet<Check>, (usize, usize))>;

pub(crate) fn erasure(
    prog: &mut TProgram,
    sources: &Sources,
    proved: bool,
) -> Result<Erasure, Outcome> {
    let erasure = proved_away(prog, sources, proved)?;
    crate::trust_std(prog, sources);
    Ok(erasure)
}

fn proved_away(prog: &TProgram, sources: &Sources, proved: bool) -> Result<Erasure, Outcome> {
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
        .any(|f| f.level >= veree_ast::tast::Level::Proved && !in_std(f.span.start));
    if !proved && !leveled {
        return Ok(None);
    }
    let goals = veree_prove::prove(prog, sources).map_err(failure)?;
    if leveled {
        proving::require_proved(prog, sources, &goals)?;
        crate::export::require_certified(prog, sources, &in_std)?;
    }
    let checks = if proved {
        veree_prove::proved_checks(prog, &goals)
    } else {
        proving::proved_at_level(prog, &goals)
    };
    let erased = veree_ast::erase::erasable(prog, &checks);
    // Counted by the goals reported, each place and message once.
    let total: BTreeSet<_> = goals.iter().map(|g| g.check).collect();
    let left_out = total.iter().filter(|c| erased.contains(c)).count();
    Ok(Some((checks, (left_out, total.len()))))
}

pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<(), Outcome> {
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
/// interpreter in Veree does, needs more than it allows them.
pub fn compile_c_deep(
    file: &SourceFile,
    c_path: &Path,
    exe_path: &Path,
    proved: bool,
    depth: Option<u32>,
) -> Result<Option<(usize, usize)>, Outcome> {
    compile_c_with(file, c_path, exe_path, proved, depth, false)
}

/// [`compile_c_deep`], with every task on a thread of its own (while
/// there are processors for it) when `threads` is set.
pub fn compile_c_with(
    file: &SourceFile,
    c_path: &Path,
    exe_path: &Path,
    proved: bool,
    depth: Option<u32>,
    threads: bool,
) -> Result<Option<(usize, usize)>, Outcome> {
    let foreign = crate::Foreign::default();
    compile_c_linked(file, c_path, exe_path, proved, depth, threads, foreign)
}

/// [`compile_c_with`], with the folders of the program's C libraries.
pub fn compile_c_linked(
    file: &SourceFile,
    c_path: &Path,
    exe_path: &Path,
    proved: bool,
    depth: Option<u32>,
    threads: bool,
    mut foreign: crate::Foreign,
) -> Result<Option<(usize, usize)>, Outcome> {
    let (mut prog, sources) = whole_program(file)?;
    let erase = erasure(&mut prog, &sources, proved)?;
    let none = BTreeSet::new();
    let checks = erase.as_ref().map_or(&none, |(checks, _)| checks);
    let mut code = if threads {
        veree_codegen_c::generate_threads(&prog, &sources, checks)
    } else {
        veree_codegen_c::generate_proved(&prog, &sources, checks)
    };
    if let Some(n) = depth {
        code.insert_str(0, &veree_codegen_c::depth_line(n));
    }
    write(c_path, code.as_bytes())?;
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    for e in prog.externs.values() {
        // `c` is linked already.
        if e.library != "c" && !foreign.libraries.contains(&e.library) {
            foreign.libraries.push(e.library.clone());
        }
    }
    match crate::cc::compile(&cc, &code, c_path, exe_path, &foreign) {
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
    compile_wasm_with(file, wasm_path, runner_path, proved, None)
}

/// Like [`compile_wasm`], giving memory back as `collect` says.
pub fn compile_wasm_with(
    file: &SourceFile,
    wasm_path: &Path,
    runner_path: &Path,
    proved: bool,
    collect: Option<veree_codegen_wasm::Collect>,
) -> Result<Option<(usize, usize)>, Outcome> {
    let (mut prog, sources) = whole_program(file)?;
    let main = needs_main(&prog, "WebAssembly")?;
    crate::c_only(&prog, &sources, &[main])?;
    let erase = erasure(&mut prog, &sources, proved)?;
    let none = BTreeSet::new();
    let checks = erase.as_ref().map_or(&none, |(checks, _)| checks);
    let collect = collect.unwrap_or_else(|| veree_codegen_wasm::Collect::new(&prog));
    let module = veree_codegen_wasm::module_with(&prog, &sources, checks, collect);
    write(wasm_path, &module.encode())?;
    let name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let runner = veree_codegen_wasm::runner(&name(wasm_path), &name(runner_path));
    write(runner_path, runner.as_bytes())?;
    Ok(erase.map(|(_, counts)| counts))
}

/// Check `file` and write a module for WASI to `wasm_path`. `proved` and
/// `collect` work as for [`compile_wasm_with`].
pub fn compile_wasi(
    file: &SourceFile,
    wasm_path: &Path,
    proved: bool,
    collect: Option<veree_codegen_wasm::Collect>,
) -> Result<Option<(usize, usize)>, Outcome> {
    let (mut prog, sources) = whole_program(file)?;
    let main = needs_main(&prog, "WASI")?;
    crate::c_only(&prog, &sources, &[main])?;
    for (effect, what) in [("proc", "run other programs"), ("net", "use the network")] {
        if prog.func(main).effects.iter().any(|e| e == effect) {
            return Err(failure(format!(
                "a program built for WASI cannot {what} (effect `{effect}`)"
            )));
        }
    }
    let erase = erasure(&mut prog, &sources, proved)?;
    let none = BTreeSet::new();
    let checks = erase.as_ref().map_or(&none, |(checks, _)| checks);
    let collect = collect.unwrap_or_else(|| veree_codegen_wasm::Collect::new(&prog));
    let host = SourceFile::new("std/wasi_host.vr", veree_std::WASI_HOST);
    let (helper, texts) =
        crate::frontend(&host).map_err(|(s, d)| Outcome::errors(&d, &s, false))?;
    let module =
        veree_codegen_wasm::module_wasi(&prog, &sources, checks, collect, (&helper, &texts));
    write(wasm_path, &module.encode())?;
    Ok(erase.map(|(_, counts)| counts))
}

/// Check `file` and write a JavaScript module (ES2022, for Node.js) to
/// `js_path`. `proved` works as for [`compile_c`].
pub fn compile_js(
    file: &SourceFile,
    js_path: &Path,
    proved: bool,
) -> Result<Option<(usize, usize)>, Outcome> {
    let (mut prog, sources) = whole_program(file)?;
    let main = needs_main(&prog, "JavaScript")?;
    crate::c_only(&prog, &sources, &[main])?;
    let erase = erasure(&mut prog, &sources, proved)?;
    let js = match &erase {
        // A proved build also runs on numbers what is proved to fit them.
        Some((checks, _)) if proved => {
            let candidates = veree_codegen_js::number_candidates(&prog);
            let numbers =
                veree_prove::fits_numbers(&prog, &sources, &candidates).map_err(failure)?;
            veree_codegen_js::generate_numbers(&prog, &sources, checks, &numbers)
        }
        Some((checks, _)) => veree_codegen_js::generate_proved(&prog, &sources, checks),
        None => veree_codegen_js::generate(&prog, &sources),
    };
    write(js_path, js.as_bytes())?;
    Ok(erase.map(|(_, counts)| counts))
}

pub(crate) fn needs_main(prog: &TProgram, target: &str) -> Result<FnId, Outcome> {
    match prog.main {
        Some(main) => Ok(main),
        None => Err(failure(format!(
            "a program built for {target} needs a `main`"
        ))),
    }
}

/// `veree build --target web`: write the page `NAME.html` next to the
/// source file, from the program's views (one of them `App`).
pub fn build_web(path: &str, file: &SourceFile) -> Outcome {
    let html_path = Path::new(path).with_extension("html");
    built(&html_path, compile_web(file, &html_path).map(|()| None))
}

/// The page of `file` drawn and clicked through by the interpreter
/// (`veree_interp::drive`), with `actions` as the web test driver reads
/// them: what that driver would print.
pub fn drive_views(file: &SourceFile, actions: &str) -> Outcome {
    let (mut prog, sources) = match crate::frontend(file) {
        Ok(checked) => checked,
        Err((s, d)) => return Outcome::errors(&d, &s, false),
    };
    crate::trust_std(&mut prog, &sources);
    let roots: Vec<FnId> = prog.main.iter().chain(&prog.view_fns).copied().collect();
    if let Err(o) = crate::c_only(&prog, &sources, &roots) {
        return o;
    }
    if let Err(d) = veree_codegen_web::generate(&prog, &sources) {
        return Outcome::errors(&[d], &sources, false);
    }
    let (stdout, code) = veree_interp::drive(&prog, &sources, actions);
    Outcome {
        stdout,
        stderr: String::new(),
        code,
    }
}

/// Check `file` and write its page to `html_path`.
pub fn compile_web(file: &SourceFile, html_path: &Path) -> Result<(), Outcome> {
    let (mut prog, sources) =
        crate::frontend(file).map_err(|(s, d)| Outcome::errors(&d, &s, false))?;
    // A page keeps its checks; code at `@level proved` must still prove.
    erasure(&mut prog, &sources, false)?;
    let html = veree_codegen_web::generate(&prog, &sources)
        .map_err(|d| Outcome::errors(&[d], &sources, false))?;
    write(html_path, html.as_bytes())
}
