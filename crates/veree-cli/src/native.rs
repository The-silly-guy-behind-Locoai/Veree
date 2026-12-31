//! Native builds: `veree build --target native`, assembly for arm64 or
//! x86-64 (veree-codegen-native), and `--target llvm`, LLVM's language for
//! clang to optimize; both linked with the native host.

use crate::build::{built, erasure, needs_main, write};
use crate::{Outcome, failure, whole_program};
use std::collections::BTreeSet;
use std::path::Path;
use veree_codegen_native::{Arch, Os};
use veree_diagnostics::SourceFile;

/// `veree build --target native [--proved] [--arch A]`: write the
/// assembly `NAME.s` next to the source file and link it into the
/// executable `NAME`, for `arch` (`None`: this machine has no native
/// target).
pub fn build_native(path: &str, file: &SourceFile, proved: bool, arch: Option<Arch>) -> Outcome {
    let source = Path::new(path);
    let asm_path = source.with_extension("s");
    let exe_path = source.with_extension("");
    let Some(arch) = arch else {
        return failure("native code is made for arm64 and x86-64 only; use `--target c`".into());
    };
    built(
        &exe_path,
        compile_native_for(file, &asm_path, &exe_path, proved, arch),
    )
}

/// Check `file`, compile it to assembly for this machine in `asm_path`,
/// and link it with the native host (given to the C compiler on standard
/// input) into `exe_path`. `proved` works as for [`compile_c`].
pub fn compile_native(
    file: &SourceFile,
    asm_path: &Path,
    exe_path: &Path,
    proved: bool,
) -> Result<Option<(usize, usize)>, Outcome> {
    let Some(arch) = Arch::host() else {
        return Err(failure(
            "native code is made for arm64 and x86-64 only; use `--target c`".into(),
        ));
    };
    compile_native_for(file, asm_path, exe_path, proved, arch)
}

/// [`compile_native`] for processor `arch`. On macOS the C compiler links
/// for either (an x86-64 program runs on arm64 under Rosetta); on Linux
/// only for the machine's own.
pub fn compile_native_for(
    file: &SourceFile,
    asm_path: &Path,
    exe_path: &Path,
    proved: bool,
    arch: Arch,
) -> Result<Option<(usize, usize)>, Outcome> {
    let Some(os) = Os::host() else {
        return Err(failure(
            "native code is made only on macOS and Linux; use `--target c`".into(),
        ));
    };
    let mac = os == Os::MacOs;
    if !mac && Arch::host() != Some(arch) {
        return Err(failure(format!(
            "native code for {} is linked only on such a machine here; use `--target c`",
            arch.name()
        )));
    }
    let (mut prog, sources) = whole_program(file)?;
    let main = needs_main(&prog, "native code")?;
    crate::c_only(&prog, &sources, &[main])?;
    let erase = erasure(&mut prog, &sources, proved)?;
    let none = BTreeSet::new();
    let checks = erase.as_ref().map_or(&none, |(checks, _)| checks);
    let code = veree_codegen_native::generate_proved(&prog, &sources, checks, arch, os);
    write(asm_path, code.as_bytes())?;
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let mut command = std::process::Command::new(&cc);
    if mac {
        command.args(["-arch", arch.name()]);
    }
    link(command, &cc, asm_path, exe_path)?;
    Ok(erase.map(|(_, counts)| counts))
}

/// `veree build --target llvm [--proved]`: write the program in LLVM's
/// language as `NAME.ll` next to the source file, and have clang optimize
/// it and link it into the executable `NAME`.
pub fn build_llvm(path: &str, file: &SourceFile, proved: bool) -> Outcome {
    let source = Path::new(path);
    let ll_path = source.with_extension("ll");
    let exe_path = source.with_extension("");
    built(&exe_path, compile_llvm(file, &ll_path, &exe_path, proved))
}

/// Check `file`, write it in LLVM's language to `ll_path`, and link it
/// with the native host into `exe_path` with clang (`CLANG`, by default
/// `clang`). `proved` works as for [`crate::compile_c`].
pub fn compile_llvm(
    file: &SourceFile,
    ll_path: &Path,
    exe_path: &Path,
    proved: bool,
) -> Result<Option<(usize, usize)>, Outcome> {
    let Some(os) = Os::host() else {
        return Err(failure(
            "LLVM code is linked only on macOS and Linux; use `--target c`".into(),
        ));
    };
    let (mut prog, sources) = whole_program(file)?;
    let main = needs_main(&prog, "LLVM code")?;
    crate::c_only(&prog, &sources, &[main])?;
    let erase = erasure(&mut prog, &sources, proved)?;
    let none = BTreeSet::new();
    let checks = erase.as_ref().map_or(&none, |(checks, _)| checks);
    let code = veree_codegen_native::generate_llvm(&prog, &sources, checks, os);
    write(ll_path, code.as_bytes())?;
    let clang = std::env::var("CLANG").unwrap_or_else(|_| "clang".into());
    link(
        std::process::Command::new(&clang),
        &clang,
        ll_path,
        exe_path,
    )?;
    Ok(erase.map(|(_, counts)| counts))
}

/// Compile the native host (on standard input) and `code` into `exe`,
/// with the C compiler `command` named `cc`.
fn link(
    mut command: std::process::Command,
    cc: &str,
    code: &Path,
    exe: &Path,
) -> Result<(), Outcome> {
    let child = command
        .args(["-O2", "-w", "-o"])
        .arg(exe)
        .args(["-x", "c", "-", "-x", "none"])
        .arg(code)
        .args(crate::cc::LIBRARIES)
        .arg("-lpthread")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn();
    let mut child = child.map_err(|e| failure(format!("cannot run the C compiler `{cc}`: {e}")))?;
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let _ = stdin.write_all(veree_codegen_native::host().as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| failure(format!("the C compiler `{cc}` failed: {e}")))?;
    if !out.status.success() {
        return Err(failure(format!(
            "linking {} failed:\n{}",
            code.display(),
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(())
}
