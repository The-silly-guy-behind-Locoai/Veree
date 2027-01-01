//! The secret that maps hash their keys with (decision 385): on every
//! target another one in each run, and the same one with `VEREE_SEED`,
//! which every other test sets.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Only modules of the library may ask for it, so this says it is one.
const PROGRAM: &str = "module std.key_probe\n\nfn main(): print(table_key())\n";
const FIXED: &str = "1234567890123456789";

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

fn veree() -> Command {
    Command::new(env!("CARGO_BIN_EXE_veree"))
}

/// The commands that run the program, one for each target here.
fn runs(dir: &Path) -> Vec<(&'static str, Command)> {
    let source = dir.join("key_probe.vr");
    let file = |ending: &str| dir.join(format!("key_probe{ending}"));
    let mut all = Vec::new();
    let mut run = veree();
    run.arg("run").arg(&source);
    all.push(("run", run));
    let build = |target: &str| {
        let out = veree()
            .arg("build")
            .args(["--target", target])
            .arg(&source)
            .output()
            .expect("veree runs");
        assert!(
            out.status.success(),
            "{target}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let program = |name: &str| {
        let to: PathBuf = dir.join(name);
        std::fs::rename(file(""), &to).expect("the program is there");
        Command::new(to)
    };
    build("c");
    all.push(("c", program("with_c")));
    if cfg!(any(target_os = "macos", target_os = "linux")) {
        build("native");
        all.push(("native", program("with_native")));
    }
    if have("clang") {
        build("llvm");
        all.push(("llvm", program("with_llvm")));
    }
    if have("node") {
        let node = |module: PathBuf| {
            let mut cmd = Command::new("node");
            cmd.arg(module);
            cmd
        };
        build("js");
        all.push(("js", node(file(".mjs"))));
        build("wasi");
        // The module for Node.js has the same name.
        let module = dir.join("with_wasi.wasm");
        std::fs::rename(file(".wasm"), &module).expect("the module is there");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut wasi = node(root.join("tests/wasi/run.mjs"));
        wasi.arg(module);
        all.push(("wasi", wasi));
        build("wasm");
        all.push(("wasm", node(file(".wasm.mjs"))));
    }
    all
}

fn key(cmd: &mut Command, seed: Option<&str>) -> String {
    cmd.env_remove("VEREE_SEED");
    if let Some(seed) = seed {
        cmd.env("VEREE_SEED", seed);
    }
    let out = cmd.output().expect("the program runs");
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn every_run_has_its_own() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("table_key");
    std::fs::create_dir_all(&dir).expect("a folder");
    std::fs::write(dir.join("key_probe.vr"), PROGRAM).expect("written");
    for (target, mut cmd) in runs(&dir) {
        let keys: Vec<i64> = (0..3)
            .map(|_| key(&mut cmd, None).parse().expect("a number"))
            .collect();
        for (i, k) in keys.iter().enumerate() {
            assert!((0..1 << 62).contains(k), "{target}: {k}");
            assert!(!keys[..i].contains(k), "{target} drew {k} twice");
            // Small ones are as likely as 1 in a billion.
            assert!(*k > 1 << 32, "{target}: {k}");
        }
        assert_eq!(key(&mut cmd, Some("1")), FIXED, "{target}");
        assert_eq!(key(&mut cmd, Some("77")), FIXED, "{target}");
    }
}

#[test]
fn programs_cannot_ask_for_it() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("table_key_refused");
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = dir.join("main.vr");
    for body in ["table_key()", "3.hash_from(1, 2)"] {
        std::fs::write(&path, format!("fn main(): print({body})\n")).expect("written");
        let out = veree().arg("check").arg(&path).output().expect("runs");
        assert_eq!(out.status.code(), Some(1), "{body}");
    }
}
