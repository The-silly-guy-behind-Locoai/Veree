//! `VEREE_DRIVER=veree veree ...`: hand the command to the driver written in
//! Veree (selfhost/veree.vr) instead of running the Rust stages. The driver
//! is built with the C backend on first use and kept in a cache, keyed by
//! its sources and by this binary, so later commands start at once.

use crate::{EXIT_ERRORS, Outcome, failure};
use std::path::{Path, PathBuf};
use std::process::Command;
use veree_diagnostics::SourceFile;

/// How deep calls may nest in the driver: its stages recurse over trees.
const DEPTH: u32 = 1_000_000;

/// Whether `VEREE_DRIVER` picks the driver in Veree (`veree`) rather than
/// the Rust one (`rust`, or unset: the default).
pub fn veree_driver_chosen() -> Result<bool, Outcome> {
    match std::env::var("VEREE_DRIVER") {
        Err(_) => Ok(false),
        Ok(v) if v == "rust" || v.is_empty() => Ok(false),
        Ok(v) if v == "veree" => Ok(true),
        Ok(v) => Err(failure(format!(
            "VEREE_DRIVER is `{v}`; it may be `rust` (the default) or `veree`"
        ))),
    }
}

/// Run `veree ARGS` with the driver in Veree, building it first if the
/// cache does not hold this version; its exit code, or why it could not
/// run.
pub fn launch(args: &[String]) -> Result<i32, Outcome> {
    let exe = driver_binary()?;
    let status = Command::new(&exe)
        .args(args)
        // A Z3 beside this program is not beside the driver.
        .env("VEREE_Z3", veree_prove::z3_program())
        .status()
        .map_err(|e| failure(format!("cannot run {}: {e}", exe.display())))?;
    Ok(status.code().unwrap_or(EXIT_ERRORS))
}

/// The built driver for the current sources: from the cache, or built
/// into it now.
pub fn driver_binary() -> Result<PathBuf, Outcome> {
    let source_dir = selfhost_dir()?;
    let main = source_dir.join("veree.vr");
    let key = version_key(&source_dir)?;
    let cache = cache_dir()?;
    let exe = cache.join(format!("driver-{key:016x}"));
    if exe.is_file() {
        return Ok(exe);
    }
    std::fs::create_dir_all(&cache)
        .map_err(|e| failure(format!("cannot make {}: {e}", cache.display())))?;
    eprintln!(
        "veree: building the driver in Veree from {} (once for these sources)",
        main.display()
    );
    let text = std::fs::read_to_string(&main)
        .map_err(|e| failure(format!("cannot read {}: {e}", main.display())))?;
    let file = SourceFile::new("veree.vr", text).at(&main);
    // Build beside the final name and rename, so a command that starts
    // meanwhile never runs a half-written binary.
    let partial = cache.join(format!("driver-{key:016x}.{}", std::process::id()));
    let c_path = partial.with_extension("c");
    let built = crate::compile_c_deep(&file, &c_path, &partial, false, Some(DEPTH));
    let _ = std::fs::remove_file(&c_path);
    if let Err(mut o) = built {
        let _ = std::fs::remove_file(&partial);
        o.stderr.push_str(&format!(
            "error: the driver in Veree ({}) does not build\n",
            main.display()
        ));
        return Err(o);
    }
    std::fs::rename(&partial, &exe)
        .map_err(|e| failure(format!("cannot write {}: {e}", exe.display())))?;
    remove_older(&cache, &exe);
    Ok(exe)
}

/// The folder of the driver's sources: `VEREE_SELFHOST`, or the selfhost
/// folder of the repository this binary was built from.
fn selfhost_dir() -> Result<PathBuf, Outcome> {
    let dir = match std::env::var_os("VEREE_SELFHOST") {
        Some(d) => PathBuf::from(d),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../selfhost"),
    };
    if dir.join("veree.vr").is_file() {
        Ok(dir.canonicalize().unwrap_or(dir))
    } else {
        Err(failure(format!(
            "cannot find the driver in Veree at {}: set VEREE_SELFHOST to the folder that holds veree.vr",
            dir.display()
        )))
    }
}

/// Where built drivers are kept: `VEREE_CACHE`, else `$XDG_CACHE_HOME/veree`,
/// else `~/.cache/veree`.
pub(crate) fn cache_dir() -> Result<PathBuf, Outcome> {
    if let Some(d) = std::env::var_os("VEREE_CACHE") {
        return Ok(PathBuf::from(d));
    }
    if let Some(d) = std::env::var_os("XDG_CACHE_HOME") {
        return Ok(PathBuf::from(d).join("veree"));
    }
    match std::env::var_os("HOME") {
        Some(h) => Ok(PathBuf::from(h).join(".cache/veree")),
        None => Err(failure(
            "no folder for the built driver: set VEREE_CACHE".into(),
        )),
    }
}

/// A hash of every `.vr` file under `dir` (path and text) and of this
/// binary (size and time), which made the C.
fn version_key(dir: &Path) -> Result<u64, Outcome> {
    let mut files = Vec::new();
    sources(dir, dir, &mut files);
    files.sort();
    let mut h = Fnv::new();
    for rel in &files {
        let bytes = std::fs::read(dir.join(rel))
            .map_err(|e| failure(format!("cannot read {}: {e}", dir.join(rel).display())))?;
        h.add(rel.as_bytes());
        h.add(&[0]);
        h.add(&(bytes.len() as u64).to_le_bytes());
        h.add(&bytes);
    }
    let me = std::env::current_exe()
        .and_then(std::fs::metadata)
        .map_err(|e| failure(format!("cannot read this program's file: {e}")))?;
    h.add(&me.len().to_le_bytes());
    if let Ok(t) = me.modified()
        && let Ok(since) = t.duration_since(std::time::UNIX_EPOCH)
    {
        h.add(&since.as_nanos().to_le_bytes());
    }
    Ok(h.0)
}

/// The `.vr` files under `dir`, as paths relative to `root`.
fn sources(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(root, &path, out);
        } else if path.extension().is_some_and(|e| e == "vr")
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Remove the drivers built for earlier sources.
fn remove_older(cache: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let built = name.starts_with("driver-") && !name.contains('.');
        if built && path != keep {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// 64-bit FNV-1a.
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}
