//! `VERI_DRIVER=veri`: the `veri` binary builds the driver in Veri once,
//! keeps it in the cache and hands it the command line, input and exit
//! code. A small stand-in for selfhost/veri.vr keeps the test quick; the
//! driver itself is tested against Rust in tests/driver.rs.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const STAND_IN: &str = "\
fn main():
    print(\"args {Str.join(program_args(), \" \")}\")
    match read_line():
        Some(line): print(\"read {line}\")
        None: print(\"no input\")
    exit(3)
";

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("launcher")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make a folder");
    dir
}

/// `veri ARGS` with the driver in Veri from `src`, cached in `cache`,
/// given `input`: output, error output and exit code.
fn veri(src: &Path, cache: &Path, args: &[&str], input: &str) -> (String, String, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_veri"))
        .args(args)
        .env("VERI_DRIVER", "veri")
        .env("VERI_SELFHOST", src)
        .env("VERI_CACHE", cache)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("veri runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

fn built(cache: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(cache)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn launcher_builds_once_and_hands_over() {
    let src = folder("src");
    let cache = folder("cache");
    std::fs::write(src.join("veri.vr"), STAND_IN).unwrap();

    let (out, err, code) = veri(&src, &cache, &["check", "a b.vr"], "hello\n");
    assert_eq!(out, "args check a b.vr\nread hello\n");
    assert!(err.contains("building the driver in Veri"), "{err}");
    assert_eq!(code, 3);
    let first = built(&cache);
    assert_eq!(first.len(), 1, "{first:?}");

    // Cached: no build, the same binary.
    let (out, err, code) = veri(&src, &cache, &["run"], "");
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("args run\nno input\n", "", 3)
    );
    assert_eq!(built(&cache), first);

    // Changed sources: a new build replaces the old one.
    std::fs::write(src.join("veri.vr"), STAND_IN.replace("exit(3)", "exit(4)")).unwrap();
    let (_, err, code) = veri(&src, &cache, &[], "");
    assert!(err.contains("building the driver in Veri"), "{err}");
    assert_eq!(code, 4);
    let second = built(&cache);
    assert_eq!(second.len(), 1, "{second:?}");
    assert_ne!(second, first);
}

#[test]
fn launcher_reports_a_driver_that_does_not_build() {
    let src = folder("broken");
    let cache = folder("broken-cache");
    std::fs::write(src.join("veri.vr"), "fn main():\n    print(missing)\n").unwrap();
    let (out, err, code) = veri(&src, &cache, &["check", "x.vr"], "");
    assert_eq!(out, "");
    assert!(err.contains("Error: "), "{err}");
    assert!(err.ends_with("does not build\n"), "{err}");
    assert_eq!(code, 1);
    assert!(built(&cache).is_empty());
}

#[test]
fn launcher_refuses_an_unknown_driver() {
    let out = Command::new(env!("CARGO_BIN_EXE_veri"))
        .args(["check", "x.vr"])
        .env("VERI_DRIVER", "python")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "error: VERI_DRIVER is `python`; it may be `rust` (the default) or `veri`\n"
    );
    assert_eq!(out.status.code(), Some(1));
}
