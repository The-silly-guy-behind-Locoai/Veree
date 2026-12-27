//! `exchange_tls` for the interpreter. Rust's library has no TLS and the
//! compiler uses no other for it, so the work is done by the C runtime
//! that compiled programs carry (veri-codegen-c src/runtime_tls.c), built
//! once into a small program in the cache (`~/.cache/veri/tls-KEY`).
//! Without a C compiler the reason is `no TLS library`.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use veri_ast::tast::system::{Reason, failure};

/// Send `data` to `address` over TLS: the reply, or a message.
pub(crate) fn exchange_tls(address: &str, data: &[u8]) -> Result<String, String> {
    let none = || failure("reach", address, Reason::NoTls);
    let child = Command::new(helper().ok_or_else(none)?)
        .arg(address)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn();
    let mut child = child.map_err(|_| none())?;
    if let Some(mut to) = child.stdin.take() {
        // It reads all its input before it writes anything.
        let _ = to.write_all(data);
    }
    let out = child.wait_with_output().map_err(|_| none())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    match out.status.code() {
        Some(0) => Ok(text),
        Some(1) => Err(text),
        _ => Err(failure("reach", address, Reason::Other)),
    }
}

/// The helper: from the cache, or built into it now.
fn helper() -> Option<PathBuf> {
    let code = [
        veri_codegen_c::RUNTIME,
        veri_codegen_c::RUNTIME_TEXT,
        veri_codegen_c::RUNTIME_OUTSIDE,
        include_str!("tls_helper.c"),
    ]
    .concat();
    let mut key = DefaultHasher::new();
    code.hash(&mut key);
    let cache = crate::launch::cache_dir().ok()?;
    let exe = cache.join(format!("tls-{:016x}", key.finish()));
    if exe.is_file() {
        return Some(exe);
    }
    std::fs::create_dir_all(&cache).ok()?;
    // Built beside the final name and renamed, so a program that runs
    // meanwhile never starts one that is half written.
    let partial = cache.join(format!("tls-{}.new", std::process::id()));
    let c_path = partial.with_extension("c");
    let built = crate::cc::compile_generated(&code, &c_path, &partial);
    let _ = std::fs::remove_file(&c_path);
    built.ok()?;
    std::fs::rename(&partial, &exe).ok()?;
    Some(exe)
}
